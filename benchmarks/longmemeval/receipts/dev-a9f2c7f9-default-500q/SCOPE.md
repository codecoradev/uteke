# Scope of the numbers in this receipt

**What it measures.** Session-level retrieval on LongMemEval-S: for each question,
whether the gold evidence *session* appears in the top 5 or 10 sessions that
`uteke` returns from the question's haystack. `recall_any@k` needs one gold session
in the top k; `recall_all@k` (strict) needs every gold session; `coverage@k` is the
mean fraction of gold sessions found.

**What it does not measure.**
- It is **not** question-answering accuracy. No answer is generated and no LLM is in
  the retrieval path; a retrieved session can still fail to yield the right answer.
- It is not turn-level retrieval and not the `-M` (long haystack) variant, which has
  not been measured.
- It is not a latency or throughput number (see `benchmarks/internal/`).

**Bases (never mixed in one table).** `full500` = all 500 questions; `answerable` =
the 470 non-abstention questions; `abstention` = the 30 `_abs` questions. The README
headline uses `full500`.

**Determinism.** Retrieval is deterministic; recomputing `summary.json` from the raw
file must match to the last question. A different CPU architecture can reorder
near-tied rankings (documented in `RESULTS.md`).

**Target.** Unlike the other receipts this run validates an **unreleased develop
sha** (`a9f2c7f9`, 2026-12-31), not a release tag. It is the regression guard
required by issue #1886 for the retrieval behaviour that changed after the v0.24.0
run (#1878/#1893 boost rescale, #1904 stable tie order, #1908 filtered recall
depth). The README benchmark numbers stay bound to the newest release receipt;
this receipt documents the develop state between releases.

**Approval.** A number published from this receipt is still an owner-approved claim;
the receipt makes it checkable, it does not change who approves it.
