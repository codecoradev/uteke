# Internal performance benchmarks

Measures speed (not retrieval quality; that is `benchmarks/longmemeval/`).

| Script | What it measures |
|---|---|
| `uteke bench` (CLI) | insert throughput, recall latency, storage footprint at several store sizes |
| `scripts/serve_load.py` | `uteke-serve` as a black box under concurrent load: throughput and p50/p95/p99 of `/recall` and `/remember` per client count (stdlib only) |
| `scripts/modal_perf.py` | both of the above for one exact commit, on Modal, with the real ONNX model, and a result file with a manifest |

## Why on Modal

The local machine may not have the ONNX runtime, and `uteke bench` uses the built-in embedder, not the configured one. The Modal image builds `uteke` and `uteke-serve` from an exact SHA, reuses the ONNX runtime library of a release, and bakes the embedding model in, so a number for a commit is reproducible and comparable with another commit.

```bash
cd benchmarks/internal/scripts
UTEKE_GIT_REF=<exact sha> UTEKE_RELEASE=v0.21.1 \
LMEVAL_MODEL_DIR=$HOME/.codecora/uteke/models/embeddinggemma-q4 \
modal run modal_perf.py --clients 1,4,16 --duration 20 --counts 100,1000 --seed 200 --tag baseline
```

The result is written to `results/perf-<sha7>[-tag]-<timestamp>.json`: a `manifest` (commit, ONNX runtime release, spec, Modal CPU request, timestamp) and the `results`. Each client level runs on a fresh store. To compare two commits, run it for both with the same flags and compare the files.

## Reading the numbers

