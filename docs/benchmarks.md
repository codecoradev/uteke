---
title: Benchmarks
---

# Benchmarks

Real numbers from `uteke bench` on Oracle Cloud ARM (Ampere A1, 4 vCPU, 24GB RAM).
Embedding model: EmbeddingGemma Q4 (768d, ONNX Runtime, CPU-only).

## Results

Re-verified on the v0.17.0 release binary (2026-09-09, native aarch64 build,
[full run](../benchmarks/internal/RESULTS.md)):

| Scale | Insert ops/s | Insert Total | Recall Avg | Recall P95 | DB Size | Index Size |
|-------|-------------|-------------|------------|------------|---------|------------|
| 100 memories | 17.3/s | 5.8s | **31ms** | 47ms | 0.7MB | 0.31MB |
| 1,000 memories | 17.5/s | 57s | **42ms** | 62ms | 5.2MB | 3.10MB |
| 10,000 memories | 5.0/s | 33.4 min | **31ms** | 38ms | 80.7MB | 30.2MB |

<details>
<summary>Historical table (2026-08 run, v0.12.0-era, as originally published)</summary>

| Scale | Insert ops/s | Insert Total | Recall Avg | Recall P95 | DB Size | Index Size |
|-------|-------------|-------------|------------|------------|---------|------------|
| 100 memories | 18.5/s | 5.4s | **40ms** | 46ms | 708KB | 319KB |
| 1,000 memories | 21.8/s | 45.9s | **45ms** | 51ms | 5.3MB | 3.2MB |
| 10,000 memories | 6.0/s | 28.0 min | **42ms** | 50ms | 81.3MB | 30.3MB |

Storage matches the v0.17.0 run within a fraction of a percent.
</details>

## Key Takeaways

### Recall Latency: Flat ~30-45ms from 100 to 10K memories

The killer stat: recall latency barely changes as the store grows.

- 100 memories → **31ms**
- 1,000 memories → **42ms**
- 10,000 memories → **31ms** ← actually *faster* than 1K (warm ONNX cache)

HNSW search is O(log N), so even at 10K memories, the vector index adds <1ms.
The floor is dominated by ONNX embedding inference, not search. We quote ~45ms
in the headline as a conservative upper bound.

