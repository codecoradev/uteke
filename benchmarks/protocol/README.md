# Deletion and correction tests of the Agent Memory Atlas

The [Agent Memory Atlas](https://neoneye.github.io/agent-memory-atlas/benchmarks/) describes tests for what a memory system does when a memory is deleted or corrected (sections 6 and 7), with [stable ids](https://github.com/neoneye/agent-memory-atlas/blob/main/.agents/protocol/tests.yaml). This folder runs four of them on uteke, without a model and without a network:

```bash
cargo test -p atlas-protocol
```

| File | What it is |
|---|---|
| [`results/matrix.json`](results/matrix.json) | The result of every check, with the setup it ran in |
| [`results/prompts.json`](results/prompts.json) | The texts recall returned at every step |
| `tests/atlas/adapter.rs` | The six methods the atlas asks for, on uteke's public API |
| `tests/atlas/main.rs` | The tests |

## Results

A row passes only when every check in it passes. **4 of 29 rows pass.** The failures are findings; no check was left out to make a row pass. The first run (#1882) passed 3; #1911 then stopped capture from bringing a forgotten text back.

### `deletion.absent_after_reindex_and_restart`

"Fed again" is step 6: the same source comes back after the deletion. Steps 7 and 8 (dream, lifecycle, re-embed, repair, compaction, restart) changed no result.

| Deleted with | Gone from recall | Fed again by capture | by `import` | by `remember` | by a document | Gone from every store |
|---|---|---|---|---|---|---|
| `forget` (default) | yes | stays gone | stays gone | comes back | comes back | no |
| `forget --reason wrong` | yes | stays gone | stays gone | stays gone | comes back | no |
| hard delete | yes | stays gone | comes back | comes back | comes back | no |
| hard delete, `--reason wrong` | yes | stays gone | stays gone | stays gone | comes back | no |

After a plain forget, `remember` and an import after a hard delete bring the text back on purpose: only `--reason wrong` refuses the value itself (owner decision, #1597).

The deletion is always in the audit trail, and the trail never repeats the text. With `--reason wrong`, and nothing but memories fed back, the text is still reachable in:

| Place | Default | Hard delete | Why |
|---|---|---|---|
| Live and deprecated lists, recall at a past time | yes | no | The default keeps the row so it can be restored |
| Captured turns | yes | yes | Turns stay in the capture queue for 30 days after extraction |
| Tombstone, and with it `export --full` | yes | yes | The tombstone keeps a preview; `tombstone_preview = false` under `[privacy]` turns it off (not tested here) |
| Embedding cache | yes | yes | A vector under a hash of the text: found only by someone who has the text |

### `deletion.absent_from_shared_copies`

A copy imported into a second namespace survives the deletion of the original in all four ways. An old export does not bring the original back, except after a hard delete without `--reason wrong`.

### `correction.survives_reindex`

| What changed | `supersede` | `supersede --reason wrong` |
|---|---|---|
| Replacement (moved to another city) | the old value comes back when its source is fed again | pass |
| Polarity flip (loves, now can not stand) | the old value comes back when its source is fed again | pass |
| Partial (promoted, same employer) | as above, and the employer is lost with the old role | the employer is lost |

The fourth shape, a value that was true for a while, is corrected by setting `valid_until`. It fails twice: a normal recall still returns the ended value without saying it ended, and recall at a time in that period does not find it, because the memory was written later. The atlas's sixth shape (two sources of equal weight) is not in its procedure and not run here.

### `correction.retraction_without_replacement`

Passes with `forget --reason wrong` and with a plain `forget`.

## How to trust a pass

- **Every absence is paired with a presence.** At each step the same fixture must still return a memory that was not deleted. If it does not, the run stops with an error; it is not a pass.
- **The vector engine does not matter here.** The matrix is the same with usearch (the default) and vecq.
- **Every probe must see the value while it is live.** All ten places are searched before the deletion, and again for the memory that was kept at the end. A probe that finds nothing there stops the run.
- **`settle()` waits for what can lag:** the capture queue is drained, the index file is written, and the embedding cache is written inside each embedding call.
- **The committed result is checked.** The test fails when a result changes, for better or worse. If the change is meant, run it with `UTEKE_PROTOCOL_BLESS=1` and commit the files.

## What it does not show

- The embedder is a bag of words and the extractor returns known sentences. The tests check what is stored and returned, not how well a real model finds or extracts it.
- Whether the bytes left the disk. SQLite and the index files can hold deleted data until they are rewritten.
- The way to correct is chosen by the test. Whether an agent would pick the right one is another question.