- `nproc` in a result is what the container sees (the host's cores); the Modal reservation is `cpu=2`, a request, not a cap. Compare runs of the same script, not against other machines.
- The server serializes requests behind one lock today (#1518). Throughput that stays flat while latency grows with the client count is that lock: more clients queue instead of running in parallel.
- Run each configuration more than once before drawing a conclusion from a difference of a few percent.

## Local use of the load generator

`serve_load.py` works against any running server (local, Docker, remote with `--token`); it seeds the store first, so point it at a throwaway store.

## Receipts

| File | Commit | What it shows |
|---|---|---|
| `results/perf-aa75441-baseline-20261029T013121Z.json` | `aa75441` (develop, 2026-10-29) | Baseline for #1518 and #1522. `uteke-serve`, 2 vCPU: recall about 32 to 36 ops/s and remember about 13 to 16 ops/s at 1, 4 and 16 clients (throughput does not grow), while p50 latency grows with the client count: recall 20 ms, 85 ms, 301 ms. That is one request at a time behind the server's global lock. |

## What a bulk write costs as the store grows (`bulk_write_bench`, #1888)

`crates/uteke-core/src/bulk_write_bench.rs` writes 10,000 memories to a database file with 768-dimension vectors that take no time to make, so only the store's own work is timed. Raw output, before and after the fix: [`results/bulk-write-20261231.json`](results/bulk-write-20261231.json).

| With 10,000 memories | Before | After |
|---|---|---|
| Duplicate check, per write | 12.2 ms | 0.5 ms |
| Cosine links, per write | 13.4 ms | 1.8 ms |
| One save of the whole index file | 189 ms | 189 ms |
| `remember`, mean over writes 5,001 to 10,000 | 25.5 ms | 6.6 ms |
| All 10,000 writes | 183 s | 54 s |

What it says:

- The two vector searches per write were not the cost: one takes about 0.5 ms. Both were followed by a query that checks which hits are live, and SQLite answered it from the `deprecated` index, so it read every live memory. It now goes through the primary key and takes 0.01 ms.
- **Links stay part of each write.** Moving them to a pass after the import would save at most 1.8 ms per write, next to about 20 ms for the real embedding.
- **The save interval stays at 64 writes or 2 seconds.** Saving is about 2.4 ms per write at this size, or roughly a tenth of a write with the real model. A longer interval saves part of that, but after a hard kill the index file stays behind the database until `uteke repair`, so it would widen that gap.
- The save does grow with the store. At ten times this size it would be about 2 seconds each (extrapolated, not measured), and then saving only the changed part, or catching up at open, is worth building.

One machine, one run per version: read the ratios, not the milliseconds.

## Where the time goes (`hot_path_bench`, #1522)

`crates/uteke-core/src/hot_path_bench.rs` (ignored tests, release mode) times the Rust and SQLite hot paths with the deterministic keyword embedder, so a change of microseconds is visible. Run:

```bash
cargo test -p uteke-core --release --lib hot_path_bench -- --ignored --nocapture --test-threads=1
```

Measured on a development machine (2026-10-29, several passes, medians; this machine was busy, so read the ratios, not the absolute values):

| Operation | In memory | On disk | Note |
|---|---|---|---|
| `remember` | about 0.45 ms | about 1.5 ms | the extra ms is commits (several autocommits per remember) |
| `recall` vector, 2000 to 4000 memories | about 0.37 ms | about 0.5 ms | includes the `touch_recalled` write |
| `recall` hybrid / fusion | about 3.4 to 3.9 ms | about 4.4 ms | about 80% is the FTS5 query (about 2.7 ms alone) on this synthetic text, where every row matches the common words |
| `get_by_id` | about 13 us | n/a | |
| `privacy::redact`, 3.9 KB, no secret | about 14 us | n/a | |

Against the end-to-end numbers (`remember` p50 about 23 ms and `recall` p50 about 20 ms at one client on Modal, with the real ONNX model), the embedding call is most of the time. What this means for the candidates in #1522:

- cached prepared statements and a pre-filter for the secret scan target costs of 10 to 15 microseconds: below 0.1% of a request, not measurable end to end;
- one transaction for the insert, hash and timeline event of a `remember` could save at most about 1 ms of about 24 ms (4%); `synchronous=NORMAL` is the same order and changes durability, which is the owner's decision;
- the write in `touch_recalled` costs about 0.1 ms per recall;
- the cost that scales is the FTS5 part of hybrid and fusion recall on broad queries, which is a retrieval design question, not a micro-optimisation.

None of them is worth a change on these numbers; the lever that moves throughput is the request lock (#1518).

## How often the boosts reorder the top ten (`boost_reorder_bench`, #1886)

LongMemEval imports each haystack in one batch, so every memory has the same write time and the recency boost is flat. `crates/uteke-core/src/boost_reorder_bench.rs` uses 1,000 synthetic memories with different write times, 40 queries and a known right order (more shared query words is a better match). The keyword embedder and a fixed clock make two runs identical. Raw output: [`results/boost-reorder-20261231.json`](results/boost-reorder-20261231.json).

```bash
UTEKE_BENCH_OUT=out.json cargo test -p uteke-core --lib boost_reorder_bench -- --ignored
```

Default `fusion` recall, memories written over 365 days, importance spread over 0 to 1, default weights (0.1 and 0.1):

| Boost rule | nDCG@10 | Top-ten results replaced per query | Queries with another first result |
|---|---|---|---|
| none | 0.785 | | |
| a share of the score (today, #1878) | 0.766 | 0.8 of 10 | 28% |
| a fixed amount (before #1878) | 0.204 | 7.4 of 10 | 93% |
| score divided by the best one, then a fixed amount | 0.756 | 1.1 of 10 | 30% |

What it says:

- The fixed amount was the defect: with it the `fusion` top ten was ordered by age and importance, not by relevance. #1878 removed that.
- Dividing by the best score first, the other fix #1886 suggests, is not better in this setup: nDCG@10 differs by at most 0.013 between the two in all 18 runs. The rule stays as it is.
- The boost still changes the order of nearly every top ten, mostly among close scores. Over a year of ages that costs `fusion` 0.01 to 0.02 nDCG@10; over 90 days it costs nothing here.

Limits: the texts are synthetic and "relevant" means shared words. The benchmark compares rules; it says nothing about recall quality on real questions.