The full pipeline (fusion strategy, default since 0.16.0):
1. Query → ONNX embedding generation
2. HNSW vector search → vector ranking
3. FTS5 full-text search + RRF (k=60) → hybrid ranking
4. Weighted RRF fusion of the two rankings (#1123, tuned weights)

Retrieval quality (LongMemEval fast50, session-level): fusion R@5 0.98
vs hybrid 0.9267 vs vector-only 0.854. Vector and hybrid fail on
disjoint question sets; fusing captures both sides' wins.

No network round-trip. No API call. Everything in-process.

### Insert Throughput: 6-22 ops/s (CPU-bound)

Each insert requires an ONNX embedding pass (CPU inference). Throughput drops at scale because HNSW graph traversal grows as the index expands:

- 100 memories → **17.3 ops/s**
- 1,000 memories → **17.5 ops/s**
- 10,000 memories → **5.0 ops/s** (within run-to-run noise of the earlier 6.0)

At 5 ops/s, inserting 10K memories takes ~33 minutes. For bulk ingestion, use `uteke import` (batch mode) which pipelines embeddings.

### Storage Efficiency

- 100 memories → 0.7MB DB + 0.31MB index = **~10KB per memory**
- 1,000 memories → 5.2MB DB + 3.1MB index = **~8.3KB per memory**
- 10,000 memories → 80.7MB DB + 30.2MB index = **~11.1KB per memory**

Storage scales linearly (~10KB/memory). SQLite + HNSW both grow predictably.

## How to Reproduce

```bash
uteke bench --counts 100,1000,10000 --json
```

Or with a custom store path:

```bash
uteke bench --counts 100,1000 --store /tmp/bench --json
```

## External Evaluation

See [LongMemEval retrieval harness](https://github.com/codecoradev/uteke/tree/develop/benchmarks/longmemeval) for accuracy evaluation against standard benchmarks.

## LongMemEval-S: Retrieval Accuracy (500 questions)

Full-validation runs of the default strategy (fusion, zero-config) on
LongMemEval-S: 500 questions, session-level retrieval, ~115 haystack sessions per
question (2,415 unique sessions), EmbeddingGemma Q4 CPU-only, deterministic; no
LLM anywhere in the retrieval path. Originally validated on v0.16.0,
re-validated end-to-end on the v0.17.0 release binary (2026-09-09), and
re-validated again on the v0.19.0 release tree (2026-09-29).

![uteke vs published systems on LongMemEval-S, v0.19.0 run](assets/longmemeval-recall-v019.png)

### Headline numbers

Full 500-question basis, the validated releases (scored from the committed
raw artifacts):

| Metric | v0.16.0 | v0.17.0 | v0.19.0 | fix 32a5cf3b | v0.24.0 | What it means |
|---|---|---|---|---|---|---|
| **recall_any@5** | 98.2% | 98.4% | **98.2%** | 98.2% | 98.2% | At least one gold session in top-5 — the metric competitor benchmarks publish |
| recall_any@10 | 98.8% | 98.8% | 98.8% | — | 98.8% | |
| strict recall_all@5 | 88.0% | 88.0% | 88.0% | 88.0% | 87.6% | **Strict:** every gold session in top-5 (mathematical ceiling 99.4% — 3 questions have 6 gold sessions) |
| strict recall_all@10 | 95.4% | 95.4% | 95.4% | 95.4% | 95.2% | Every gold session in top-10 |
| coverage@5 | 94.3% | 94.4% | 94.3% | — | 94.2% | Partial credit per question |

The strict family (88.0 / 95.4) is bit-stable across the first three releases;
recall_any@5 sits in a ±0.2pp band (98.2–98.4) with zero flips @10/@50 and one
rank-boundary flip @5 between v0.17.0 and v0.19.0
([details](../benchmarks/longmemeval/RESULTS.md#release-stability-full-500-question-basis-scored-from-committed-raw)).

Re-validated 2026-11-08 after the #1690 import fix (measured on the pre-squash commit `32a5cf3b`, merged as `3bc72c1`): strict@5 identical (88.0%), strict@10 +1 question (95.4%), zero misses@50; four questions shifted partial gold ordering, none lost all evidence
([post-regression validation](../benchmarks/longmemeval/RESULTS.md#post-regression-validation-2026-11-08)).

v0.24.0 (the official release binary, run on 2026-11-17, receipt in
[`receipts/v0.24.0-default-500q/`](../benchmarks/longmemeval/receipts/v0.24.0-default-500q/)):
recall_any@5 and recall_any@10 are unchanged, zero misses@50, strict@5 is 87.6%
(438 of 500) and strict@10 is 95.2%. The strict@5 difference is two questions,
`0977f2af` and `dd2973ad`, whose gold sessions moved across the rank-5 boundary
with identical top-50 sets, the adjacent-rank jitter described in
[RESULTS.md](../benchmarks/longmemeval/RESULTS.md#v0240-validation--done-2026-11-17).

On the 470 non-abstention questions (the 30 `_abs` abstention questions are
reported separately), v0.24.0 has strict recall_all@5 of 87.9% (413 of 470) and
coverage@5 of 94.5%.
Per-type breakdown, ablations, and the contradiction segment:
[benchmarks/longmemeval/RESULTS.md](../benchmarks/longmemeval/RESULTS.md).

v0.25.0 was re-validated pre-release (develop guard, run 2026-12-31, receipt in
[`receipts/dev-a9f2c7f9-default-500q/`](../benchmarks/longmemeval/receipts/dev-a9f2c7f9-default-500q/)):
on the 470-answerable basis recall_any@5 is 98.3% — identical to v0.24.0 —
strict recall_all@5 is 88.3%, recall_all@10 is 95.5%, zero misses@50, and no
question lost all evidence at @5 or @10. The official v0.25.0 release-binary
run follows in the next benchmark cycle.

Gold-session distribution across the 500 questions: 1 gold ×176, 2 ×250, 3 ×41,
4 ×19, 5 ×11, 6 ×3. 65% of questions have multiple gold sessions, which is why
we report the strict family at all.

### Why two metric families

`recall_any@K` passes a question when *at least one* gold session is retrieved.
It is the de-facto industry metric, and the one every competitor number in the
chart above uses. But a question whose answer needs evidence from 3 sessions is
only truly solved when **all 3** are retrieved. `recall_all@K` measures exactly
that. It is harder, bounded below recall_any, and to our knowledge no other
system in the comparison publishes it. We report both, from the same run, with
the same data.

### Head-to-head vs published systems

*Updated 2026-11-27:* a like-for-like comparison on the 470 answerable questions, with
both metrics, the counts and the recount script, is in
[benchmarks/longmemeval/COMPARISON.md](../benchmarks/longmemeval/COMPARISON.md). On that
basis Uteke scores 98.3% any@5 and 87.9% strict@5 (413 of 470), MemPalace raw 96.6% and 85.7%,
agentmemory's BM25 component 96.2% and 84.7%; MemPalace with an LLM rerank (99.4% / 90.0%) and
gbrain with paid APIs (100.0% / 96.0%) are higher and are shown apart. The README chart
shows these rows. The paragraphs below describe the earlier 500-question comparison.

The agentmemory and MemPalace numbers quoted in the [README](../README.md#benchmarks)
are each project's own published figures on LongMemEval-S. The headline
recall_any@5 figures (agentmemory 95.2%, MemPalace 96.6% raw mode) are reported over
the same 500 questions on their own recall_any@5 basis, but each ran in its own
harness with its own pipeline, so they are indicative, not a controlled comparison.
An earlier version of this paragraph called them "verified apples-to-apples", which
overstated it; see the correction note below. The BM25-only
column is their published lexical baseline, not our system. Our own FTS5
ablation on this dataset scores 91.4% any@5 ([RESULTS.md](../benchmarks/longmemeval/RESULTS.md)).

> **Correction note (2026-11-16).** Re-reading both projects' READMEs showed two things
> the comparison above did not say. (1) agentmemory's 95.2% / 98.6% is an earlier hybrid
> run that its own `benchmark/LONGMEMEVAL.md` labels historical (older pipeline). Its
> current README, measured 2026-10-28, publishes strict recall_all@5 of 84.7% and
> any-hit@5 of 96.2% for the keyless BM25 component alone, over 470 answerable questions,
> so "strict: not published" no longer holds. (2) MemPalace's 96.6% is its raw mode; it
> also reports 98.4% for a hybrid mode on a held-out 450-question subset (50 questions
> used for tuning) and ≥99% with an LLM rerank. The 84.7%, 96.2%, 98.4% and ≥99% figures
> do not share our split or denominator, so they are not head-to-head with Uteke's
> 98.2% / 87.6%; even the 95.2% and 96.6% figures come from the other projects' own
> harnesses. Full detail with sources:
> [Comparison](comparison.md#published-benchmark-figures-cross-source-not-uteke-measurements).

### Honesty notes

- The comparison chart mixes evaluation setups: uteke numbers come from our own
  harness on `longmemeval-s` (cleaned set); competitor numbers are from their
  published benchmark documents (accessed Aug 2026) and differ in embedding
  models and pipeline details.
- The FTS5-only bar is an ablation of our own system, not a competitor.
- Aggregate metrics + per-type breakdown: benchmarks/longmemeval/RESULTS.md in this repo. Canonical raw per-question artifacts are committed under benchmarks/longmemeval/results/ (default 500-question runs for v0.16.0, v0.17.0 and v0.19.0, FTS5 ablation, contradiction segment); recompute any headline number straight from the repo; older exploratory outputs live on the benchmark Modal volume (uteke-longmemeval).

### Reproducibility

An independent local re-run (2026-09-01) of 108 of the 500 questions on a 4-core ARM desktop reproduced the published Modal x86 run: **107/108 questions produced identical per-question rankings**. The single difference was an adjacent-rank near-tie (identical top-10 set, one gold session swapped ranks 5-6) from cross-architecture floating-point noise. Aggregate R@5 on the subset: 96.7% / 99.4% (re-run) vs 96.7% / 100.0% (published). See the [Independent Reproduction section in RESULTS.md](../benchmarks/longmemeval/RESULTS.md) for the full table and reproduction command.

## Environment

| Component | Details |
|-----------|---------|
| Hardware | Oracle Cloud ARM (Ampere A1, 4 vCPU, 24GB RAM) |
| OS | Linux 6.8.0 (aarch64) |
| Rust | 1.92+ |
| Embedding | EmbeddingGemma Q4, 768d, ONNX Runtime CPU |
| Uteke | v0.16.0 validation + v0.17.0 re-validation (2026-09-09) + v0.19.0 re-validation (2026-09-29), all full 500 questions; perf table re-verified on v0.17.0 |

## Methodology

The benchmark uses `uteke bench` which:
1. Generates deterministic synthetic memories (seeded PRNG)
2. Inserts them one-by-one with embedding
3. Runs recall queries at each scale
4. Measures wall-clock time for insert and recall
5. Reports ops/s, latency percentiles, and storage footprint

No external services. No network. No Docker. Just the binary.
