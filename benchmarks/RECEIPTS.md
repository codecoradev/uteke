# Benchmark receipts

Every benchmark number we publish (README, blog posts, docs) has a **receipts
directory**: enough to recompute the number and to see what it does and does not
claim. The README benchmark section links to it, and `check_receipts.py` fails CI
when a headline number has no receipt.

```
benchmarks/<benchmark>/receipts/<release>-<strategy>-<questions>/
├── manifest.json   commit (measured SHA, dirty state, tag), dependencies, dataset
│                   sha256 + revision, raw-scores file + sha256, recompute command,
│                   and the headline claims with a pointer into summary.json
├── summary.json    the metrics, recomputed from the raw scores, one block per basis
└── SCOPE.md        what the metric is and is not
```

The raw per-question scores (NDJSON) stay where they already are
(`longmemeval/results/`) and the manifest names them with their sha256, so there is
one copy of each artifact.

## Rules

- **One basis per table.** `full500`, `answerable` (470) and `abstention` (30) are
  separate blocks in `summary.json` and are never mixed in one table.
- **Say what you did not record.** A field that was not captured at run time (a
  dataset revision, a dependency list) says so in the manifest; it is not filled in
  afterwards from memory.
- **Receipts do not approve claims.** A headline number stays an owner-approved claim;
  the receipt makes it checkable.
- **No receipt, no headline.** Changing a README headline without a receipt that says
  the same number fails `check_receipts.py`.

## Claim stamps

A number in our copy goes stale without anybody touching it. So a section that
publishes a measured number (a percentage, a time, a size, "3x smaller") says where
and when it is true, in a comment right under its heading:

```
<!-- true-at: v0.24.0 benchmarks/longmemeval/receipts/v0.24.0-default-500q/summary.json -->
```

First the release or commit the number is true at, then the file that proves it: a
receipt, a results table, a test, or the code that pins a checksum. One stamp per
proof; a section can have several. The file is read in the current tree, not at that
release: a receipt is written after the release it measures.

- **README.md and README.id.md:** `check_receipts.py` fails CI when a section has a
  measured number and no stamp, when the file is gone, or when the stamp names a
  LongMemEval run that is no longer the newest.
- **Copy that lives elsewhere** (landing pages, posts, drafts): same line, by hand.
  Without a comment syntax, write it at the end as `true-at: <release or commit> <file>`.
- **No proof, no number.** If nothing in the repository proves it, measure it and
  commit the result, or leave the number out.
- When you change a number, change its stamp. When you only change the words, do not.

The number of MCP tools has its own check: `crates/uteke-mcp/tests/documented_tools.rs`
compares the docs with the tool list.

## Adding a receipt

1. Copy `longmemeval/receipts/TEMPLATE/` to the new run's directory.
2. Fill `manifest.json` (every field; "not recorded" is an allowed value for a missing
   fact, an empty one is not).
3. Generate the summary:
   `python3 benchmarks/scripts/score_longmemeval.py --data <dataset> --results <raw.jsonl> --write <dir>/summary.json`
4. Set each `headline_claims` value to what `summary.json` says.
5. Link the directory from the README benchmark section and run
   `python3 benchmarks/scripts/check_receipts.py`.

Backfilled example: [`longmemeval/receipts/v0.19.0-default-500q/`](longmemeval/receipts/v0.19.0-default-500q/).
