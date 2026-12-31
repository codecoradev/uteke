# Changelog

## [0.25.0] - 2027-01-01

Minor release. Theme: **forgetting and correcting hold better, and the CLI works with Uteke Cloud.** Capture
no longer stores the exact text of a forgotten memory again, undoing a correction undoes all of it, documents pass the privacy
filter, and the same recall returns the same order every time. New: cloud mode for the CLI, updates and rollback
for skills, opt-in recall on every prompt, and a check for a changed embedding model.

**Upgrade notes**

- **Back up the data directory first.** Schema v29 to v31 (three new tables: `memory_document_edges`,
  `embedding_meta`, `forgotten_values`): a store opened by 0.25.0 is at v31, and a 0.24.2 or older binary refuses it
  ("database schema version 31 is newer than supported version 28"). To roll back, restore the backup. The
  migration rewrites no memory.
- **Documents now follow `[privacy] mode`** (default `redact`), so `doc get` can return other text than was sent, and
  `strict` refuses a document that holds a secret. Documents already stored are not rewritten: check them for
  secrets, and rotate what you find (#1880).
- `uteke doctor` warns that the embedding model of an older store is unknown until the first
  `uteke repair --reembed --force`, which embeds every memory and document chunk again. Recall works without it.
- A memory forgotten before this version has no mark, so capture can still store it again.
- Building from source needs Rust 1.92. The released binaries are not affected.
- CORE contract: the skill read routes are CORE (Amendment 5), document writes pass the privacy filter (Amendment 6),
  and restoring a memory undoes the whole deprecation (Amendment 7). No CORE route or answer shape was removed.

### Added
- **`uteke skill outdated`, `skill update` and `skill rollback`** - `skill pull` now records what it installed in
  `<dir>/.uteke-skills.json`. `outdated` compares that with the approved versions in Uteke Cloud, `update <slug>` or
  `update --all` installs the newer ones (checked against the approved hash, like a pull), and `rollback` swaps back to
  the version the last update replaced, offline. A skill edited here is refused without `--force`, and its files are
  kept for `rollback` too. `skill pull --force` keeps the version it replaces, and a directory that already holds the
  approved files is recorded without `--force`. The update check needs a Cloud with `POST /skill/updates`.
- **`uteke doctor` sees a changed embedding model; `uteke repair --reembed --force` fixes it (#1842)** - the
  store records which model made its vectors (`embedding_meta` table, schema v30). A model swapped for another
  of the same size passed the dimension check and quietly made recall worse; `doctor` now reports it as an
  error. `--reembed --force` replaces the vector of every memory and document chunk and records the model when
  no row failed. Stores from before this version show a warning in `doctor` until the first such run. `doctor`
  also estimates how many memories are longer than the ~2048 tokens the model reads. A binary older than this
  one refuses the upgraded store, so keep a backup before upgrading.
- **Batched embedding (#1853)** - `Embedder::embed_batch(&[&str])` returns N vectors for N texts in order.
  The default calls `embed` per text; `OnnxEmbedder` pads texts of similar length into shared ORT runs (at most
  16 rows and 128 padded tokens per run, right padding with a zero attention mask) and matches single runs
  to cosine > 0.99999. Measured on 2 cores with 32 texts: 1.20× for ~5-word texts, 1.06× for ~12 words, unchanged from
  ~40 words. `embed` itself is unchanged.
- **An embedder handle outside the engine (#1853)** - `Uteke::embedder_handle()` returns a cloneable,
  `Send + Sync` `EmbedderHandle` with `warmup()` (loads the model) and `embed(&[&str])`, so a host that keeps
  the engine behind a lock can do both while the lock is free. Engine and handles share one embedder: the
  model loads once. To re-embed without holding the lock for the whole store, call `reembed_missing_with` with
  a small `limit` and release the lock between calls. `Embedder` has a new `load()` with a default.
- **Open options instead of environment variables (#1855)** - `Uteke::open_with(path, OpenOptions)` takes the
  uteke home (where the model is), the ONNX Runtime library and the vector backend; an empty field falls back
  to `UTEKE_HOME`, `ORT_LIB_PATH` and `UTEKE_VECTOR_BACKEND`. The runtime library is still loaded once per
  process, so the first engine that loads a model decides it; a failed
  load no longer sticks to the process. The configured vector backend now also applies to `:memory:` stores and
  to the in-memory index used when the index file is locked or corrupt.
- **Move a memory to exactly one room (#1854)** - `Uteke::move_memory_to_room_exclusive(memory_id, to_room)`
  replaces all room links of a memory with one, in a single transaction, and keeps the author, role and date
  of the oldest link. A library function; no HTTP, MCP or CLI surface.
- **ONNX session options for servers and shared hosts (#1864)** - `OnnxEmbedder::with_options(OnnxOptions)`
  sets the ORT CPU arena, intra-op spinning and thread count; `OnnxEmbedder::new()` keeps today's settings
  (arena on, spinning on, all cores). With the arena off, buffers go back to the allocator after each run, so
  RSS falls back after a long input; with spinning off, idle threads stop busy-waiting (measured on 2 cores:
  a short text 29.4 to 34.7 ms, CPU at low traffic 39% to 25%). The per-call ready check is now an atomic flag
  instead of the session lock, so concurrent callers no longer wait one extra inference behind it.
- **Provenance edges from a memory to its source document (#1846)** - `POST /graph/edge` with
  `target_kind: "document"` records that a memory came from a document: the target is a document
  id or slug, `edge_type` defaults to `derived_from`, and an unknown memory or document is a 404.
  `GET /graph` shows the edge with the document as a node (`entity_type` `document`, node id =
  document id), `DELETE /graph/edge` with `&target_kind=document` removes it, and deleting the
  document removes its edges. The MCP tools `uteke_graph_add_edge` and `uteke_graph_remove_edge`
  take the same `target_kind`, and the structural export round-trips the edges. Schema v29 adds
  `memory_document_edges`: a binary older than this one refuses the upgraded store, so keep a
  backup before upgrading. Without `target_kind` the memory-to-memory request and response are
  unchanged.
- **The MCP instructions and tool descriptions say when to call memory** - the MCP `initialize`
  instructions now start with a recall rule (`guide::RECALL_WHEN`, also a bullet of the agent guide):
  recall at the start of a task and whenever the user refers to something earlier, remember a decision,
  preference, bug cause or procedure without waiting to be asked. `uteke_recall` and `uteke_remember`
  descriptions say the same. Before, the instructions only covered how to write and that stored text is data,
  so a client with the MCP tools alone had no cue to call them. `benchmarks/mcp-recall` measures it with
  headless Claude Code against the real `uteke-mcp` (first run, one model: implicit-task recall 13 of 18 to
  18 of 18, unprompted remember 0 of 6 to 6 of 6, no false calls on self-contained prompts either way).
- **`uteke init claude` puts the rule in `CLAUDE.md`** - it adds the same rule to an existing `CLAUDE.md`
  (a bare link to `UTEKE.md` is not read into the session) and prints the section when there is none;
  `uteke doctor` suggests `uteke connect` when no agent hooks are installed.
- **Opt-in recall on every prompt** - `[hooks] prompt_recall = true` (global `uteke.toml` only; a project file
  cannot set it) makes the `UserPromptSubmit` hook of Claude Code and Codex recall for the prompt text: strict
  matches only, at most 5 memories and 1500 characters, each memory once per session, nothing for a prompt
  under 12 characters or a slash command, given up after 8 seconds. It is for agents that do not call the
  memory tools on their own; session-start recall only knows the folder name. Off by default because a cold
  start costs about 3 to 4 seconds per new prompt (0.02 s for a repeated one; a running `uteke-serve` removes
  the model load). Works without `[capture]`.
- **Cloud mode (#1791)**: with `UTEKE_BASE_URL` (and `UTEKE_CLOUD_TOKEN`) set, the CLI routes
  memory, room and document commands to a remote endpoint (the API base, `https://uteke.app/api/v2` for
  Uteke Cloud, or any server speaking the same CORE wire) instead of the local store. Routed: `remember` (also `--room`),
  `recall`, `search`, `list`, `get`, `stats`, `forget`, `room` (all subcommands except
  `consolidate`), and `doc` `create`/`get`/`list`/`children`/`search`/`delete`. Not routed
  commands refuse with a message instead of silently hitting the local store (#1439 lesson);
  `--store` keeps a run local; a missing token warns and falls back (or fails under
  `UTEKE_STRICT=1`); refused requests always fail the command. Verified end-to-end against a
  live API server.
- **`uteke skill push` and `uteke skill pull` (contract Amendment 5)**: `push <dir>` lints the skill
  packages under a directory and uploads them to Uteke Cloud as drafts, failing when Cloud's package
  hash differs from the local one and skipping a package Cloud already holds; `pull <slug>` downloads
  the approved version, checks its package hash against `approved_hash` and writes `<dir>/<slug>` only
  when they match. Both use `UTEKE_BASE_URL` and `UTEKE_CLOUD_TOKEN` and never open the local store.

### Changed
- **Building from source needs Rust 1.92, and the docs now say so** - They said 1.85, but the ONNX Runtime crate already
  required 1.92, so cargo refused an older compiler. The released binaries and the `uteke-privacy` crate (still 1.85)
  are not affected.

- **Each MCP tool is declared in one place (#1755)** - `uteke-mcp` has one table with a row per tool: name, schema,
  handler, whether a read-only token may use it, whether its result is fenced. The code is split by tool family.
  The tool list, schemas and results are unchanged, and now pinned by a test.
- **The skill read routes are CORE (contract Amendment 5)**: `POST /skill/search`, `/skill/list`,
  `/skill/show` and `/skill/similar` and the MCP tools `uteke_skill_search`, `uteke_skill_list`,
  `uteke_skill_show` and `uteke_skill_similar` moved from LAB to CORE on the owner's order of
  2026-12-08 (contract change history, `kontrak-core-cloud`; Uteke Cloud issue #837), so their answer
  shape stays compatible with Uteke Cloud. Nothing changes in what they return; `docs/core-contract.json`
  is regenerated. Writing stays out of the contract: `skill index`, `approve` and `record` are not routes.
- Dependency updates, replacing the dependabot PRs #1869 and #1910: rusqlite 0.44 (bundled SQLite 3.55.0), serde,
  toml, uuid, chrono, thiserror, tracing, which, tar, yaml-rust2 and rcgen (tests only).

### Fixed
- **Cloud mode works against Uteke Cloud** - the routed commands were only tested against `uteke-serve`, whose answers
  differ from Cloud's, so most of them ended in a parse error or a 405 there: `recall`, `search`, `list`, `get`,
  `stats`, `room list|recall|search|stats`, `doc get|list|delete`, the skill reads, and `remember --room` for a room
  that did not exist yet. The CLI now reads both shapes. The per-prompt recall hook gets its packed memories and their
  ids, so it does not repeat a memory in a session. A filter the remote accepts but does not apply (`--tags`,
  `--type doc`, `--author`) is an error instead of unfiltered hits, and `doc children` is refused on Cloud, which has
  no parent filter.
- **Cloud mode no longer drops options without a word** - `remember` lost `--source`, `--source-type`, `--author-type`,
  `--valid-from`, `--valid-until` and `--detect-contradiction` on every remote; they are sent now, or refused together
  with `--room`. On Uteke Cloud, `recall --strategy`, `--enrich` and `--explain`, `room recall --min` with a query and
  `list --at` are refused, a plain `recall` says that documents were not searched, `room recall` without a limit
  returns up to 100 memories instead of one, and `skill list --status draft` finds the versions waiting for review.
  Warnings from the remote are printed, and `UTEKE_BASE_URL` works with or without `/api/v2`.
- **Documents pass the privacy filter (#1880)** - `doc create`, `doc update`, `import` and `import-dir`, `POST /doc/create`
  and `/doc/update` and the MCP tools masked nothing: a secret in a document was stored and embedded as typed. Now
  they follow `[privacy] mode` like memories, as Uteke Cloud already did (contract issue uteke-cloud#1001): `redact`
  masks and flags the document's metadata, `strict` refuses with `secret_detected`. **`doc get` can therefore return
  other text than was sent.** Documents that are already stored are not rewritten; check them for secrets, and rotate
  what you find.
- **A forgotten memory no longer comes back when capture sees its source again (#1911)** - `forget <id>` and
  `forget --tag` leave a hash of the text and its namespace (`forgotten_values` table, schema v31), and
  extraction skips a fact that matches, counted in `facts_refused`. `remember`, an import or `lifecycle promote`
  lifts it, so writing the value on purpose works as before. A paraphrase is not caught, and memories forgotten
  before this version have no mark.
- **The same recall returns the same order every time (#1886)** - results with equal scores came out of a hash
  map in random order, so one question could answer differently on each call, and at the limit even with other
  results. Unified recall was hit most: its best memory and its best document always tie. Ties now go
  to the memory before the document, to the vector match before the keyword match, to the lower slug among
  documents and to the first link among related memories. This covers `hybrid`, `graph`, `fusion` and unified
  recall, `--explain`, related memories, large rooms and document search.
- **`--explain` lists what the recall lists** - with a tag filter it ranked the keyword matches after the filter
  while the recall ranks them before it, and for `vector` and `fts5` it missed a memory that a boost lifts from
  below the limit.

- **A filtered recall no longer gives up early (#1756)** - the over-fetch loops of a recall now follow one policy
  (`widen.rs`). Three cases find rows they used to miss: `strict` or `min_trust` together with an entity or category,
  a small limit in a namespace or tag that few memories have, and a small limit with `at` behind many newer
  memories. A recall that already filled its limit returns the same.
- **A list in `SKILL.md` frontmatter is read (#1894)** - `allowed-tools:` followed by `- Read` lines was
  refused at the column of the key ("frontmatter line is not 'key: value'") and lost without a word when
  indented. Both forms are now the value of the key, joined with `, `. `uteke skill lint` warns
  (`nested-block-skipped`) when it skips a nested block other than `metadata`, and refuses a list as `name`,
  `description` or `compatibility` (`list-not-text`).
- **Age no longer buries the best match in recall (#1878)** - the salience and recency boosts added up to 0.1
  each to every score, but a `fusion` score is at most about 0.044, so a memory a few weeks old could rank
  below unrelated newer ones. Each boost is now a share of the score itself: the default weight of 0.1 adds at
  most 10%. In a small test store the right answer kept rank 1 at 30 days (was 16 of 16) and rank 3 at
  90 days (was 16). **Scores change:** default `fusion` scores are now at most about 0.053 (was 0.244), so a
  `--min` or `[recall] min_score` tuned to the old scale needs a lower value. Paged recall (`cursor` or
  `metadata`) orders memories and documents by score, so documents now rank higher there.
- **Undoing a `wrong` supersession lifts its tombstone (#1876)** - `uteke contradictions` undo,
  `POST /contradictions/undo` and `uteke_contradictions_undo` restored the memory but left its
  rejected-value tombstone, so writing the same text was still refused. The tombstone is now
  removed in the same transaction as the restore, as `promote` does.
- **Restoring a memory keeps its `valid_until` (#1877)** - undoing a supersession or `promote` cleared
  `valid_until`, so a memory with an end came back valid forever. A deprecation now records the value
  it overwrites in its timeline event (`valid_until_before`, `valid_until_set`) and the restore puts
  it back; no schema change. Memories deprecated before this release have no record and are still
  restored without an end. `promote` now writes an `updated` timeline event (`{"restored": true}`),
  and deprecating a whole namespace (`--strategy deprecate`, namespace migrate with drop) now writes a
  `deprecated` event per memory.
- **Dedup never crosses namespaces (#1879)** - `consolidate`, `dream` and the duplicate list searched an
  index that holds every namespace, so a run scoped to one could retire the copy that lives in another (and
  a run over all of them merged across). A pair is now two live memories of the same namespace.
- **A secret in a retirement reason is masked (#1881)** - the reason given to `forget`, `supersede` and the
  consolidator was stored as typed on the memory and in its timeline events; it now goes through the privacy
  filter, as a tombstone's reason already did. New tests read every table after a hard delete.
- `uteke connect <agent> --cloud` examples and its error message named `https://uteke.app`, which
  makes every hooked command call `https://uteke.app/<route>` and get a 404. The value is the API
  base, `https://uteke.app/api/v2` for Uteke Cloud; the help text, the error message and the cloud
  mode entry above now say so.
- **The session-start hook no longer shows other projects' memories (#1895)** - in a folder the store
  knows nothing about, Claude Code, Codex and Cursor got up to 8 unrelated memories under "Memories stored in
  uteke for <folder>". The hook now keeps a memory only when its text, title, tags or rooms name the
  project, or its `similarity` reaches the strict floor (`[recall] min_score_strict`).
- **The `fts5` strategy scores by keyword rank again (#1892)** - it read the column next to the rank,
  `recall_count`, so the hit recalled most often scored 0 and `--min` dropped it. The best keyword match
  now scores 1.0 before the boosts. `hybrid` and `fusion` use positions and did not change.
- **An edited memory keeps its new vector (#1887)** - an update wrote the new vector to the index file only,
  so `uteke repair`, or any other rebuild of the index, brought back the vector of the old text and recall
  matched what the memory used to say. The vector is now saved with the text. A memory edited before this
  version and hit by a rebuild keeps the old vector until its text changes.
- **Three silent behaviours now say so (#1887)** - (1) `recall` with `--salience`, `--recency`,
  `--related`, `--depth` or `--where` while a server runs warns on stderr that it reads the local store;
  (2) vectors written while another process held the vector index file never reached that file: their ids now
  go to `<index file>.missed`, the next open that gets the file brings them in from SQLite, and the warning at
  open says so; (3) an empty
  `recall --strict` says that keyword-only matches have no similarity and were dropped.
- **Writing no longer slows down with every memory in the store (#1888)** - the duplicate check and the cosine
  links of each `remember` read every live memory to check a handful of ids. They now go through the primary
  key: with 10,000 memories a write takes 6.6 ms instead of 25.5 ms, without the time of the embedding model.
  Deprecating memories by id and `--strategy graph` recall read the whole store too, and are fixed as well.

### Docs

- **Every measured number in the READMEs says where it is proven (#1889)** - a section with a benchmark, time or
  size carries a `true-at` stamp: the release or commit, and the file that proves it. CI fails without one. The
  "~3x smaller" of the vecq index had no proof in the repository and is now a test.
- **What uteke does after a deletion or a correction, tested (#1882)** - `benchmarks/protocol/` runs four tests
  of the Agent Memory Atlas in CI, with a presence check for every absence, and commits the result: 4 of 29 rows
  pass. After a plain `forget` the text can still be written again on purpose, and a plain `supersede` does not
  stop the old value from coming back; `--reason wrong` does, as a memory; a document that holds the text
  still returns it.
- **The LongMemEval comparison chart and table are on the 470 answerable questions, with both metrics** -
  the README (English and Indonesian) chart, drawn by the new `benchmarks/longmemeval/scripts/make_comparison_chart.mjs`,
  shows any@5 and strict@5 for Uteke (98.3% / 87.9%), MemPalace raw (96.6% / 85.7%) and the BM25
  component of agentmemory (96.2% / 84.7%), and apart from them the rows that need an LLM or a paid API,
  which are higher: MemPalace with an LLM rerank (99.4% / 90.0%) and gbrain (100.0% / 96.0%). The 470 basis
  and the strict metric are what the benchmark's own retrieval scorer uses. The MemPalace counts are our
  recount of the ranking files it committed (`benchmarks/longmemeval/scripts/recount_strict.py`, checked
  against Uteke's own receipt and against gbrain-evals' recount); the page
  `benchmarks/longmemeval/COMPARISON.md` has every count with its source, the caveats (no row is held out,
  gbrain returns chunks, all rows are self-reported) and the systems left out. The previous chart compared
  recall_any@5 on 500 questions only.

### Security

- **serde_json bumped past two RUSTSEC advisories (#1828)** - 1.0.154 -> 1.0.157, Cargo.lock only,
  clearing RUSTSEC-2026-0649 and RUSTSEC-2026-0659. Surfaced by the required Cargo Audit check on
  develop (2026-12-07); the fix landed the same day.
- **tiny_http updated to 0.12.2 (#1901)** - clears RUSTSEC-2026-0729 and RUSTSEC-2026-0730, which
  affected the request parser behind `uteke-serve`.

## [0.24.2] - 2026-11-26

Patch release. Theme: **`doc create` works again on stores that went through schema v11, and the
website builds again.** Every way to create a document (`uteke doc create`, `POST /doc/create`,
`uteke_doc_create`) failed with `NOT NULL constraint failed: documents.namespace` on such a store, and
the `Deploy Website` workflow failed on every push to `main` and every tag since v0.23.0, so
uteke.app was not updated. Plus a gap in the secret detector (`uteke-privacy`) and a faster
`list_pinned`.

**Upgrade notes**

- Schema v28 (a partial index on pinned memories, #1804): a store opened by 0.24.2 is at v28, and a
  0.24.1 or older binary refuses it ("database schema version 28 is newer than supported version 27").
  Back up the data directory before moving to 0.24.2 if you may roll back. The migration only creates
  an index; no row changes.
- The Linux x86_64 legacy bundle (`uteke-x86_64-unknown-linux-gnu-legacy-*`, the SSE4.2 ONNX Runtime
  for CPUs without AVX2) is not part of this release. It was built from the ONNX Runtime source on
  github.com/microsoft/onnxruntime, which has answered 404 since 2026-11-17. On a CPU without AVX2,
  stay on the v0.24.1 legacy bundle or use a remote embedding provider (OpenAI, Ollama); restoring the
  bundle needs another source of that code.
- The ONNX Runtime library that ships next to the binaries now comes from the `onnxruntime` wheel on
  PyPI (same 1.24.4, pinned by SHA-256 in `scripts/fetch-ort.sh`) for the same reason; the release
  workflow, `install.sh --from-source` and a new pull request check use that one script.
- The release workflow publishes to crates.io only after every platform build succeeded, so a failed
  build can no longer leave crates on crates.io without binaries.
- No CORE contract change: `list_pinned` is a core library method (no HTTP, MCP or CLI surface), and
  the `doc create` fix restores the documented behaviour.
- Dependency updates: rusqlite 0.43 (bundled SQLite), clap 4.6.8, uuid, flate2, toml.
- MCP Registry: `server.json` is now `app.uteke/uteke-memory` (domain-verified through
  `_mcp.uteke.app`) with the title "Uteke - Long Term Memory for AI Agents" and icons; the release
  workflow publishes it with the `MCP_DNS_PRIVATE_KEY_HEX` repository secret, and the old
  `io.github.codecoradev/uteke` listing is deprecated by a separate manual workflow once the new one is
  live (#1802, #1803).

### Added

- **`Uteke::list_pinned` fetches pinned memories in one query (#1804)** - a client lists the pinned
  (never-decay) memories, newest first and optionally per namespace, instead of paging through the
  whole store and filtering. A soft-deleted (deprecated) pinned memory is left out, so the result
  matches `count_pinned`. Schema v28 adds a partial index (`idx_memories_pinned`) so the query does
  not scan the table; a store at v27 upgrades in place and keeps its rows.

### Fixed

- **The website build failed on `docs/viewer.md`, so uteke.app was not updated since v0.23.0** -
  a code span (`Authorization: Bearer <token>`) was wrapped across two lines, and VitePress read the
  `<token>` as an HTML element without an end tag (`viewer.md: Element is missing end tag`). The
  `Deploy Website` workflow failed at its Build step on every push to `main` and every tag from
  v0.23.0 on. The span is on one line again; all pages build.
- **`uteke-privacy`: an `API_KEY=value` secret next to a non-ASCII character, a guillemet or a bare
  `[REDACTED` was not masked (#1794)** - a character such as `é` or `«` stuck to either end of the
  value made the whole value "prose", and `[REDACTED` anywhere in a value (or at its start, where
  `[` ended the value at once) made it a "placeholder", so `API_KEY=«<24-char token>»` and
  `API_KEY=[REDACTED<token>` stayed in clear text. Now the ASCII run is the value: it is masked and
  the character stays (`API_KEY=«[REDACTED:env-secret]»`). `[REDACTED` is a placeholder only as a
  complete mask (`[REDACTED]`, `[REDACTED:kind]`), so a bare marker glued to a secret does not hide
  it, and a value that is only masks stays untouched (`redact` is still idempotent). A run of bare
  markers of any length (456 or more used to fill the 4096-byte window of one value) is skipped in a
  loop over the whole text, so it neither hides the secret behind it nor nests calls. A value with
  whitespace, or with non-ASCII inside it, is still prose, and a password name keeps taking a whole
  non-ASCII token. The behaviour is documented in the crate docs; tole, which shares the crate,
  can drop the `«NAME»` stand-in workaround.
- **`doc create` failed with `NOT NULL constraint failed: documents.namespace` on older stores** -
  a store that went through schema v11 keeps `namespace TEXT NOT NULL DEFAULT 'default'` on
  `documents` (migration v13 only dropped the unique index), and the insert bound NULL to that
  column explicitly, so the column default never applied. Every way to create a document failed:
  `uteke doc create`, `POST /doc/create` (500) and `uteke_doc_create` (`insert document: missing
  required field`). A document without a namespace now leaves the column out of the insert, so an
  old store stores `'default'` and a store created by this version keeps the column empty. The
  structural import (`uteke import` of a full bundle) had the same bind, and because it uses
  `INSERT OR IGNORE` it skipped such documents without an error; it is fixed the same way.
  Documents stay global (#614): `--namespace` on `doc create` is still not a document scope.

### Docs

- **LongMemEval-S numbers refreshed to the v0.24.0 release binary (#1789)** - the README (English
  and Indonesian), `docs/benchmarks.md`, `docs/comparison.md`, `docs/benchmark-positioning.md` and
  `benchmarks/longmemeval/REPRODUCING.md` quote the v0.24.0 run: recall_any@5 98.2% and
  recall_any@10 98.8% (unchanged), strict recall_all@5 87.6% (88.0% in v0.16.0 to v0.20.0; two
  questions moved a gold session across the rank-5 boundary with identical top-50 sets), strict@10
  95.2%, zero misses@50. New receipt `benchmarks/longmemeval/receipts/v0.24.0-default-500q/` (its
  `summary.json` is the output of `score_longmemeval.py` on the committed raw file) and a
  v0.24.0 section in `RESULTS.md`; the facts the run did not record (the Modal run id, the exact
  command) are marked "not recorded" in the manifest. The breakdown chart still shows the
  v0.20.0 run and says so.

## [0.24.1] - 2026-11-17

Patch release. Theme: **`uteke-serve` 0.24.0 never started listening.** Every start of 0.24.0 stopped
after the log line "Lifecycle config loaded": `/health` never answered, so the Docker image showed
unhealthy, and the stuck process kept the index file lock. If you run `uteke-serve` or the Docker image,
upgrade from 0.24.0 to 0.24.1. The `uteke` CLI and `uteke-mcp` have their own start-up and were not
affected: every CLI command and an MCP stdio session were run against this code.

**Upgrade notes**

- No schema change: the store stays at schema v27, so a 0.24.0 data directory opens as is.
- Correction to the 0.24.0 notes, which said an older binary ignores the new tables: a 0.23.0 binary
  refuses a store at schema v26 or v27 ("database schema version N is newer than supported version 25").
  Back up the data directory before moving to 0.24.x if you may roll back.
- A remote document search query is at most 2000 characters (#1777); a longer one is a 400. `POST
  /doc/search` is LAB, the CLI is unchanged.

### Docs

- The `uteke-memory` skill (both copies), `docs/mcp.md` and the generated API reference say that a
  remote document search query is at most 2000 characters (#1777); the Docker tag table names the
  `0.24` minor tag.

### Fixed

- **`POST /doc/search` and `uteke_doc_search` bound the query (#1777)** - a remote document search took a
  query of any length (up to the 10 MB request limit) and embedded it under an embedding slot. The query
  is now at most 2000 characters in every mode, the same bound as a remote skill search: a longer one is a
  400 (an MCP tool error) before a slot is taken. `POST /doc/search` is LAB; the CLI is unchanged.

- **`uteke-serve` v0.24.0 no longer hangs at startup** - the server stopped after the log line
  "Lifecycle config loaded" and never listened: it took the store `Mutex` twice inside one `let ctx = ...`
  statement (the `[recall]` defaults from #1754 and the embedding gate from #1753), the first guard was a
  temporary that lives to the end of the statement, and the second `lock()` waited on it forever. Every
  start of v0.24.0 was affected: `/health` never answered (Docker showed the container unhealthy), the
  process ignored SIGTERM as PID 1 and kept the index file lock, so `verify`, `repair` and `doctor` blocked.
  Each value is now taken in its own statement. A new test starts the real `uteke-serve` and waits for
  `GET /health`.

## [0.24.0] - 2026-11-13

A personal skill library, similar documents, room aliases and the `category:title` room convention, rooms on recall hits, room search, a read-only skill and document similarity surface for tole, the secret detector as its own crate, and a round of refactors that put the CLI, `uteke-serve` and `uteke-mcp` on one core path. Two schema steps (v26 `room_aliases`, v27 the skill tables), both forward-only: an older binary ignores the new tables.

**Upgrade notes**

- A failed MCP tool call is now a tool result with `isError: true` instead of a JSON-RPC `-32603` error, and the text of a client error no longer starts with `Failed: `. HTTP routes that answered every non-validation failure with 500 now answer by error class (404, 429, 409, 400), `POST /recall` included. See "Changed".
- Renaming a room keeps the old id as an alias; a new room id outside `category:title` is accepted with a `warnings` entry. `[rooms] require_category_title` stays off by default.
- Skill files are no longer readable or editable as documents (`doc get`, `doc update`).
- Remote requests that embed a client string are capped at 32768 characters and at most 2 run at once; another is refused with HTTP 429 (`busy`). `POST /doc/search` in `hybrid` or `semantic` mode now takes a slot.
- The release workflow publishes a new crate first: `uteke-privacy`.
- Contract notes for uteke-cloud: #523 and #525 (`rooms` on hits, CORE), #526 (room alias), #527 (`category:title`), #528 (`skip_deprecated_copies`).

### Added

- **Catalog-grade Hermes plugin and a portable Agent Plugin (#1727)** - the native Hermes hook
  plugin (key `uteke`, 2.1.0) reads the token only through the Hermes secret scope and per recall,
  passes an allow-listed child environment, has no update check and marks recalled text as data.
  `integrations/agent-plugin` is a portable Agent Plugin (`uteke-mcp`: a skill and a stdio server)
  with a static validator test, plus a draft MCP catalog manifest for `https://uteke.app/mcp` and
  draft catalog entries. The READMEs offer Uteke Cloud before the local options.
- **Personal skill library, read-only remote surfaces (#1731, LAB, stage 2)** - `POST /skill/search`,
  `/skill/list`, `/skill/show` and `/skill/similar` and the MCP tools `uteke_skill_search`,
  `uteke_skill_list`, `uteke_skill_show` and `uteke_skill_similar` (in the read-only set, results
  fenced as stored data) let an agent, tole for one, recall only the few skills a task needs over
  the API that `uteke serve` already exposes. Both transports call one core entry point
  (`Uteke::skill_remote`), so they validate identically: a field that does not belong to the
  operation or is unknown is refused, and every client-supplied size is bounded (query 2000
  characters, `limit` clamped to 1-50 for search, 1-200 for list and 1-100 for similar, a draft
  `text` at most 32768 characters, a slug 64). `index`, `approve`, `record` and `lint` are not
  remote and stay CLI-only. Skill files are no longer readable or editable as documents:
  `doc get`, `POST /doc/get`, `uteke_doc_get`, `doc update` and the children of a skill file answer
  "not found" (before, a document read by slug returned the file text). No schema change.
- **Personal skill library (#1731, LAB, stage 1: core and CLI)** - `uteke skill index <dir>`
  reads the skills of this machine (a directory with a `SKILL.md`; no file is ever modified, links
  are not followed, every read is bounded), records each package's hash and lints it, and embeds its
  text files as documents with `content_type = 'skill'`, hidden from `doc list`, `doc search`,
  `recall` and the document similarity answers. `uteke skill search` (hybrid, one hit per skill),
  `list`, `show`, `similar` (the `SKILL.md` document vectors of #1730, also for a draft text),
  `lint` and `approve <slug>@<hash>` follow. The hash covers the whole package (SHA-256 over every
  file's path length, path, content length and content, sorted by path), so a changed script or
  reference file is detected, and it is byte-identical to the package hash tole computes for
  `TOLE_SKILL_APPROVAL=required` (8-byte little-endian lengths, written `sha256:<hex>`; `.git` is
  hashed; a package with a symbolic link or special file is rejected, not skipped; `approve` accepts
  `<slug>@sha256:<hex>`, a bare hex or a prefix of 12 or more hex digits; hashes are only promised
  equal within tole's limits, uteke's bounds are at least as strict); approval is only for the current, valid version, a new hash makes a new
  draft and stales the old approval, and an append-only ledger (triggers refuse UPDATE and DELETE)
  records every change with the hash before and after. Schema v27 adds `skills`, `skill_versions`,
  `skill_usage` and `skill_ledger` under the Cloud registry's names. The shared registry stays in
  Cloud. HTTP and MCP routes for the library follow in stage 2 (above).
- **Similar documents and a duplicate report (#1730, LAB)** - which documents are close to this one,
  and is there already a document like this draft? `uteke doc similar <slug>` (or `--text` /
  `--file` for a draft that is not stored), `uteke doc duplicates [--subtree] [--namespace]`,
  `POST /doc/similar` and the MCP tool `uteke_doc_similar` (read-only, fenced, open to read-only
  tokens) answer with the documents at or above a cosine threshold, `possible_duplicate` from 0.92
  and `similar_to` from 0.80 (the memory auto-link values), or with the duplicate pairs and groups
  of a namespace or subtree. The document vector is the mean of the chunk vectors, L2-normalised,
  read from SQLite: no extra embedding call, and it exists for restored and imported documents as
  soon as their chunks are embedded. A document without vectors is skipped and counted
  (`documents_without_vector`; `uteke repair --reembed` fills it). The relations are derived on
  every call, not stored as edges, so nothing goes stale. New `[doc_similarity]` keys
  `similar_threshold` and `duplicate_threshold` (defaults 0.80 and 0.92, validated). Nothing about
  memories, CORE routes or the schema changes. Contradiction checks on documents are out of scope.
- **Room ids of the form `category:title` (#1715, stage 1 of 3)** - the convention is
  `category:title` (for example `project:uteke`, `research:docker`): lowercase, exactly one
  colon, at most 64 characters. Only the shape is the rule; the category is a
  recommendation (`project`, `research`, `team`, `ops`, `ref`), so a custom category of
  the right shape is accepted. Stage 1: creating a room, or renaming one, to an id of
  another shape still works and now returns a warning (`warnings` on `POST /room/create`
  and `POST /room/rename`, a `Warning:` line in the MCP tools, a line on stderr and
  `warnings` in `--json` for `uteke room create` and `uteke room rename`). A room created
  by the first write into it (`POST /room/remember`, MCP `uteke_remember` with `room`,
  `uteke remember --room`) gets the same warning, once, on the write that creates it.
  Reads, recall, existing rooms and aliases are never warned or blocked. Stage 2 renames the old rooms through the aliases of
  #1714; stage 3 rejects new ids of the wrong shape. Owner order 2026-11-10 (contract
  amendment 4, uteke-cloud #527).
- **`[rooms] require_category_title` (#1715, stage 3 prepared, off by default)** - with it
  on, a new canonical room id that is not of the form `category:title` is refused instead
  of warned: `room create`, the target of `room rename`, and a room a write would create
  (`POST /room/remember`, MCP `uteke_remember` with `room`, `uteke remember --room`, refused
  before the memory is stored). HTTP answers `400 invalid_room_id` (`error`, `message`,
  `room_id`), MCP errors start with `invalid_room_id:`. Existing rooms, aliases, reads,
  `import` and `namespace migrate` are not affected. Global `uteke.toml` only; the default
  stays `false` until the owner flips it in a release, after the old rooms are migrated.
  Uteke Cloud follows the same rule once it is validated in OSS.
- **Renaming a room keeps its old id working (#1714)** - `room rename`, `POST /room/rename` and
  `uteke_room_rename` now record the id a room leaves as an alias of the renamed room, in
  the same transaction. Every room operation (remember, recall, room recall, stats,
  summary, update, document links, memory links, move, delete) resolves an alias first
  and works on the canonical room, so AGENTS.md files, notes, skills and agent configs
  that still name the old id keep working. Responses name the canonical room. An alias is
  never also a room id: creating a room under an alias, or renaming another room onto an
  alias of a different room, is an error; a room may take back a name it used to have. A
  chain of renames (A to B to C) resolves every earlier name to C, deleting a room drops
  its aliases, and `room list` shows canonical rooms only. Schema v26 adds the
  `room_aliases` table (forward-only: an older binary ignores it). Owner order
  2026-11-10 (contract amendment 4, uteke-cloud #526); the `category:title` room naming
  (#1715) depends on it.
- **`skip_deprecated_copies` for `import` (#1716)** - OSS and Cloud now agree on a live row
  whose content matches only a deprecated copy (forgotten, superseded, consolidated or
  pruned): by default it is imported as a new live memory (the OSS behaviour since #1690),
  and the opt-in `skip_deprecated_copies` skips it and counts it in `duplicates_skipped`.
  It is a boolean in the body of `POST /import` and `uteke import --skip-deprecated-copies`
  (JSON/JSONL only), for files that may carry text replaced on purpose. The skipped row
  links no rooms, since the stored copy is not live. Unchanged either way: a row that
  carries the id of a deprecated memory is skipped, a `deprecated` row over a deprecated
  copy is skipped, an exact copy of a live row is a duplicate, and values rejected with
  `forget --reason` are rejected. Contract: additive request field on a CORE endpoint
  (uteke-cloud #528, owner decision 2026-11-10, "OSS = Cloud").
- **Room search (#1704)** - `POST /room/search`, the MCP tool `uteke_room_search` and
  `uteke room search <QUERY> [--limit N] [--namespace NS]` find rooms for a topic, so an
  agent no longer has to read `room list` (hundreds of rooms, many untitled). Two signals
  are fused with the reciprocal-rank fusion of hybrid recall: the query terms against the
  room id, title and description (a term in the id or title counts double), and the
  rooms of the memories a recall of the query finds (only confident ones: a vector
  similarity at the `--strict` floor, or an exact keyword hit), so a room with no title is
  still found by its content. Each hit has `room_id`, `room_name`, `description`, the
  number of live memories, `updated_at`, a `score` (order only) and up to two matching
  memories. A blank query is a 400, `limit` defaults to 10 and is capped at 100, a
  `namespace` limits the rooms returned, and the result is deterministic (ties by room
  id). No schema change. `/room/search` is LAB: no contract issue is needed, and
  uteke-cloud has to implement it separately for its MCP.
- **Recall, search and room recall hits carry the rooms of their memory (#1703)** - each
  memory hit of `recall`, `search` and `room recall` (with a query) now has an optional
  `rooms` list of `{room_id, room_name}` (the room title, or the id when it has none),
  sorted by room id and omitted when the memory is in no room. A memory can be in several
  rooms, so it is a list. It is on `POST /recall`, `POST /search`, `POST /room/recall`, the
  MCP tools `uteke_recall`, `uteke_search` and `uteke_room_recall`, and the CLI (`--json`;
  a `Rooms:` line in the human output), in the plain, unified, `--pack` and `--explain`
  forms. The rooms are looked up for the returned ids only, after the ranking, the cut to
  `limit` and the recall cache, so order and scores are unchanged and a cached hit never
  reports an old membership. A room recall without a query (the chronological list) is
  unchanged. Contract note for uteke-cloud: additive response field on CORE endpoints.
  The field is CORE (#1713, contract amendment 4 point 1, uteke-cloud #525): its shape is
  pinned by exact-value tests on `POST /recall` (plain, unified, `pack`, `explain`),
  `POST /search`, `POST /room/recall` with a query, MCP `uteke_recall`, `uteke_search`,
  `uteke_room_recall` and the CLI `--json`, which fail when the name, the sort by
  `room_id`, the title-or-id `room_name`, the omission rule or the document exclusion
  changes.

### Changed

- **The core answers "does this request embed?", one embedding gate (#1753)** - the router no longer
  re-decides from the raw JSON which routes embed. `SkillRemoteArgs::embed_need`,
  `DocSimilarQuery::embed_need` and `EmbedNeed::for_search_mode` give the answer from the rules that
  decide the request; a transport asks once and takes its slot with `EmbedGate::admit` (an
  oversized draft is a 400 before the slot, a full gate a 429, `busy: 2 embedding requests are already
  running; retry in a moment`). There is one gate per `Uteke` (`Uteke::embed_gate`): `uteke-serve`
  hands a clone to its router (slot taken before the store lock, as before) and MCP takes its slots
  from the same type; `skill_remote` and `doc_similarity_query` take none. `POST /doc/search` (LAB)
  now takes a slot in `hybrid` and `semantic` mode and answers 429 when two embedding requests run
  (`fts` never does). The CORE recall routes get no new 429.

- **One error-class-to-wire mapping per transport (#1752)** - `Error::class()` is now the only place
  that classifies a core error (a new `ErrorClass::Embedding` joins the others), and each transport
  has one function from class to wire shape: `http_wire` (HTTP status and body, with the existing
  `secret_detected`, `rejected_value` and `invalid_room_id` bodies), `core_failure` (MCP) and
  `cli_failure` (CLI, exit status 1 for every class as before). Every handler and tool uses it. The
  mapping table is in `docs/architecture.md`. Observable changes: a failed MCP tool call is now a tool
  result with `isError: true` instead of a JSON-RPC `-32603` error (bad arguments, a missing target,
  an internal failure), its text for a client error no longer starts with `Failed: `; `POST /recall`
  and the other routes that mapped every non-validation failure to 500 now answer by class (404, 429,
  409, 400 for the rich classes); `POST /room/create` no longer answers a 400 `Failed to create
  room: ...` for an internal failure (500). No CORE contract change.
- **One open-and-configure sequence for the CLI, `uteke-serve` and `uteke-mcp` (#1754)** - the
  three binaries each wrote "resolve the config, open the store, apply the settings" by hand and had
  drifted. `uteke_core::OpenConfig` is now that sequence once (`load()` / `from_layers()`, then
  `open()`): it reads the engine sections, `[embedding]`, `[vector]` and `[privacy]` from the layered
  files, applies `UTEKE_RECALL_*`, `UTEKE_GRAPH_*`, `UTEKE_EMBED_FALLBACK_*`,
  `UTEKE_EMBEDDING_*` and `UTEKE_PRIVACY_MODE`, opens the store and applies the settings, then the
  privacy filter. No config key, precedence or trust rule changes. `uteke-serve` now hands the
  engine-level similarity floor to the store like the CLI and MCP do (it was the built-in default; the
  value was not used yet) and takes the recall defaults of `POST /recall` from the opened store, the
  source MCP reads.

- **`uteke recall` runs through the shared recall entry point (#1750)** - the CLI no longer has
  its own copy of the recall decision tree: it builds a `RecallRequest` and calls
  `Uteke::run_recall`, as `POST /recall` and the MCP tool do, so a fix to the explain guards, the
  score floor, `strict`, `min_trust` or the path choice lands once. The per-request
  `--salience` / `--recency` weights are part of the request and scoped to that recall (no more
  `set_salience_recency_config` / `reset_salience_recency_config` on five exits); `--related`,
  `--depth` and `--where` are request fields too (not on the HTTP wire, no CORE change). Through a
  server, `--strategy`, `--explain`, `--context`, `--content-format`, `--pack` and `--type` are now
  honoured (before, `--strategy`/`--explain`/`--context`/`--content-format` silently used the local
  store, and `--pack` and `--type` failed to parse the answer); only `--salience`, `--recency`,
  `--related`, `--depth` and `--where`, which have no field in `POST /recall`, still use the local
  store. `--type memory|doc` now applies `--entity`/`--category` and `--at` instead of ignoring
  them; the explain refusals use core's wording ("explain cannot be combined with at/before/after");
  `--explain --type memory` is refused (memory recall is the explain default). `to_http_body` now
  sends `strategy`, `explain`, `after` and `before`. See the pull request for every difference.

- **One core execution for memory updates (#1751)** - `uteke update`, `PUT /memory` and
  `uteke_update` now call `Uteke::run_update(&UpdateRequest)`, which checks the caller's validity,
  runs the field update, and only then writes the validity and moves the namespace (#1686, #1598),
  instead of three hand-written copies. Visible effects: a missing memory reads
  `Memory not found: <id>` at every step in the CLI and MCP (the CLI no longer prefixes it with
  `Failed to update memory:`, MCP returns it as a tool error instead of `Failed: ...`); an update
  that sets nothing is refused with `No fields to update` in the CLI and MCP too (it already was
  over HTTP, which now answers it as `Validation error: No fields to update...`); `uteke update`
  prints the secrets-masked line that MCP and HTTP already reported; a namespace move of a
  memory that vanished is a 404 over HTTP instead of a silent success.

- **Skill library remote surfaces: no server path, bounded embedding cost (#1731)** - `POST
  /skill/list`, `/skill/show` and the MCP tools `uteke_skill_list` and `uteke_skill_show` no longer
  return `source_path`, the server directory a skill was indexed from (the CLI still shows it).
  A draft `text` sent to `POST /skill/similar`, `POST /doc/similar`, `uteke_skill_similar` or
  `uteke_doc_similar` is now at most 32768 characters (was 131072 for skills, 200000 for documents;
  the CLI limits are unchanged), and at most 2 remote requests that embed a string (those four with
  `text`, and `POST /skill/search` / `uteke_skill_search` in `hybrid` or `semantic` mode) run at
  once per server: another is refused at once with HTTP 429 (an MCP tool error `busy: ...`) instead
  of queueing; `fts` search, a stored slug and `list`/`show` are never refused. Core: new
  `Error::Busy` (`ErrorClass::Busy`) and `uteke_core::remote_guard`.

- **The secret detector is its own crate, `uteke-privacy` (#1732)** - the detector of
  the write path (AWS, GitHub, npm, Slack, Google keys, bearer, JWT, URL passwords,
  `NAME=value` with entropy checks, the allowlist) moved from `uteke-core` into
  `crates/uteke-privacy`, so `tole` can share the same ruleset without taking
  `uteke-core` (the crate depends on `regex` only). The API is `redact(&str, &Policy)
  -> Redacted { text, counts }`. `uteke-core` depends on it and re-exports it from
  `uteke_core::privacy`, which keeps its paths and its behaviour (same rules, same
  masked shapes, same tests). The release workflow publishes `uteke-privacy` first.

### Docs

- **Skill: room ids of the form `category:title` (#1715)** - the `uteke-memory` skill (both
  copies) now has a "Room ids" section: the shape, the recommended categories, the warning
  on create, rename and the first write into a new room, the `[rooms] require_category_title`
  setting (off by default) and how to rename an old room (the old id stays an alias). The
  room naming row and the "Read the name" step use `project:`, `research:` and `disc:`.
- **Skill: a "Finding the right room" procedure (#1702)** - the `uteke-memory` skill (both
  copies) now says how to locate a room on a large store without `room list`: recall by
  2-3 keywords first, then `room recall` and `room summary` once the room is known, a room
  index document through `doc search`, the room naming prefixes, and the matching MCP tool
  names. Once rooms in recall results (#1703) and room search (#1704) landed it was
  updated to start from `room search` and the `rooms` of a recall hit.

### Fixed

- **The remote embedding guard works over HTTP (#1730, #1731)** - `uteke serve` runs a request under
  the store lock, one at a time, so the "at most 2 concurrent embedding requests" slot of
  `POST /doc/similar`, `/skill/similar` and `/skill/search` was taken inside the lock and could never
  refuse anything: with the real model a burst of 30000-character drafts all answered 200 and queued
  (20 parallel requests took up to 247 s). The slot is now taken before the lock, so the third
  concurrent request is a 429 at once; an oversized draft is a 400 first. MCP is unchanged.

- **`import` no longer skips content that was only forgotten (#1689)** - since #1633/#1636 a
  row whose content matched a soft-deleted memory was counted as `soft_deleted_skipped`
  and never stored, so re-importing after a plain `forget` (a restored backup, a benchmark
  that forgets after every question) lost the rows. A plain forget is recoverable: an
  anonymous row over a forgotten copy now imports as a new live row (new id) and the old
  row stays deprecated. Still skipped: a row that carries the forgotten memory's own id,
  a row marked `deprecated` in the file, and anything blocked by `forget --reason`
  (`rejected_values`, #1627, unchanged).

### Security

- **Dependencies bumped past three open advisories (#1770)** - `quinn-udp` 0.5.16
  (RUSTSEC-2026-0538, a receive loop could spin after a truncated datagram), `rustix` 1.1.6
  (RUSTSEC-2026-0486) and `tokio` 1.54.1 (RUSTSEC-2026-0386). `Cargo.lock` only; the scheduled
  `cargo audit` on develop failed on the first one. The yanked `chacha20 0.10.1` stays a warning.
- **Secret detector fixes (#1772, #1773, #1774)** - the private-key scan reads a bounded total in
  proportion to the text (a text made of many BEGIN markers no longer takes seconds; past the cap
  the rest is masked), a single-token value assigned to a password name is redacted even when it
  holds a non-ASCII character (non-ASCII prose is still left alone), and `sk-ant-<kind><nn>-` keys
  are detected whatever their `-` and `_` separators. All three predate v0.23.0.

## [0.23.0] - 2026-11-05

Capture, tombstones, honest time travel, a read-only viewer, agent hooks and a Cloud-export import path. Three schema steps (v23 `rejected_values`, v24 `observations`, v25 `idx_memories_source`), all forward-only: an older binary ignores the new tables and the index.

**Upgrade notes**

- `at` on recall and list now also returns memories deprecated after that instant (history is the default; no wire parameter). See "Changed".
- `recall --strict` now compares against the new `similarity` field instead of `score`, so it returns hits again.
- Capture (`[capture] enabled`) is off by default and sends turns to an LLM only with `[extraction] mode = "llm"`.
- MCP read tools wrap their text in `<uteke-stored-data>`; set `UTEKE_MCP_FENCE=0` if a client parses the text.
- `POST /import` keeps row ids and fields, takes `defer_embedding`, and accepts bodies up to 64 MiB.
- Contract notes for uteke-cloud: #437 (tombstone 409), #458 (time travel), #459 (similarity, strict), #460 (min_trust, trust_tier), #489 (`POST /import`), #490 (MCP fence).

### Added

- **`uteke connect <agent> --absolute-path` (#1672)** - writes the path of the running
  `uteke` into the hook commands (quoted for `sh -c` and for the PowerShell
  `commandWindows`) instead of resolving it through `PATH`, for users who do not want an
  earlier `PATH` entry named `uteke` to receive every prompt and reply. The manifest
  records the path; `doctor` reports the install as stale once that file is gone and
  `uteke connect <agent> --absolute-path` refreshes it; `disconnect` removes the entries by
  the manifest as before. Without the flag the entries and manifests are byte-identical to
  before. The integration pages now document the `PATH` trade-off. `connect` is unreleased
  (only on `develop`), so this adds a flag with no compatibility shim.

- **`similarity` on recall results, and `strict` that works (#1650)** - every memory
  result on the CLI (`--json`), `POST /recall` and `uteke_recall` (explain and pack
  JSON, the `sim` field of the text lines) carries `similarity`: the unboosted cosine
  of the vector leg (0 to 1), or `null` when only full-text search found the hit.
  Pack and unified results carry it too (`null` for documents). `strict` and
  `[recall] min_score_strict` now compare against `similarity` and drop hits with
  none; before they compared the 0.5 floor against `score`, which under the default
  fusion strategy is at most about 0.25, so `recall --strict` returned nothing.
  `score`, `--min` and the ranking are unchanged for every strategy. The filter runs
  before the limit, so up to N rows come back when N qualify. MCP `uteke_recall`
  already accepted `strict`. Why 0.5 fits EmbeddingGemma cosine, and what it costs:
  `benchmarks/internal/STRICT_FLOOR.md`. Wire names (`similarity`, `strict`,
  `min_score_strict`) are those agreed with uteke-cloud#459.

- **`recall --min-trust` and `trust_tier` on results (#1651)** - `min_trust`
  (`human`, `agent`, `external` or `untrusted`, lowercase) on the CLI, `POST /recall`
  and `uteke_recall` keeps results whose provenance tier is at least that, before the
  limit, so up to N rows still come back. Each memory result carries `trust_tier`, the
  same lowercase string `uteke provenance` writes in JSON and `min_trust` takes (the
  MCP text lines show `tier <x>`). Omitting `min_trust` changes nothing. It filters the
  provenance tier only, not a trust state, and `author_type` is self-declared, so it is
  a convenience filter, not a security boundary. Documents have no tier and are dropped
  when it is set. Wire names agreed in uteke-cloud#460.

- **Validity in columns on HTTP and MCP (#1598)** - `POST /remember`, `PUT /memory`
  and the MCP tools `uteke_remember` and `uteke_update` accept `valid_from` and
  `valid_until` (RFC 3339) and store them in the columns that `at` reads, as
  agreed in Amendment 3 of the core contract (uteke-cloud#458). A value that is not
  RFC 3339, an interval that does not start before it ends, or (on `/remember`) an
  end at or before the write time without a start is refused with 400 and nothing
  is written. `POST /remember` keeps the metadata copy of both values for one
  release. `uteke remember` with these flags now goes through a running server
  instead of falling back to the local store. `uteke export` writes `valid_from`
  and `valid_until` and `import` reads them (an old file starts at `created_at`; an
  end that does not follow the start is dropped), so a round trip keeps the
  interval. Rows that carry the values only in metadata are not migrated: the
  metadata is free text. Docs: `docs/time-travel.md`.

- **Session timeline in the viewer (#1470 c)** - the `uteke view` page gets a
  Sessions tab: the captured sessions, and for one session its turns in `seq` order
  and the memories whose source is `capture:<session>:<batch>` or
  `observation:<session>`; each memory with such a source links back to it. Core:
  `Uteke::capture_sessions`, `session_timeline`, `session_memories` (read-only).
  Same token, `Host` and `GET`-only rules; the two new paths are viewer-only, not API
  routes. Docs: `docs/viewer.md`.

- **`uteke view`: a read-only browser viewer (#1470 b)** - lists memories (with a
  namespace filter), namespaces, rooms and health on a loopback page. It is a
  separate listener (`uteke-serve --viewer`), not an API route, so CORE and LAB are
  unchanged. Every request needs a random per-launch token (401 without it) and a
  loopback `Host` with the right port (403, the API's host guard); only `GET` is
  served (405 otherwise) and only registry rows with `writes = false`; no CORS
  headers; a non-loopback bind is refused unless the server auth token is set.
  Stored text is rendered with `textContent`, never as markup. Plain HTML plus the
  vendored `@codecora/tokens` CSS, no build step. Docs: `docs/viewer.md`.

- **Caller-supplied validity: `uteke remember/update --valid-from/--valid-until`
  (#1598)** - say when a fact became true and when it stopped, as RFC3339. The
  values go into the `valid_from`/`valid_until` columns that `recall --at` and
  `list --at` read (until now `valid_from` was always the write time). The
  interval is checked before anything is written: it must start before it
  ends, and since a new memory starts at the write time, a past
  `--valid-until` needs `--valid-from` too. A deprecated memory is refused
  (restore it first). Core: `Uteke::set_validity` and
  `RememberRequest::validity`. Deprecation now keeps a caller end that is
  already in the past instead of overwriting it with the deprecation time;
  rows without a caller end deprecate exactly as before. Restore still clears
  `valid_until`. The wire followed in the "Validity in columns on
  HTTP and MCP" entry above. Design: `docs/plans/2026-11-03-time-travel-1598.md`.

- **History mode for time travel: `uteke recall --at T --history`, `uteke list
  --at T --history` (#1598)** - also returns the memories deprecated after `T`
  (forgotten, superseded, replaced by a contradiction), i.e. what was believed
  at `T`, corrections included. This is the meaning #1086 gave `at`, which the
  default never delivered: deprecation removes the memory's vector from the
  index, so the index-based candidates could not contain those rows. History
  recall merges the index results with the memories deprecated after `T`,
  scored by cosine similarity against the embedding kept in the row (one extra
  query and one dot product per such memory, a set `prune` bounds); history
  list relaxes the SQL's `deprecated = 0`. Core:
  `Uteke::recall_at_time_history`, `Uteke::list_at_time_with`. Opt-in when it
  landed; history became the default in the "Changed" entry above. Design:
  `docs/plans/2026-11-03-time-travel-1598.md`.

- **`uteke doc export --front-matter` (#1470)** - prefixes each Markdown
  document with YAML front-matter (`slug`, `title`, `tags`, `parent` as the
  parent slug or `""`), values double-quoted so `:`, `#`, quotes and newlines
  stay valid YAML. Off by default: the plain export is byte-identical, and the
  flag is ignored with `--json`. No `doc import` reads it back; the lossless
  round trip stays `uteke export --full` / `import --full`.

- **`uteke namespace migrate --map <file>` (#1427 phase 3)** - moves whole
  namespaces into `default` from a TOML map (`[map."<ns>"]` with `room`, `tag`,
  `author` and/or `source`, or `drop = true`). Dry run by default with a
  per-namespace report (counts, a room that will be created, kept authors or
  sources, soft-deleted rows left in place, unmapped namespaces); `--apply`
  writes a full export next to the database first, then migrates one
  transaction per namespace. `drop` soft-deletes and needs `--allow-drop`;
  `default` cannot be mapped; a re-run is a no-op. Logic in
  `uteke_core::namespace_migrate`.

- **`uteke connect codex|cursor|pi|hermes` (#1465)** - Codex: hooks in
  `~/.codex/hooks.json` (`$CODEX_HOME`), the Claude Code shape plus a PowerShell
  `commandWindows`; `connect` prints the one-time `/hooks` trust step. Cursor:
  `~/.cursor/hooks.json` (`version: 1`); `sessionStart` returns the recalled pack
  as `additional_context`, and capture uses `beforeSubmitPrompt` and
  `afterAgentResponse` (Cursor's `stop`/`sessionEnd` carry no text), grouped by
  `conversation_id`; the prompt hook always answers `{"continue": true}`, also
  without `uteke` on `PATH`. `connect pi|hermes` installs the memory-provider
  plugin (`init <agent> --memory-provider`; a plugin file you changed is kept as
  `<file>.uteke-bak` first), and `disconnect` removes its files while unchanged. Docs: `docs/integrations/codex.md`, `docs/integrations/cursor.md`
  (with the Cursor 3.2.7 `additional_context` bug).

- **`uteke connect` / `disconnect`: agent lifecycle hooks, Claude Code first
  (#1465)** - `uteke connect claude` adds `SessionStart`, `UserPromptSubmit` and
  `Stop` hooks to `~/.claude/settings.json`: the session starts with the project's
  memories as context (a budgeted recall pack), and each prompt and reply is queued
  with `uteke capture` (needs `[capture] enabled = true`). Each hook runs the hidden
  `uteke hook-run <event>` through a guard that does nothing when `uteke` is not
  on `PATH`; `hook-run` always exits 0 and logs errors to
  `~/.codecora/uteke/hook.log`. What was added is recorded in
  `~/.codecora/uteke/connect/<agent>.json`, so a re-run changes nothing and
  `uteke disconnect claude` removes exactly those entries (an entry you edited is
  left alone and reported). The user's keys keep their order, the original is
  backed up once to `settings.json.uteke-bak`, and `--dry-run` writes nothing.
  `uteke doctor` reports hooks that are stale or were removed; `uteke init
  claude` now ends with a hint to run `connect`. `uteke capture` goes through a
  running `uteke-serve` (`POST /capture`) instead of opening its store. Docs:
  `docs/integrations/claude-code.md`.

- **A Uteke Cloud export imports with its documents and rooms (#1632)** - `uteke import`
  and `POST /import` store `type: "document"` rows as documents (slug, title, content, tags,
  parent by slug or id in any row order; a changed document is updated in place, an
  unchanged one left alone, an unknown parent counted in `parent_unresolved` and stored at
  the root) and `type: "room"` rows as rooms (created when missing, an existing room left
  unchanged, `doc_slugs` linked), both before the memories' `rooms` links, and skip the
  manifest line without a warning. The result adds `documents_imported`,
  `documents_updated`, `documents_unchanged`, `parent_unresolved`, `rooms_imported`,
  `rooms_existing`, `room_documents_linked` and `room_documents_missing`, each only when
  non-zero. With deferred embedding the document chunks are stored without vectors too.
  `import --full` reads the Cloud room-object shape (with `doc_slugs`) and a slug `parent`,
  and derives depth and `has_children`. `POST /import` takes bodies up to 64 MiB (the Cloud
  `/import` limit; `UTEKE_MAX_IMPORT_SIZE` sets another, other routes keep 10 MB), refuses a
  larger declared body before reading it, and its 413 names the limit and the ways around
  it. Additive on a CORE endpoint.

- **`POST /import` takes `defer_embedding` (#1634)** - `"defer_embedding": true` (default
  false) stores the rows without a vector, like `uteke import --defer-embed` (#1608), so a
  bulk import returns in seconds instead of embedding every row inside the request; the
  response adds `deferred_embedding`. Run `uteke repair --reembed` afterwards so `/recall`
  finds the rows (`/search` finds them at once). Additive on a CORE endpoint: a request
  without the field behaves and answers as before. The API reference documents the runbook,
  and `docgen` now keeps a multi-line field description on one table row.

- **Raw capture with deferred extraction (#1466, schema v24)** - `uteke capture
  --session <id> --role user|assistant|tool [TEXT]` queues one conversation turn
  (no LLM call, no network: one SQLite insert after the privacy filter; the same
  turn twice is one row; a tool result is kept as a 2000-character summary).
  `uteke extract-queue run [--budget N]` turns pending sessions into memories, one
  extractor call per session (LLM when `[extraction]` names one, otherwise the
  offline rules), through `remember`, so duplicates and rejected values are
  refused; `extract-queue status` shows the counts. An extractor error stops the
  run and the session is retried (failed after `max_attempts`); a session left
  by a crash is requeued after a lease, and a re-run never stores its facts
  twice. Done turns are deleted after 30 days. Off by default: `[capture]
  enabled = true` in the global `uteke.toml` (a project file cannot set it).
  `uteke-serve` extracts on its own every `interval_minutes`, taking the store
  lock per session, and doubles the wait after a run the extractor stopped (up
  to 16 intervals). LAB surfaces: `POST /capture`, `GET /capture/status` and the
  MCP tool `uteke_capture`; `POST /capture` (HTTP 409) and `uteke_capture` are
  refused while capture is off, `GET /capture/status` always answers. `uteke-serve`
  now applies the `UTEKE_EXTRACTION_*` variables over `[extraction]` like the CLI
  (for the schedule and `POST /extract`).

- **Rejected-value tombstones (#1597, schema v23)** - forgetting a memory with
  `--reason wrong` (or `wrong: <note>`; also `supersede --reason wrong`,
  `DELETE /forget?id=..&reason=..` and the MCP `uteke_forget` `reason`) records a
  hash of its normalised text (NFKC, letter case, whitespace, invisible
  characters). Every write refuses that text from then on: `remember`, room
  remember, `update`, consolidation and `import` (the row is skipped and counted
  as `rejected_tombstone`). The HTTP API answers `409 rejected_value` with the
  recorded reason, never the value; MCP a `rejected_value:` tool error. Tombstones
  survive `prune`, travel with `export --full` / `import --full`, and are managed
  with `uteke tombstone list|remove`; `uteke promote` removes the tombstone of the
  memory it restores. An ordinary forget records nothing. CORE contract issue:
  uteke-cloud#437 (`POST /remember`, `/room/remember`, `/import` and
  `/consolidate/pair` gain the 409; `/import` gains `rejected_tombstone` when
  non-zero). Design: `docs/plans/2026-11-01-rejected-value-tombstone-1597.md`.

- **`uteke import --defer-embed`: store first, embed later (#1608)** - a JSON/JSONL
  import can store its rows without a vector, so it does not wait on the
  embedder (a CPU-heavy local model, a backend that is down or rate-limited).
  The rows are keyword-searchable at once; exact copies of a stored memory or of
  an earlier row are skipped by the hash of the current content (the cosine
  duplicate check needs a vector). `uteke repair --reembed` adds the vectors
  later, now with `--limit N` (stop after N rows were embedded, memories first,
  then document chunks; a failing row does not count; run again to continue,
  the report says how many were not tried) and `--pause-ms MS` (sleep between
  rows).
  Rows it embeds also get the cosine links `remember` makes. The Rust API gains
  `Uteke::import_with` / `ImportOptions` and `Uteke::reembed_missing_with` /
  `ReembedOptions`. `POST /import` and `POST /repair` are unchanged.

### Changed

- **A recall filter no one satisfies costs two passes, not five (#1671)** - with `strict` or
  `min_trust` active, a first pass that keeps no row now widens once, straight to the
  largest window (1000 candidates), instead of re-running the strategy at 4x each time. The
  rows returned and their order are unchanged. The capture worker's housekeeping once per
  cycle and its shutdown check between sessions were already in place (#1663).

- **Behaviour change for callers who pass `at`: history is the default (#1598)** -
  `at` on `POST /recall`, `POST /list`, `POST /room/recall`, MCP `uteke_recall` and
  `uteke_list`, and `uteke recall/list --at` now also returns the memories that were
  deprecated (forgotten, superseded, replaced by a contradiction) **after** `at`:
  `created_at <= at < deprecated_at` and `valid_from <= at < valid_until`. This is
  the meaning #1086 documented but never delivered, since deprecation removes a
  memory's vector from the index. Agreed in Amendment 3 of the core contract
  (uteke-cloud#458); there is no `history` wire parameter. An `at` taken before a
  correction now returns more rows than before. Room recall with `at` follows the
  same rule (it used to look only at live room memories). `uteke recall/list --at T
  --history` (0.22.x) is still accepted as a deprecated no-op alias. Core:
  `Uteke::recall_at_time` and `list_at_time` are history queries; the
  `recall_at_time_history` and `list_at_time_with` methods are gone, new
  `recall_room_at_time` and `recall_room_semantic_at_time`. Docs:
  `docs/time-travel.md`.

- `recall --strict` with `--min` now applies both: `--min` to `score` as before, and
  the strict floor to `similarity`. `--strict` alone no longer sets a floor on
  `score`.

### Security

- **An extraction API key alone no longer sends captured conversations to the LLM (#1665)** -
  the raw capture queue extracts with the offline rules unless `[extraction] mode = "llm"`
  is set; a key with no mode (set for `import --extract`) keeps the turns local. The queue
  is unreleased (develop only, after v0.22.1), so there is no shim for the earlier
  "key means send" rule. `uteke connect` (capture on), `uteke extract-queue run` and the
  `uteke-serve` schedule print one line naming the extractor: offline, or the endpoint
  host (never the key).

- **A tombstone no longer keeps a secret typed in its reason (#1669)** - the reason and
  the 120-character preview of a `forget --reason wrong` tombstone pass the privacy
  filter before they are stored (masked in `redact` and `strict` alike; the forget is not
  refused). New `[privacy] tombstone_preview = false` keeps the hash only: no preview, the
  value is still refused, and `export --full` carries nothing of the text. The docs now
  list what a forget as wrong leaves behind. The tombstones are unreleased (develop only,
  after v0.22.1), so there is no migration; rows stored before this change keep what they
  hold.

- **MCP tools fence stored text as data (#1599)** - every MCP read tool (the set a
  read-only token may call: recall, search, list, get, context, the doc, room, tag
  and graph read tools, provenance, timeline, contradictions, stats) wraps its
  result in a `<uteke-stored-data>` block that says the content is data, not
  instructions, so a memory, title or tag that reads like a command is not taken
  as one. The tag name inside stored text is escaped in any form, so it cannot end
  or nest the block. The tool descriptions, the
  `initialize` instructions and `uteke guide` say the same. Write tools, errors and
  the HTTP JSON API are unchanged. A client that parses the MCP text can turn it
  off with `UTEKE_MCP_FENCE=0`.

### Removed

- The `uteke hook <shell>` script. It exported `UTEKE_PROJECT_STORE` on `cd`, but
  no uteke binary ever read that variable, so it never switched stores. For a
  per-project store, put `[store] path = "./.uteke"` in the project's
  `.uteke/uteke.toml` (read from the current directory), or use `--store` /
  `UTEKE_HOME`. The command stays as a hidden no-op so an existing
  `eval "$(uteke hook zsh)"` line does not fail; it prints a note to remove it.

### Fixed

- **An update that a field refuses no longer leaves a new validity behind** - `PUT /memory`,
  MCP `uteke_update` and `uteke update` wrote `valid_from` / `valid_until` before the other
  fields were validated, so a request refused for another field (for example
  `importance: 5.0`, an unknown `memory_type`, or content forgotten as wrong) still moved
  the validity. The interval is now checked first (new `Uteke::check_validity`, the checks
  of `set_validity` without the write) and written only after the other fields went
  through. Found by the Cora review of the v0.23.0 release PR.

- **The session view matches a session exactly and uses an index (#1670)** -
  `session_memories` matched `source` with a `substr` prefix, so the view of session `a`
  also listed the memories of session `a:b` (source `capture:a:b:<batch>`), and the
  condition scanned every memory. After the `capture:<session>:` prefix only the batch id
  (no `:`) may follow; the lookup is an equality plus a range on `source`, so a session id
  with `%`, `_` or a quote is taken literally. Schema v25 adds `idx_memories_source`
  (forward-only; an older binary ignores the index; a fresh store gets it at open). The
  session view (#1470 c) is unreleased (only on `develop`), so this changes its behaviour
  with no compatibility shim.

- **The viewer never writes the store, and its non-loopback bind authenticates (#1667)** -
  `uteke view` opens the database `SQLITE_OPEN_READ_ONLY` (new `Uteke::open_read_only`):
  no WAL pragma, no schema migration, no vector-index or cache file. A store whose
  schema is older than the binary expects is refused with a message to run any normal
  `uteke` command once, instead of being migrated from the viewer. A non-loopback
  `--host` still needs the server auth token, and now every request must also carry it
  as `Authorization: Bearer` on top of the launch token (the bearer slot is no longer a
  launch-token source on such a bind); a one-line warning says the viewer speaks plain
  HTTP and TLS must be terminated in front; the printed launch URL uses `127.0.0.1` /
  `[::1]` for a wildcard bind instead of `0.0.0.0`. The viewer is unreleased (only on
  `develop`), so this changes its behaviour with no compatibility shim. Docs:
  `docs/viewer.md`.

- **Exports are owner-only and `connect` no longer exposes or clobbers a config (#1668)** -
  the pre-migration export of `uteke namespace migrate` and the files written by
  `uteke export` (plain and `--full`) are created with mode 0600 on Unix (new
  `uteke_core::private_file::create_private`; an existing export file is tightened
  before it is truncated). `connect`/`disconnect` create the temp config with the
  original file's mode (0600 when there is none) from the start, instead of copying the
  mode afterwards, and compare the file with what was read before the rename: if another
  program changed it in between, nothing is written and the error says so. `namespace
  migrate` and `connect` are unreleased (only on `develop`), so this changes their
  behaviour with no compatibility shim; the `uteke export` mode change applies to a
  released command and only tightens permissions.

- **Capture extraction no longer holds the store lock across the LLM call (#1663)** -
  `uteke-serve` claims a batch under the lock, releases it for the extractor request
  (up to two minutes per chunk), and takes it again to store the facts and mark the
  batch done, so recall and writes are not stalled by a slow or hung provider. The
  lease and the `capture:<session>:<batch>` source work as before, so a crash between
  the steps hands the batch back whole. Housekeeping (retention, lease reclaim) now
  runs once per scheduled cycle, each session is tried once per cycle, and a shutdown
  is seen between sessions. `uteke extract-queue run` goes through the same steps.

- **Capture turns and the capture queue are bounded (#1666)** - `Uteke::capture` refuses a
  turn over `[capture] max_turn_bytes` (1 MiB, the limit `POST /capture` already had) on
  every surface, and `uteke capture` reads stdin only up to that size. It also refuses new
  turns while the waiting queue holds `max_queue_turns` (100000) or `max_queue_bytes`
  (512 MiB), and `extract-queue status` and `GET /capture/status` show `pending_bytes` and
  a `warning` from 80% of a limit, so a stuck extraction cannot fill the disk. The run
  report counters are exact: `reclaimed` counts the batches an expired lease handed back,
  those it failed at `max_attempts` are added to `sessions_failed`, and `facts_refused` is
  not counted again when an attempt is retried. The raw capture queue (#1466) is not
  released yet, so these limits and counters change without a compatibility shim.

- **A long capture session no longer starves the extraction queue (#1664)** - a
  session is extracted in chunks of at most `[capture] chunk_chars` (24000)
  characters instead of one request, and its facts are stored as one batch. A
  provider refusal of the input size (HTTP 413, or a 4xx such as a 400 that names the context length)
  fails that session alone, counting an attempt, instead of stopping the run for
  the sessions behind it; a 429 or 5xx still stops the run.

- **`uteke upgrade` says when connected agent hooks are out of date (#1641)** -
  After installing, `upgrade` runs the new binary's check (the one `uteke doctor`
  reports as `agent_hooks`, through the hidden `uteke hook-status`) and prints
  one line per agent that is `stale` or `missing`, with the `uteke connect
  <agent>` command that refreshes it. Nothing is printed when every agent is up
  to date or none is connected.

- **`uteke recall --context` works without a memory-only flag (#1642)** - The
  default (unified) path printed the normal listing and ignored `--context`. It
  now prints the `[Relevant Memories (...)]` layout (a document hit adds
  `(doc: <title>)`) and `[No relevant memories found for: <query>]` when nothing
  matches. Through the server, `--context` still runs on the local store, so both
  give the same output.

- **Timeline gaps and the stale provenance hash (#1595)** - a content update
  through the API (`update`, `PUT /memory`, MCP `uteke_update`) now refreshes
  `source_hash` and records an `updated` event `{"fields":["content"],
  "previous_hash":…,"source_hash":…}` with the memory as `subject` evidence, in
  the same transaction as the write (as uteke-cloud does since #354). `uteke
  provenance` no longer reports every edited memory as `✗ MISMATCH`; a mismatch now
  means the content changed outside the API. Bulk deprecations (aging, lifecycle
  cycle, bulk forget) record a `deprecated` event per memory with the reason, in
  the same transaction, and a contradiction on write deprecates the old memory
  with the reason `contradiction: replaced by <id>`, which records the event too.
  A prune keeps the history of the memories it deletes (schema v20, #1280); a test
  now covers it. `/provenance` fields are unchanged.

- **A JSONL import keeps each row's identity and does not bring deleted memories back
  (#1633)** - `uteke import` and `POST /import` store a row under its `id` and keep its
  `memory_type`, `importance`, `pinned`, `content_type` and `slug` (a missing or invalid
  value falls back to the old default, so older files import as before); `uteke export`
  now writes these fields. A stored id is never overwritten: the same content is a
  duplicate, other content an id conflict; a copy into another namespace (`--namespace`)
  gets new ids. A row whose content (or id) is deleted in the
  target is skipped instead of coming back live, and a row marked `deprecated` (a Uteke
  Cloud export) is stored deleted without a vector. Rows without an id keep the cosine
  duplicate check (#1005). The result and the `POST /import` response add
  `duplicates_skipped`, `id_conflicts_skipped` and `soft_deleted_skipped` (additive; the
  names follow the Cloud importer). `import --full` restores a bundle row marked
  `deprecated` deleted instead of always live.

- `export --full` / `import --full` dropped the columns added since the format was
  introduced: a memory's `author`, `author_type`, `source_hash` and `recall_count`,
  the room member `role`, the timeline `actor` and `evidence_json`, and the
  document `path` (an empty path made a later `doc move` skip the subtree). They
  now round-trip; older bundles import with the schema defaults and rebuilt paths.

## [0.22.1] - 2026-10-30

Patch release. Theme: **`uteke upgrade` verifies the cosign signature itself**, so
a release no longer needs a manual signing step, plus three fixes from the Agent
Memory Atlas review. **Builds before 0.22.1 cannot verify a release signed this
way: reinstall once** (`brew upgrade codecoradev/tap/uteke`, `cargo install
uteke-cli`, or a manual download); from 0.22.1 on `uteke upgrade` works as
before. 0.22.0 was never signed with minisign, so it cannot be installed with
`uteke upgrade`.

### Security

- **`uteke upgrade` verifies the cosign signature of the release itself (#1610)** - it checks the `checksums-sha256.txt.bundle` the Release workflow already publishes, offline and fail closed: the signature over the file, the Fulcio certificate chain to a root compiled into the binary, the workflow identity (this repository's `release.yml` at exactly the tag being installed, issued to GitHub Actions), and the Rekor entry (signed timestamp inside the certificate's validity, same file, signature and certificate). A release no longer needs a manual signing step, so a lost signing password can no longer leave a release unverifiable, and there is no key to rotate. `v*` tags are now protected by a repository ruleset, which is what the scheme rests on (see SECURITY.md).

### Removed

- **The minisign signature of `checksums-sha256.txt`** - `scripts/sign-release.sh`, its test, the release-signature reminder workflow and script, `scripts/uteke-release.pub` and the `minisign-verify` dependency are gone. `uteke upgrade` refuses any release older than v0.22.1, the first it can verify. Builds before v0.22.1 cannot verify a keyless-signed release and must be reinstalled once (`brew upgrade`, `cargo install uteke-cli`, or a manual download); v0.22.0 was never signed with minisign and cannot be installed with `uteke upgrade`.

### Added

- **`uteke-serve` and `uteke-mcp` can opt out of the update check (#1596)** - the daily check against GitHub could be turned off only in the CLI. `UTEKE_NO_UPDATE_CHECK` (any value) and `update_check = false` in the global `uteke.toml` are now honoured by every binary: the opt-out sits in the shared `uteke_core::update_check` module, in the two functions all callers go through, so a new binary cannot forget it. With it set, no binary calls GitHub for the check and `GET /health` reports no update; `uteke upgrade` is explicit and still does. The existing `update_check` key is reused instead of adding a second spelling.

### Fixed

- **The pi and Hermes auto-recall hooks work with default settings (#1593)** - the pi extension called `uteke recall --min-score`, which the CLI rejects (the flag is `--min`), so its hook returned nothing; and both adapters dropped every hit below a default threshold (0.45 and 0.40) that the default fusion strategy never reaches (its scores are rank-based and top out near 0.04). The Hermes parser also expected a nested `memory` object, while `uteke recall --json` and `POST /recall` return flat items. Both adapters now keep every hit by default (`UTEKE_RECALL_MIN_SCORE` stays an opt-in), pi passes `--min` only when a threshold is set, Hermes reads the flat shape (the nested one still works), and `uteke recall --min-score` is accepted as an alias of `--min` (also on `uteke room recall`). Both adapters have tests that parse real `recall --json` output (`python3 -m unittest discover -s extensions/hermes-uteke-memory`, `bun test extensions/pi-memory-provider`), run by a new CI job. To keep a threshold, set `UTEKE_RECALL_MIN_SCORE` for the strategy you use.

- **A consolidated record is linked to its room (#1594)** - room consolidation wrote the room under the metadata key `room` while the code that links the record read `room_id`, so a consolidated record was stored but never linked to the room it came from. The executor now writes `room_id`, and the reader still accepts the old `room` key. Records already written with `room` and no room link stay as they are; link them with `uteke room link <id> <room>`.

## [0.22.0] - 2026-10-30

### Security

- **Room consolidation applies the privacy filter before the embedder (#1464)** - the text written by the consolidation LLM was embedded first and filtered when it was stored, so with an `openai` or `ollama` backend an unmasked secret in that text reached the remote embedding provider, and the stored vector came from the unmasked text. The text is now validated and masked first (strict mode refuses it, and a refused record is never embedded), like every other write path.
- **A project-local `uteke.toml` can no longer set the cycles that delete memories (#1534)** - `.uteke/uteke.toml` in a cloned repository could set `[lifecycle]` (`deprecated_ttl_days = 0`, `max_deprecate_percent = 100`, `auto_prune_enabled = true`, `soft_delete_only = false`), `[dream]` thresholds, an `[aging]` age or the `[maintenance]` auto-dream switch, and the next lifecycle cycle or `uteke aging` run applied them to the user's store. These four sections are now read from the global `uteke.toml` only, like `[privacy]` and `[server]`; the project file's copy is ignored with a warning. `[recall]` and `[tier]` stay settable per project. Anyone who set lifecycle per project moves those keys to the global file, or sets `UTEKE_TRUST_PROJECT_CONFIG=1` to keep the old behaviour.
- **rustls-webpki 0.103.16 and webpki-roots 1.0.10 (RUSTSEC-2026-0382, RUSTSEC-2026-0381)** - certificate verification could accept intermediates that were distrusted (emSign). Both sit in the TLS stack of the HTTP client (`uteke upgrade`, the OpenAI and Ollama embedding backends, the extraction client, the CLI-to-server client over HTTPS). Lockfile only; no code change.

### Added

- **`uteke import` restores the vectors of imported documents, and `uteke import --full` (#1587)** - a bundle from `uteke export --full` already restored documents (slug, title, parent, content, chunk text) but no chunk vectors, so the documents were invisible to semantic search until a manual re-save. `import` now regenerates the chunk vectors after the restore and reports `chunks_reembedded`; `uteke repair --reembed` also re-embeds chunks without a vector (`chunks_missing`, `chunks_reembedded`, `chunks_failed`) when the backend was down during the import. `--full` states that the input must be such a bundle; any other file is an error before anything is stored. A structural bundle is still detected without the flag.
- **Room links travel with `uteke export` and `uteke import` (#1588)** - each exported memory carries the ids of its rooms (`rooms`, absent when it is in none, so a store without rooms exports exactly as before). `import` links every memory to the rooms that exist in the target store, also for a duplicate of a memory that is already stored, and reports `room_links` (new links) and `rooms_missing` (rooms named by the file that the target lacks) in the CLI, in `POST /import` and in the JSON result. To fill a target whose rooms do not exist yet: create them, then import the same file again; nothing is copied. The link author is the memory's author, or `import`.
- **Add an existing memory to a room without copying it (#1589)** - `uteke room link <memory_id> <room> [--author]`, `POST /room/memory` (`{ memory_id, room, author? }`, LAB tier) and the MCP tool `uteke_room_link_memory`. The id is a full UUID or an unambiguous prefix, the room must exist (404 otherwise), and linking twice is not an error (`already_linked: true`, the first link and its author are kept). Before, the only ways were `remember` with a room (a duplicate memory) or `room move`, which fails for a memory with no link in the source room.
- **Benchmark receipts standard (#1468)** - `benchmarks/RECEIPTS.md`, a receipts template, a backfilled receipt for the v0.19.0 LongMemEval-S headline (manifest with commit, dataset sha256 and raw-scores sha256; summary recomputed by `benchmarks/scripts/score_longmemeval.py`; scope of the metric), a README link, and `benchmarks/scripts/check_receipts.py`, run by the docs CI job, which fails when the README headline has no receipt.
- **The privacy filter now covers tags, metadata strings and `source` (#1464, part 2c)** - a secret in a tag, in any string inside the metadata or in the `source` is masked (or refused in strict mode) on `remember`, room remember, `update`, `import`, `set_source` and room consolidation, and counted in `redactions`. `update_memory_detailed` returns what an update masked; `PUT /memory` returns `redacted` and `uteke_update` reports it. Importing a structural export (`uteke export --full`) restores a backup as it was and is not filtered.
- **Privacy filter reporting in the CLI and MCP (#1464, part 2b-2c)** - `uteke remember` prints which kinds of secret were masked and its `--json` output gains `redacted`; `uteke import` reports masked and rejected rows; `uteke_remember` over MCP says so in its result, and in strict mode `uteke_remember` and `uteke_update` fail with a tool error that starts with `secret_detected:` and names the kinds, never the value.
- **`[privacy]` in `uteke.toml` (#1464, part 2b-2a)** - `mode` (`redact`, the default, `strict` or `off`) and `allowlist` (regexes) now configure the secret filter in the CLI, `uteke-serve` and `uteke-mcp`; `UTEKE_PRIVACY_MODE` overrides the mode. The section is read from the global file only (a project file could otherwise switch the filter off), and a bad value falls back to the default instead of disabling it.
- **`redacted` on the HTTP write responses and `secret_detected` in strict mode (#1464, part 2b-2b)** - `POST /remember` and `POST /room/remember` return `redacted: true` when the privacy filter masked a secret; a strict-mode write is refused with `400 {"error": "secret_detected", "message", "kinds"}` (also on `PUT /memory`); `POST /import` reports `redacted` and `rejected_secret`. Additive; agreed with cloud in uteke-cloud#218.
- **`author` on every write path (#1427, phase 2)** - a memory records who wrote it (the agent, user or tool name), with or without a room. `POST /remember`, MCP `uteke_remember` and `uteke remember --author` accept it (free text, trimmed, 1 to 128 characters; an invalid value is a 400, a tool error or a CLI error before anything is stored). A room write stamps the named writer on the memory as well as on the room link; the `anonymous` / `user` fallback of the room link is not an author. `author` is returned on the memory object by recall, search, list and get (omitted when unset), echoed by `POST /remember`, and kept by export and import. Stores migrate to schema v22 on first open (see Internal below): back up a production store first. Filtering by author is not part of this phase. Contract: uteke-cloud#219 (cloud already has the field).

### Fixed

- **`uteke import` works on a store with no embedding backend (#1166)** - the import asked the embedder for every row and failed on the first one when no backend was configured (`open_with_backend(.., None)`), unlike `remember`, which stores such a row keyword-only. The import now does the same: no vector and no duplicate check, the rows are found by keyword search, and `uteke repair --reembed` adds the vectors once a backend exists.
- **A namespace called `all` no longer shares recall-cache entries with queries across all namespaces** - the recall cache keyed an all-namespaces query as the namespace `"all"`, so a cached cross-namespace result could be returned to a caller scoped to a namespace named `all` (and the reverse). The key is now the namespace itself, absent for an all-namespaces query. Found by the CI review of the #1519 move.
- **`uteke-mcp` honours `[embedding]` and `[vector]` and the `UTEKE_EMBEDDING_*` variables (#1535, #1537 step 2)** - the MCP binary opened the store with the built-in ONNX backend and default settings, so with `backend = "openai"` or `"ollama"` (or a custom `dims`) configured it silently embedded with ONNX while the CLI and the server used the configured backend, writing vectors of another model into the same index. It now resolves the embedder with the same single resolution as the CLI and the server (`uteke_core::embedding_config`): `[embedding]` and `[vector]` from the global file, the project file with its untrusted keys stripped, `UTEKE_EMBEDDING_BACKEND` (trimmed, blank = unset) and the other `UTEKE_EMBEDDING_*` variables over the file. An unreachable backend is reported in the tool result (`Embedding NOT written: ...`) instead of silently using ONNX, and an unsupported backend is a config error at start. With nothing configured nothing changes. Agreed with cloud in uteke-cloud#254 (cloud has a fixed server-side embedder; no objection). Checked with binaries from `develop` and from the branch on the same configs.
- **The CLI no longer sends the ONNX model name to an `openai` or `ollama` endpoint (#1537, step 1)** - with `[embedding] backend = "openai"` and no `model`, `uteke` sent `model: "embeddinggemma-q4"` to the endpoint (a real OpenAI rejects it) while `uteke-serve` on the same file sent the backend's default, `text-embedding-3-small`. The CLI's `model` now defaults to empty, like the server's, so an unset model is the backend's default everywhere (same with `UTEKE_EMBEDDING_BACKEND` set in the environment). Checked with binaries from `develop` and from the branch against a mock embeddings endpoint.
- **The embedding cache no longer serves the vector of another model (#1536)** - the persistent cache (`embed_cache.db`) was keyed by the embedder's constant name (`openai`, `ollama`, `embeddinggemma-q4`), so after changing `[embedding] model`, `dims` or the endpoint, an already cached text came back with the old model's vector, and a vector produced by the cloud fallback was cached under the primary's name. The key is now an identity the embedder owns (backend, model, dimensions, and for `openai` and `ollama` a hash of the endpoint; the API key is not part of it), a cached vector whose length is not the embedder's dimensions is ignored, an empty vector is not cached, and the fallback wraps the cached primary so cloud vectors never enter the cache (with a fallback configured, a repeated text whose primary embedding fails now calls the cloud each time instead of being served from the cache). Rows written under the old key are deleted once when the cache is first opened (`PRAGMA user_version` 1); the first embeddings after the upgrade are recomputed. `Embedder` gains a provided method `identity()` (default `name:dims`), so existing implementations keep compiling.

- **`UTEKE_HOME` pointing at another store no longer routes to a running server (#1445)** - with `[server] enabled = true` and `uteke-serve` running, `UTEKE_HOME=/tmp/iso uteke remember ...` was sent to the server and landed in the server's store instead of `/tmp/iso`. The server now reports which store it serves on the new `GET /store` (LAB route, token required when auth is on): `{"id": "<16 hex digits>"}`, a SHA-256 prefix of the store's canonical path, never the path itself. Before routing to a loopback server the CLI compares that id with the store it resolved and runs locally on a mismatch (with a warning on stderr). The probe sends `UTEKE_AUTH_TOKEN` like any routed command; without it an auth-enabled server refuses the command with 401, so nothing lands in the wrong store. A server without the route (404), an unreachable one or a non-loopback one keeps the previous routing. `docs/core-contract.json` gains `/store` in the `lab` list only.

### Changed

- **`uteke-serve` embeds a recall or a remember outside the store lock (#1518)** - the whole request ran under one lock, so the embedding (a network round trip for an `openai` or `ollama` backend) queued every request behind it: throughput stayed flat however many clients there were. The router now embeds the `query` of `POST /recall` and the `content` of `POST /remember` first and the call under the lock finds the vector in the embedding cache. The embedder slot lock is also released before an embed call. Measured with `benchmarks/internal/scripts/serve_load.py` against a 50 ms mock embedding endpoint: 8 clients went from 19 to 141 operations per second and the median latency from 420 to 59 ms; a single client is unchanged. No response changes. It applies once the first request has built the embedder, and only when the embedding cache is on (the default). The early embedding sends only what the real call would: a content goes through the same validation and privacy filter as a write (a secret is masked, a strict-mode refusal or invalid content sends nothing), and JSON content is left to the real call.
- **One remember sequence with one failure policy; MCP `uteke_remember` gains `source`, `source_type` and `author_type` (#1516)** - `Uteke::run_remember` runs the whole write: the strict-privacy check of the `source`, the choice between the room, contradiction, typed and plain entry points, and the provenance follow-ups (`source`, `author_type`, `author`). HTTP, MCP and the CLI only decode and render. A provenance value is validated before the write, so a follow-up can only fail on a database error; the memory is then stored, the call succeeds and the failure is a warning (MCP text line, CLI stderr, log) instead of an abort on the CLI and MCP and a 400 on HTTP, which would invite a duplicate retry. A `--detect-contradiction` write without a type now infers it like every other path (it stored `fact`). `POST /room/remember` is a separate operation and keeps its own request.
- **`uteke remember --type` is honoured on a local store and no longer defaults to `fact` (#1439, PR E2)** - on a local store the flag was ignored unless `--room` or `--detect-contradiction` was set (the memory got the inferred type), and via a server the default `fact` was sent explicitly, so inference never ran. Now an explicit `--type` is stored (and copied into the metadata, as on `POST /remember`), and an omitted one is inferred from the content on every path. The local path validates content, tags and type with the same decode as HTTP and MCP.
- **The `RecallPolicy`, `ListPolicy`, `RememberPolicy` and `ForgetPolicy` types are gone (#1439, PR G)** - with every surface following the HTTP rules the policies had one value each. `RecallRequest::decode`, `ListRequest::decode`, `RememberRequest::decode` and `ForgetRequest::decode` take only the input, `ForgetRequest::resolve` and `resolve_memory_id` no longer take a policy, and `IdCharset`, `FullIdForm` and `UnmatchedPrefixText` are removed. No behaviour change; a library user of `uteke-core` drops the policy argument.
- **MCP `uteke_forget` and every MCP id argument follow the HTTP rules; `uteke forget` is the same on a local store and via a server (#1439, PR F)** - an unknown prefix is `Memory not found: {id}` and a full UUID that is not stored is refused too (it was passed to the core, which reported success; this also covers `uteke_get`/`update`/`pin`/`supersede`, which share the resolver). A full UUID is normalised to hyphenated lowercase on every surface, so `POST /forget?id=` now accepts an upper-case or dash-less spelling of a stored id (it was a 404). `uteke_forget` refuses an argument it does not declare (`tag`, `namespace`). `uteke forget <id>` on a local store resolves an id prefix and refuses an id that is not stored (it printed "forgotten" for any string). Via a server, `uteke forget` now asks for the same confirmation as locally (the y/N prompt, or `--confirm`; a tag forget without `--confirm` prints the notice and deletes nothing), and `--cold`/`--all` are an explicit error instead of the misleading "Provide an ID" message.
- **MCP `uteke_remember` follows the HTTP rules, and the CLI builds the same metadata on every path (#1439, PR E)** - content and tags are validated before the write, an omitted `type` is inferred from the content (it used to be stored as `fact` without inference), an unknown `type` is refused and a given `type` is copied into the memory's metadata as on `POST /remember`. A `tags` that is not an array of strings, a `type` that is not a string and any argument the tool does not declare are now errors (they were silently dropped). `room` stays MCP-only. In the CLI, `--meta` is parsed once for both a local store and a server (numbers, booleans, `rel:type:target` and a bare key were only understood locally); `uteke remember --timestamp` now works via a server (the anchor is applied before the request) and `--room` via a server is an explicit error instead of an "unknown field" rejection from the server.
- **MCP `uteke_list` follows the HTTP rules, and `uteke list` no longer drops filters via a server (#1439, PR D part 2)** - the choice between a plain page, a point-in-time page and the pagination envelope moved out of the HTTP handler into `Uteke::run_list` (`uteke_core::list_exec`), used by `POST /list` and the MCP tool (HTTP behaviour unchanged). Over MCP the tool now accepts `at` (RFC3339, lists the memories that existed then) and `include_meta` (appends `-- total N, has_more B, next_offset N` to the page), a field of the wrong type (`limit`, `offset`, `tag`, `namespace`, `at`, `include_meta`) is an error instead of a silent default, and an argument the tool does not declare is an error that lists the supported ones. `uteke list --entity` or `--category` with a running server used to be sent without the filter (the `/list` endpoint has none) and returned unfiltered rows; it now falls back to the local store, which applies them.
- **The default `limit` is 10 for recall, search and list on every surface (#1439, PR D part 1)** - the CORE standard confirmed by the owner on 2026-10-13 (uteke-cloud#173; cloud already implements it). Recall went from 5 to 10 (HTTP, MCP and `uteke recall`), list from 5 over HTTP and from 20 over MCP and the CLI, to 10 everywhere; search was already 10. List now has the same cap of 1000 on every surface (MCP and the CLI had none), and an MCP `limit` above 1000 is capped. Scripts that relied on the old defaults must pass `--limit` or `limit`; the LongMemEval harness passes `--limit 50` and is unaffected. The MCP tool schemas and `docs/cli-reference.md` state the new defaults and caps.
- **`uteke recall` (local store) runs the same checks as HTTP and MCP (#1439, PR C part 3)** - a blank or whitespace-only query is refused (it was accepted and returned whatever the strategy gave), `--limit` above 100 is capped at 100 with a warning on stderr (there was no cap locally; the server and MCP already capped), and `--at` must be RFC3339 with the shared error text. Decoding only validates: which core function runs, the strategies, the fusion weights and every default are untouched, so `--limit 50` as the LongMemEval harness uses it behaves exactly as before.
- **MCP `uteke_recall` honours the same parameters as HTTP and refuses unknown ones (#1439, PR C part 2)** - the decision tree that turns a decoded recall request into core calls (explain, pack, unified recall, time travel, the memory-only path with its entity/category and before/after post-filters) moved out of the HTTP handler into `Uteke::run_recall` (`uteke_core::recall_exec`), and both `POST /recall` and the MCP tool call it. HTTP behaviour is unchanged. Over MCP the tool now accepts `entity`, `category`, `strict`, `enrich`, `at`, `after` and `before` (it ignored them before) with the same guards as HTTP (`pack` and `explain` cannot be combined with the time filters, `explain` not with entity/category/enrich), and an argument the tool does not declare is an error that lists the supported ones (a typo such as `limt` used to be ignored silently); the list is built from the tool's own schema. The MCP default stays memories and documents.
- **MCP `uteke_recall` follows the HTTP rules (#1439, PR C part 1)** - the same arguments now behave the same on `POST /recall` and over MCP: `limit` is capped at 100 (MCP had no cap), a blank or whitespace-only `query` is an error (MCP accepted it), `tags: []` means no filter (MCP filtered on nothing, so it returned no results), an invalid `limit` (a string, a negative or a fractional number) is an error instead of silently becoming 5, and `explain` with any `type` is refused as on HTTP (`explain is memory-only: omit type`; MCP used to allow `type: "memory"`). The tool description says so. Agreed with cloud in uteke-cloud#173; cloud already clamps `limit` to 1..100. The retrieval path, the CLI and the HTTP behaviour are unchanged; the entity/category/enrich/at/after/before parameters and the rejection of unknown arguments are in the next entry.
- Internal: a performance baseline you can run per commit (#1468, groundwork for #1522 and #1518): `benchmarks/internal/scripts/serve_load.py` (concurrent load on `uteke-serve`, p50/p95/p99 per operation) and `modal_perf.py` (builds an exact commit on Modal, runs `uteke bench` and the load at several client counts, and writes a result file with a manifest). `hot_path_bench` (ignored tests in `uteke-core`) times the Rust and SQLite hot paths without the embedder, and its numbers show the micro-optimisations listed in #1522 are below 4% of a request. The first receipt, for `aa75441`, is in `benchmarks/internal/results/`: throughput stays flat from 1 to 16 clients while p50 latency grows from 20 ms to 301 ms, the signature of the server's global request lock.
- Internal: design notes for #1465 (`uteke connect`), #1466 (raw capture), #1469 (sliced maintenance), #1470 (DX bundle) and the next steps of #1427, in `docs/plans/`. Documentation only.
- Internal: `rusqlite` 0.41.0 (with `libsqlite3-sys` 0.39.1, bundled SQLite), replacing the dependabot PR #1551. `Statement::column_names` now returns an iterator, so the two column-existence checks in `memory/schema.rs` no longer call `.iter()`; no behaviour change.
- Internal: `operations.rs` is split by concern, #1519 part 1 (round 2 of the architecture deepening, #1523). It is now the module directory `operations/`; the lookup (`get_by_id`, `get_by_ids`, `resolve_id_prefix`, counts), tags, update and point-in-time methods moved verbatim to their own files, as did `memory_existed_at`. A pure move: no public path, signature or behaviour changed, and the test count is unchanged (more parts follow). Part 2 moves forgetting (`forget`, `soft_forget`, `promote`, the bulk variants and their tests) and listing with namespace management (`list`, `get`, the namespace counts, `move_memory`, `rename_namespace`, `delete_namespace` and their tests). Part 3 moves writing (`remember*`, the embedding step, `commit_memory`, the dedup check) and recall and search (`recall*`, `search`, the fusion and boost helpers) with their tests; `operations/mod.rs` keeps the shared types and the embedding retry. This completes the split.
- **An update with the same content does not re-embed (#1532)** - `uteke update`, `PUT /memory` and `uteke_update` with a `content` equal to the stored text used to compute and write a new vector anyway; the text is now treated as unchanged (after the privacy filter), so only the other fields are updated and the embedder is not called. An update already kept the memory id and `created_at` and never went through the dedup check of `remember`; tests now cover both.
- **`room_delete` says what it did (#1531)** - the result on the MCP tool, the CLI and the HTTP `note` now say the room was unregistered, that its memories are retained (not deleted) and how to delete a memory (`uteke_forget` / `uteke forget <id>` / `POST /forget`), with the number of memory links removed. The MCP tool description says the same. The HTTP response fields (`deleted`, `unlinked_memories`) are unchanged; only the free-text `note` changed.
- **A store opened with a backend of another vector width is refused at open (#1540, part of #1543)** - the dimension is now decided once, when the store is opened: what the backend (or the supplied embedder) produces against the vectors already stored in SQLite and the loaded index file. A mismatch is an error at open that names both widths and says how to continue (go back to the backend or `dims` the store was built with, or rebuild with `UTEKE_ALLOW_DIM_MISMATCH=1 uteke repair`), instead of a late error at the first embedding or, when the index was rebuilt from SQLite, an obscure failure of the open. The check runs before the index is touched, so a refused open changes nothing. `UTEKE_ALLOW_DIM_MISMATCH=1` still skips it, as documented. Because the open is refused, read-only commands (`list`, `stats`) on such a store also need the variable until the store is repaired or the backend is switched back. A cloud fallback that returns vectors of another width than the primary is ignored instead of reaching the index (the primary's error is reported and the problem is logged).
- Internal: constructing an embedder is separate from using it, #1539 (part of #1543). `embed/factory.rs` has one function per backend (`onnx`, `openai`, `ollama`), the dimension check and the two decorators (persistent cache, cloud fallback), applied in one place and in one order by `factory::build`; `Uteke::ensure_embedder` shrank from about 200 lines to the cached-init-error check, a call to the factory and the swap. The embedder lock is held only to look at the slot and to put the embedder in, and a separate build lock keeps two threads from loading the model twice. No behaviour change except one corner: a cloud fallback that cannot be built is now a warning and the primary runs alone from the first call (it used to be an error on the first call only, after which the primary ran alone).
- Internal: one resolution of `[embedding]` for the CLI and the server, #1537 step 1 (part of #1543). `uteke_core::embedding_config::EmbeddingSection` is the section type both read, and `EmbeddingSection::resolve` is the only place that applies `UTEKE_EMBEDDING_BACKEND` (trimmed, blank = unset), validates the backend and applies the other `UTEKE_EMBEDDING_*` variables (`EmbeddingSettings::with_overrides_from`, which the core already used when it builds the embedder). The CLI's copy of the env precedence and of the supported-backend list, and the server's copy of the list and the validation, are gone. Visible differences: an unsupported backend gives the server's message (with the hint to set `UTEKE_EMBEDDING_BACKEND` or `[embedding] backend`) in the CLI too; a blank `backend` in the file is now treated as unset by the CLI as it already was by the server (it used to be a config error); a non-numeric `UTEKE_EMBEDDING_DIMS` warns from the core for every consumer. `[embedding] max_seq_length` and `UTEKE_MAX_SEQ_LENGTH` have never had any effect: the key is still accepted so existing files load, and setting either logs a warning. MCP is not changed (#1537 step 2).
- **Consolidation writes a memory like `remember` does (#1514, part 3)** - a record written by room consolidation now goes through the same tail as `remember`: source hash, a `created` timeline event, edge wiring (document references), recall-cache invalidation, and the cosine links, on top of the vector it already had. A vector that cannot be written leaves the record FTS5-only (as for `remember`) instead of rolling the row back; a failed room link still rolls it back. The `created` event is visible in `GET /timeline` and needs the CORE contract text to say so (uteke-cloud#242, whose answer is that cloud follows). This completes the shared write path: `remember`, the contradiction path, import and consolidation now share one tail.
- **Import writes a memory like `remember` does (#1514, part 2)** - an imported row now goes through the same tail as `remember`: source hash, a `created` timeline event, edge wiring, recall-cache invalidation, and the vector and cosine links. Before, a recall cached before an import could be stale after it, and imported rows had no `created` event (visible in `GET /timeline`), no source hash and no auto-wired edges. A vector that cannot be WRITTEN (the index write) now leaves the row FTS5-only (as for `remember`; `uteke repair` backfills it) instead of failing the whole import. A vector that cannot be GENERATED is different: a backend that is down or rate-limited still stops the import at that row, as before (the rows already imported stay, and importing the file again skips them through the duplicate check); a store with no backend at all imports keyword-only. The index is still saved once at the end. Consolidation insert follows in the next part; the `created` event on import needs the CORE contract text to say so (uteke-cloud#242).
- Internal: the Cora Review job can use Anthropic workload identity federation (`.github/workflows/cora-review.yml`, as in cora-code#700): when `ANTHROPIC_FEDERATION_RULE_ID`, `ANTHROPIC_ORGANIZATION_ID`, `ANTHROPIC_SERVICE_ACCOUNT_ID` and `ANTHROPIC_WORKSPACE_ID` are set it exchanges its GitHub OIDC token for a short-lived token (sent only to `api.anthropic.com`, model `ANTHROPIC_MODEL`, default `claude-opus-5-5`); otherwise it falls back to `CORA_API_KEY`, `CORA_BASE_URL` and `CORA_MODEL`, and fails if those are missing. No product change.
- **A missing target is a 404 on every endpoint, and a 500 body is generic (#1517, part 2)** - `PUT /memory` (missing id), `POST /room/rename` (missing room), `POST /room/memory/move` (missing target room), `POST /namespaces/rename` (missing source) and `POST /consolidate/pair` (missing id) answered 400 with a `Validation error:` prefix; they now answer 404 with the bare message (`Memory not found: <id>`, `Room not found: <id>`, `Namespace not found: <ns>`, `memory <id> not found`), like the other endpoints that name a thing. Other validation failures stay 400. A 500 from the endpoints that map core errors now carries `Internal server error` (the detail is logged) instead of the error's own text; an embedding failure keeps its message because it says what to do (`uteke repair`). The core raises `Error::NotFound` at these five sites, so MCP and CLI messages lose the `Validation error:` prefix too. Agreed with cloud in uteke-cloud#244 (cloud follows for `room/rename` and `consolidate/pair`).
- Embedding calls go through one module, #1538 (part of #1543). Initialisation, the embedder lock and the retry now live in `embedding.rs` (`Uteke::embed`, `embed_once`, `embedder_max_seq_len`); the ten call sites (recall, explain, document search, document chunks, room recall, update, import, `embed_text`, writes, reembed) ask it, and the five `expect("embedder ensured above")` panics are gone. Behaviour change: query, document and room embedding now retry a transient failure like writes did (3 attempts, 200/400/800 ms) instead of failing at once; `reembed` takes the lock per row instead of for the whole loop and still makes one attempt per row, so a repair over a dead backend reports each failed row without waiting. A write that cannot generate a vector is still stored FTS5-only with a warning; an embedder that cannot start is still an error.
- Internal: tests can supply their own embedder through the public open path (#1542, part of #1543). `test_support` gains `open_with_embedder`, `open_with_embedder_at` and a `RecordingEmbedder` (records every text, can fail its first calls); the 33 core tests that were `#[ignore]`d because `Uteke::open` needs the ONNX runtime now run in CI with the deterministic keyword embedder (the document-chunk, wikilink-enrichment, room, dedup, fusion and verify/repair tests among them). No production code change.
- **MCP and the server read the engine settings like the CLI (#1515, part 4)** - `uteke-mcp` used to open the store with the built-in defaults and ignore `uteke.toml` for recall, tier, graph rerank, dream, lifecycle and the embedding fallback. It now loads `EngineSettings` (global file, project file with its untrusted keys stripped, `UTEKE_RECALL_*` / `UTEKE_GRAPH_*` / `UTEKE_EMBED_FALLBACK_*`) and applies it, and `uteke_recall` uses `[recall] min_score`, `min_score_strict` and `default_strategy` when a call gives none, as `POST /recall` does; a call's own floor or strategy still wins. MCP over HTTP (`POST /mcp`) gets the same from the server's settings. `uteke-serve` now also honours the `UTEKE_RECALL_*` and `UTEKE_GRAPH_*` variables (it ignored them before). With no `[recall]` section and no variable nothing changes.
- Internal: one `EngineSettings` and one apply step, #1515 part 3 (round 2 of the architecture deepening, #1523). `uteke_core::EngineSettings` holds `[tier]`, `[recall]`, `[dream]`, `[lifecycle]` and `[embed_fallback]`, and `FallbackSettings` is deserializable like the others; the CLI config and the server config embed it with `#[serde(flatten)]` instead of writing the five sections twice, and `Uteke::apply_settings` replaces the sequence of setters that the CLI and the server each repeated (the CLI no longer applies the fallback in a separate block; the server logs the dream and lifecycle settings on every start, not only when the section exists). MCP does not use it yet (next part). No behaviour change, checked by running the CLI and the server built from `develop` and from this branch on the same config with all five sections, a partial file and an invalid one.
- Internal: `[recall]` is read into one core type, #1515 part 2 (round 2 of the architecture deepening, #1523). `uteke_core::RecallSettings` owns the nine keys, their defaults and the `UTEKE_RECALL_*` / `UTEKE_GRAPH_*` overrides with their range checks (moved from the CLI, tested with an injected lookup); the CLI config uses it as its `[recall]` type and the server drops `RecallFileSection` and its `Option` chains. The server still does not read the `UTEKE_RECALL_*` variables: that is decided in the apply step of part 3. No behaviour change, checked by running the CLI and the server built from `develop` and from this branch with the same `[recall]` section and environment.
- Internal: `[tier]`, `[dream]` and `[lifecycle]` are read straight into the core types, #1515 part 1 (round 2 of the architecture deepening, #1523; the first step of closing #1355). `uteke_core::{TierConfig, DreamConfig, LifecycleConfig}` now implement `serde::Deserialize` (each key optional, the core default for the rest; negative tier days are still rejected), so the CLI config uses them as its section types and the server drops its three `Option` mirror structs and the field-by-field default chains. `[recall]` and `[embed_fallback]` follow in the next parts. No behaviour change.
- Internal, API: transports no longer reach into the store, #1521 (round 2 of the architecture deepening, #1523). `Uteke::store()` and `Uteke::graph_store()` are no longer public (a breaking change for crates that depend on `uteke-core`); `Uteke` offers `count_active`, `list_deprecated` and `graph()` (the knowledge graph) instead, and `store_for_tests()` exists behind the `test-support` feature for fixtures. The private module of the `Uteke` room operations is now `room_ops`, so it no longer shares a name with `memory::rooms`. No behaviour change.
- **`remember` with `detect_contradiction` writes like plain `remember` (#1514, part 1)** - the two now share one embedding step and one commit step. The contradiction path used to skip the memory type check (an unknown type was stored), embed JSON content as raw text instead of the flattened text, try the embedding once, and fail the whole write when the embedding failed. It now rejects an unknown type, embeds the flattened text, retries like `remember`, and on a persistent embedding failure stores the memory FTS5-only with a warning (the contradiction check is skipped without a vector, as the duplicate check is). Import and consolidation move onto the same commit step in later parts, once uteke-cloud#242 is answered.
- Internal: the redaction flag policy is its own module, #1520 (round 2 of the architecture deepening, #1523): `redaction_flags::resolve` decides which `redacted` / `redactions` flags a memory carries after an update as one pure function with a test per rule, and `update_memory_detailed` loses its inline five-arm `match`. The three flag helpers moved with it and are still reachable as `uteke_core::privacy::{with,without,carry}_redaction_flags`. No behaviour change.
- Internal: errors are classified once, part of #1517 (round 2 of the architecture deepening, #1523): `Error::NotFound` and `Error::class()` (`BadRequest`, `NotFound`, `SecretDetected`, `Internal`), and one `core_error` mapping in the server instead of seven hand-written `Validation => 400, else 500` arms. The two handlers that matched `contains("not found")` (`POST /doc/move`, `DELETE /room/delete`) now read the class. HTTP statuses do not change: a missing memory on update or a missing room on rename still answer 400 until the contract with uteke-cloud moves them. The one visible difference is the text of the `POST /doc/move` 404, which no longer starts with `Validation error:`.
- Internal: `ort` 2.0.0-rc.12/rc.13 to rc.14 (replaces the dependabot PR, which cannot build): rc.14 builds sessions from an explicit `Environment`, so the one process-wide environment is now created in `embed::ort_init` and handed to `Session::builder`. The bundled ONNX Runtime stays at 1.24.4 (`api-18`). Checked with the real model: `remember` writes the embedding and `recall` finds it.
- Internal: privacy filter modes and flag helpers, part 2b-1a of #1464 (`uteke_core::privacy`): `PrivacyMode` (`redact`, `strict`, `off`), `PrivacyConfig::prepare`, `Error::SecretDetected` and the `metadata.redacted`/`redactions` helpers. Not wired to a write path yet.
- Internal: privacy filter token rules and PEM blocks, part 2b-1a of #1464 (`uteke_core::privacy`): Stripe, `whsec_`, Slack, Google, Basic and `Token`/`Bot` auth, `curl -u`, password flags and URL passwords, and PEM private key blocks in their escaped, CRLF, collapsed, quoted and string-literal forms. Scan windows only bound the work. The shared vectors move to version 3 (113 cases so far).
- Internal: the privacy filter is wired into the core write paths, part 2b-1 of #1464: `remember`, `remember_with_contradiction`, room remember, `update_memory` and `import` mask secrets in the CONTENT before it is embedded, indexed or stored, so a masked secret is absent from the row, the FTS5 index, the timeline and the database file (checked by scanning the file bytes). `Uteke::set_privacy_config` takes `PrivacyMode` (`Redact`, the default, `Strict` or `Off`) and the allowlist; a masked memory gets `metadata.redacted = true` and `metadata.redactions` (`[{kind, count}]`, never a value), a `redacted` timeline event, and `RememberOutcome.redactions`. The flags follow the content: an update to clean content drops them, a masked round trip or a metadata-only update keeps them. `Strict` returns the new `Error::SecretDetected { kinds }` (an import skips that row). Detection was reworked after two adversarial reviews (on 330 ordinary texts the first version masked 139, on 147 leaks it missed 62; now 3 and 16): a bare `key`, `pass`, `token` or `secret` is an ordinary word and a name only when compound (`API_KEY`, `DB_PASS`, `apiKey`, `PGPASSWORD`) or written with `=`; a key or token value needs a digit, so type annotations and code references (`token: &str`, `config.jwtSecret`) are left alone; paths, ARNs, digests, `0x` addresses, versions and dates are not secrets; quoted values, URL query strings, glued pairs (`MODE=prod;API_KEY=...`), escaped JSON, table cells and CLI flags (`--password`, `docker login -p`, `curl -u`) are read whole; new kinds: Basic and `Token` authorization headers, passwords in URLs, Stripe, Slack, Google, npm and webhook secrets; a private key block needs its matching END (or is cut off) and key-like content. Known limits, next parts: metadata, tags and `source` are not scanned, the structural import (`uteke import` of a full export), room consolidation and the LLM extraction paths do not call the filter yet, a secret glued to letters or `_` (`MY_ghp_...`), a quoted passphrase with spaces and a value containing `(` can still pass, a field named `password` holding a hyphenated phrase is masked, and nothing reads `[privacy]` from `uteke.toml`, so until part 2b-2 the default `Redact` applies to every write.
- Internal: privacy filter assignment scanner, part 2b-1a of #1464 (`uteke_core::privacy`): a secret-like name must end in a whole secret word (`API_KEY`, `DB_PASS`, `apiKey`; qualifiers such as `_PROD` are ignored), values are read whole (quotes, escaped JSON, `:=`, `=>`, table cells, `&`/`;` pair boundaries, passwords with `,` or `\`), and benign values (paths, ARNs, digests, versions, ULIDs, dates, emails, shell references, identifiers, placeholders) are left alone. On the 330-case benign and 147-case secret review corpus: 3 false positives, 16 misses (the first detector: 139 and 62). Shared vectors complete at version 3 (192 cases). A block of key lines is followed to its end up to 1 MiB.
- Internal: `docs/privacy-filter-cases.json`, the shared test vectors of the privacy filter (35 cases: every kind and 23 inputs that must stay untouched; inputs are split into fragments so no complete token appears, and the file is excluded from Cora review in `.cora.yaml` because its secret-shaped assignments are the point of the test). `uteke-core` pins every case, and uteke-cloud pins parity against the same file (uteke-cloud#218). Part 2a of #1464.
- Internal: `memories.author`, part 1 of #1427 phase 2 (schema v22): an optional, free-text author on the memory itself, usable without a room. The first open by a build with this change migrates the store in place (additive `ALTER TABLE`; a memory that belongs to exactly one room takes that room link's author, the rest stay unset). `Memory` gains `author` (omitted from JSON when unset) and `Uteke::set_author` validates it (trimmed, 1 to 128 characters, no control characters). No HTTP, MCP or CLI input accepts it yet: that follows once uteke-cloud#219 is answered.
- Internal: privacy filter detection module, part 1 of #1464 (`uteke_core::privacy`): `redact` masks AWS access keys, GitHub tokens, `sk-` API keys, bearer headers, JWTs, PEM private key blocks and long secret-named assignments (`API_KEY=...`, with an entropy check and exceptions for hashes, UUIDs, paths and placeholders), keeping the shape (`ghp_[REDACTED:github-token]`), with an allowlist for false positives. Nothing calls it yet: it is wired into the write paths, behind `[privacy] mode`, in part 2, after the cloud contract answer (uteke-cloud#218).
- Internal: scope-isolation regression gate, parts 1 and 2 (#1467): the HTTP suite runs 20 scoped read requests through `route` (every recall strategy, search, list, recent, export, graph, room, orphans, tags, stats, doc) and a test fails when a read route is added to the registry without an isolation check or a documented exemption. Part 1: a two-namespace fixture with overlapping vocabulary and a core suite asserting that `recall` (every strategy), unified recall, `search`, `list`, tags, export, room recall and graph views never return a record from another namespace. The fixture ships behind the `test-support` feature of `uteke-core` for the server, MCP and CLI suites that follow.
- Internal: scope-isolation regression gate, part 3 (#1467): the MCP suite over the read-only tools (a test fails when a tool is added without an isolation check or an exemption), a CLI suite that runs the binary against a two-namespace store, and `docs/isolation-suite.md`, which lists what each transport covers and the exemptions.
- **`tools/list` for a read-only token lists only the tools it can call (#1446)** - MCP over HTTP advertised every tool to read-only callers, which then failed at call time. A read-only caller now sees exactly the read tools; full-access callers, the stdio transport and `tools/call` are unchanged. Contract: uteke-cloud#203 (approved by the owner).
- **`unsafe_code` is now enforced (#1456)** - the workspace declared `unsafe_code = "forbid"` but no crate inherited it, so nothing was enforced. Every crate now has `[lints] workspace = true` and the level is `deny`: production code cannot contain `unsafe`, and only the five test modules that call `std::env::set_var`/`remove_var` (edition 2024) opt out with `#[allow(unsafe_code)]`. `forbid` cannot be used because it cannot be relaxed per module.

## [0.21.1] - 2026-10-15

Patch release. Theme: **`uteke upgrade` verifies a minisign signature, Homebrew
installs keep their embeddings, and `--json` output stays clean.** 0.21.1 is the
first release whose `checksums-sha256.txt` carries a minisign signature. A
0.21.0 binary only checks the SHA-256 and never verifies the signature, so the
signature protects `uteke upgrade` from 0.21.1 on.

### ⚠️ Behavior Change

- **`uteke upgrade` is stricter (#1327, #1462)** - it installs only stable releases (`vX.Y.Z`), refuses to downgrade, and fails closed unless the release has a valid minisign signature for `checksums-sha256.txt`. A release without a `.minisig` cannot be installed by `uteke upgrade` until the maintainer signs it.
- **CLI log lines go to stderr (#1461, #1471)** - scripts that read log lines from stdout must read stderr instead; `--json` output is now parseable even when a warning is logged.

### Security

- **`uteke upgrade` verifies a minisign signature over `checksums-sha256.txt` (#1327)** - the release maintainer signs the checksums offline (`scripts/sign-release.sh`) and uploads `checksums-sha256.txt.minisig`; the embedded public key (`scripts/uteke-release.pub`) and the trusted comment `uteke <tag>` are checked before any hash in the file is trusted, so a tampered file is rejected, one release's files cannot be served as another's (the signature is bound to the tag), and `uteke upgrade` now refuses to downgrade to an older release. It also installs only stable releases (`vX.Y.Z`), never a pre-release or build-metadata tag. The signature is checked by `uteke upgrade` only: `install.sh`, `install.ps1` and Homebrew do not verify it (verify manually per SECURITY.md). A missing or invalid signature is a hard failure; `UTEKE_UPGRADE_SKIP_CHECKSUM=1` skips it too. Manual steps are in SECURITY.md.
- **rustls 0.23.46 (#1455)** - fixes RUSTSEC-2026-0346 to RUSTSEC-2026-0349 in the TLS stack used by the HTTP client.

### Fixed

- **`ORT_LIB_PATH` pointing at a directory no longer leaves uteke without embeddings (#1459)** - the Homebrew shims exported the `libexec` directory (v0.19.0 onwards), `dlopen` failed on it, and every such install silently stored memories FTS5-only (`embedding_written: false`, `uteke verify` MISMATCH). A directory that holds the platform library (`libonnxruntime.so`, `libonnxruntime.dylib` or `onnxruntime.dll`) is now accepted with a warning; a directory without it is a clear error that says to set the library file. The tap fix is codecoradev/homebrew-tap#10 (`brew update && brew reinstall codecoradev/tap/uteke`). Docker and the release tarballs were not affected.
- **CLI log lines no longer corrupt `--json` output (#1461)** - the console log layer wrote to stdout, so any WARN or ERROR (for example a failed embedding) was printed in front of the command's JSON and `json.loads(stdout)` failed. Console logs now go to stderr; the log file and the command output are unchanged.

### Changed

- Internal: the server dispatch is split into one named handler per route group (#1344, #1458); dependabot batch for `toml`, `usearch`, `uuid` and `serde_json` (#1457).
- Internal: `release-signature-reminder` workflow and script open and re-ping a `Sign release vX.Y.Z (minisign)` issue until the offline minisign signature is on the release, and close reminders for superseded releases automatically (#1327).

## [0.21.0] - 2026-10-13

Minor release. Theme: **honest recall feedback, one access policy for MCP over
HTTP, and a server that reads the same `uteke.toml` as the CLI** — recall and
search hits are counted apart from explicit gets (and once per call), a
read-only token can use the MCP read tools, `uteke-serve` honours
`[embed_fallback]`, `[tier]` and more of `[recall]`, namespaces start their
deprecation, and the release checksums are signed. 39 PRs since v0.20.1.

Upgrading: the first open by 0.21.0 migrates the store to **schema v21**
automatically (an in-place `ALTER TABLE` that adds `memories.recall_count`;
existing rows start at 0). The 0.21.0 release is the first whose
`checksums-sha256.txt` comes with a cosign signature bundle (see Security).

### ⚠️ Behavior Change

- **`access_count` now only grows on an explicit `get`; recall and search hits go to the new `recall_count` (#1337, #1397, schema v21)** - `recall`, `recall_context` and `search` bump `recall_count` instead of `access_count`. Salience, aging (`recompute_importance`) and orphan scoring use `access_count + 0.5 * recall_count`, so automated recalls (session hooks, agents repeating a query) no longer reinforce the same memories as strongly as an explicit get. Historical `access_count` cannot be split and is left as it is. `Memory` gains a `recall_count` field (`#[serde(default)]`, so old exports still import). Contract issue: uteke-cloud#135.
- **A recall is counted once, and only for the memories it returns (#1407, #1412)** - a default (`fusion`) recall bumped the counter 3 times per memory and also counted candidates that were never returned. The counter is now touched once per user-level call on the final results; a recall served from the recall cache now counts too. `recall --explain` and the point-in-time candidate search no longer touch counters.
- **`uteke-serve` applies more of `uteke.toml`** - `[embed_fallback]` (#1414, #1415), the `graph_density_weight`, `graph_authority_weight`, `graph_rerank_enabled` and `jaccard_weight` keys of `[recall]` (#1416, #1417), and `[tier]` (`hot_days`, `warm_days`, `hot_boost`; #1418, #1419) were read by the CLI but silently ignored by the server. A server whose config already sets them now uses them; absent keys keep the previous behaviour.
- **HTTP `DELETE /forget` rejects a non-hex id** with `400 Invalid memory id '<id>' (expected a UUID or hex prefix)`, the rule MCP has had since #1328 (#1435, #1436; see Security).

### Security

- **Read-only tokens and MCP (#1439, #1441)** - `POST /mcp` used to be a write route, so a read-only token could not call any MCP tool, and a token that could reach it could call every tool. MCP now gates each tool: a read-only token can call the read tools (recall, search, list, get, stats, room and document reads) and gets a tool error (`isError: true`) from every write tool. Write tokens and the stdio transport are unchanged.
- **`%` and `_` in a forget id no longer act as LIKE wildcards (#1435, #1436)** - `DELETE /forget?id=%25` matched every memory whose id contains "25" and deleted it when exactly one matched. Id prefix resolution now escapes `%`, `_` and the escape character for every caller, and HTTP forget validates the id charset. MCP was never affected.
- **Signed release checksums (#1327, #1394)** - the `Release` workflow signs `checksums-sha256.txt` with cosign keyless signing and publishes `checksums-sha256.txt.bundle` next to it; the certificate is bound to this repository's workflow identity, so there is no key to trust. v0.21.0 is the first release with the bundle. `SECURITY.md` ("Verifying a release") shows how to verify it. `uteke upgrade` does not verify the signature yet.
- **`uteke upgrade` hardening (#1421, #1422)** - the whole release tag must be `[0-9A-Za-z.-]` with at most one leading `v` (an unchecked suffix used to reach the download URL and file name); the archive is capped at 128 MiB and `checksums-sha256.txt` at 1 MiB, enforced while streaming; archive entries must be plain relative paths (no absolute path or `..` component). `UTEKE_UPGRADE_SKIP_CHECKSUM` stays, with a multi-line warning that the archive is not verified.
- **quinn-proto 0.11.19 (#1442)** - fixes RUSTSEC-2026-0338 to RUSTSEC-2026-0342 in a transitive dependency of the HTTP client stack (uteke-cli, docgen).

### Added

- **`uteke_room_recall` parity with `uteke_recall` (#1335, #1389, #1391, #1392)** - optional `min_score`, `tags` (any-of), `pack` with `budget_chars` and `exclude_ids`, and `full_ids`; each result shows its memory id. In pack mode the response keeps the `skipped` reasons and `limit` is applied after `exclude_ids`.
- **Name filter for `uteke_room_list` (#1336, #1393)** - optional `name`: a case-insensitive substring match on room id or title, combined with `namespace`. Omitted, the full list is returned as before.
- **"Conventions first" rule (#1395, #1396)** - `uteke guide`, `GET /guide`, the bundled skill and a new `instructions` field in the MCP `initialize` response tell agents to look for the workspace's memory convention (a `*conventions*` room or doc, AGENTS.md, CLAUDE.md) before writing.

### Changed

- **One typed request per operation, shared by HTTP, MCP and the CLI (#1343; #1423 recall, #1424 list, #1425 remember, #1426 forget)** - parsing, defaults, caps and validation moved to `uteke-core` (`recall_request`, `list_request`, `remember_request`, `forget_request`). Extraction only: routes, shapes, defaults, caps and error texts are unchanged (except the forget id fix above); the remaining surface differences are explicit policy values.
- **The API registry drives routing and the read-only gate (#1344, #1437)** - `api_registry::ENDPOINTS` is the table the router and the read-only-token gate read; a route without a registry row answers 404 before any handler runs, so a new write route is gated by construction. Behaviour is unchanged; `GET /routes` and the generated docs are byte-identical.
- **Recall paths without an embedder return an error instead of panicking (#1439, #1443)** - defensive: none of these paths is reachable today. `retry_embed` also returns validation errors at once instead of retrying them.

### Deprecated

- **Namespaces (#1427, #1434, phase 1: the signal)** - namespaces are deprecated and will be removed in a future 0.x release; organise with rooms, tags and author instead. Nothing changes in routing, storage or reads, and the `namespace` parameter keeps working everywhere. Writing to a non-default namespace (omitting it or passing `default` is not deprecated) now returns a one-sentence warning: the `warning` field of HTTP `/remember` and `/room/remember`, an optional `warning` on `/extract`, `/import`, `/room/create` and `PUT /memory` (absent for the default namespace, so those responses are byte-identical), the tool text of MCP `uteke_remember`, `uteke_update` and `uteke_room_create`, and one stderr line from `uteke remember`, `uteke import` and `uteke room create` (stdout and `--json` unchanged). The server logs it at WARN once per distinct namespace. MCP tool descriptions, `uteke guide`, the skill and the docs ("Namespaces are deprecated" in `docs/multi-agent.md`, with the phase plan) steer to rooms, tags and author.

### Fixed

- **An explicit --store no longer routes through a running server (#1439, #1444)** - with `[server] enabled = true` and `uteke-serve` running, `remember`, `recall`, `search`, `list`, `stats` and `forget` went to the server, which serves its own store, so `--store <other path>` silently read and wrote the wrong database. An explicit `--store` naming a different store now always runs locally; `--store` pointing at the default store still uses the server.

### Docs

- **Reaching the server from another device on the LAN (#1431, #1433, #1438, #1447)** - a LAN access guide in `docs/configuration.md` (token first, bind address, read-only token, Host header, plain-HTTP caveat), MCP authentication options in `docs/mcp.md`, and both installers now end with an optional note pointing to the guide. No default changes.
- **Docker (#1413, #1420)** - `.env` versus `environment:`/`env_file:` in Compose, `UTEKE_AUTH_TOKEN`, and the external-embedder setup.
- **Reading recall scores (#1405, #1406, #1408, #1409)** - what each strategy's score means, the additive salience/recency boosts (default weight 0.1 on both CLI and server) and what that means for `--min`.
- Internal: release procedure, mutation gate and memory conventions in AGENTS.md (#1382, #1388, #1404, #1440), Homebrew tap PR format and checksum check in the release workflow (#1384), Cora review against the PR's base branch (#1386), raw v0.20.0 LongMemEval results (#1390), mutation-killing tests (#1403), README anchors and CHANGELOG link refs (#1411, #1428, #1429, #1430).

## [0.20.1] - 2026-10-09

Patch release. Theme: **use an external OpenAI-compatible or Ollama embedder with `uteke-serve` and the Docker image.** Two fixes, nothing else (no schema change, no API change).

### Fixed

- **`uteke-serve` ignored the embedding configuration (#1399, #1401)** - the server opened its store with a hardcoded `onnx` backend, `ServerFileConfig` had no `[embedding]` section and `UTEKE_EMBEDDING_BACKEND` was only read by the CLI, so an external OpenAI-compatible or Ollama embedder could never be used by the server. The server now reads `[embedding]` (backend, model, api_key, base_url, endpoint_path, dims) and `[vector]` from `uteke.toml`; `UTEKE_EMBEDDING_BACKEND` (non-empty) wins over the file, `onnx` stays the default, and an unsupported backend exits at startup with a message naming the supported ones. The project-local `.uteke/uteke.toml` stays untrusted for `embedding.*`. Deployments without these settings behave exactly as before.
- **Docker entrypoint downloaded the ONNX model for every backend and looped when `/data` was not writable (#1398, #1400)** - with `UTEKE_EMBEDDING_BACKEND=openai|ollama` (env, or `[embedding] backend` in `$UTEKE_HOME/uteke.toml`) the ~208 MB model download is now skipped. When a download is needed but the data dir is not writable, the container exits with a message naming the fixes (chown the volume to uid 1000, pre-populate the model, or use an external embedder) instead of dying on a bare `mkdir` error and restarting forever. The server still needs a writable data dir for `uteke.db` and the index files.

## [0.20.0] - 2026-10-08

Minor release. Theme: **one write policy for the vector index, atomic documents,
shared config resolution, and a security/robustness sweep** — every index
mutation now goes through a single module, document upserts are
embed-then-commit, `uteke.toml` is resolved by one implementation for the CLI and
the server, `GET /graph` finally serves the data `remember` writes, and the
validated findings of the v0.19.1 review (#1319) are fixed. 29 PRs since v0.19.1.

### ⚠️ Behavior Change

- **List `limit` is capped at 1000** on `/list`, `/recent`, `/contradictions`, `/doc/list` and deprecated listings (#1321); `/extract` `max_facts` is capped at 100. Defaults are unchanged.
- **CORS is off by default** (a wildcard `*` is opt-in), 500 responses carry a generic body, and request query strings are no longer logged (#1321).
- **Project-local `.uteke/uteke.toml` can no longer set credentials, endpoints or `[server]`** (`embedding.{backend,api_key,base_url,endpoint_path}`, `embed_fallback.*` and `extraction.*` credentials/endpoints, the whole `[server]` section); set them in the global config, or `UTEKE_TRUST_PROJECT_CONFIG=1` to trust the file (#1321, #1354). The server now applies the same rule and merges project sections per key instead of replacing whole sections.
- **`GET /graph` node ids are memory ids** (they were graph-node ids), edges are the live `memory_edges` plus explicit graph edges, and the response gains `node_id`/`limit` query parameters and a `truncated` flag; edges also carry `source`/`target` (#1366, #1370). `POST /graph/edge` still returns the node ids it created and both id kinds are accepted.
- **Document upsert/update is atomic**: if embedding fails (or no embedder is available) nothing is written, instead of leaving a half-written document (#1350). Re-parenting through `doc upsert` now moves the whole subtree and rejects cycles and results deeper than 10 levels (#1378).
- **Bulk "cold" forget skips pinned memories** (#1333).
- **List/search/`list_at_time` payloads carry the stored `slug`, `source`, `source_type`, `author_type`, `deprecated_at`** instead of defaults (#1346, #1333). Shape unchanged.
- **Auto-created `similar_to` / `possible_duplicate` links** no longer point at deprecated memories and small namespaces inside a large index now get their own links (#1371). The default `fusion` recall does not read edges; LongMemEval fast50 (default strategy) is unchanged: recall@5 0.980, recall@10 1.000.

### Security

- **Host header validation blocks DNS rebinding** (#1326, #1360).
- **`/import` size limit, `/mcp` body limit and CORS, and `resolve_id` hardened** (#1328, #1359): the import cap and its 413 message agree with the body limit, an oversized `/mcp` body returns 413, and ids accept only hex digits and dashes (no LIKE wildcards in the prefix scan).
- **A lock timeout no longer deletes the index files of another process; the server releases its request slot on panic; the CLI sends `UTEKE_AUTH_TOKEN` to the local server** (#1320).
- **LIKE wildcards in document paths are escaped** (#1378): `_` and `%` in a stored path used to match unrelated documents, so moving or deleting `/my_doc/` could rewrite or remove `/myxdoc/...`.

### Added

- **`full_ids` option for MCP `uteke_list`, `uteke_recall` and `uteke_room_memories`** (#1357, #1358): prints full UUIDs instead of the 8-character prefix, which is ambiguous for UUIDv7 ids written within ~65 s.
- **`GET /graph?node_id=&limit=`** and an MCP `uteke_graph` that lists the latest edges and takes `limit` (#1370).
- **Vector index sidecar consistency check on load** (#1325, #1362): the `.keys` file carries a digest and row count of the index; a mismatch (crash between the two renames, missing sidecar) rebuilds the index from SQLite.
- **`doc export` writes every document** to `--output` and honours the namespace; JSON export is an array of full documents (#1376).
- **Namespace/room/tag conventions in the bundled skill** (#1356) and a refreshed skill with a command-coverage test (#1329).
- Configuration docs: what a project config may not set.

### Changed

- **`index_sync`: one module owns every vector index write** (#1340, #1347, #1348): a single retry/persist policy, deterministic dimension errors are not retried, and an outcome that says what actually landed. 60 hand-written call sites across 7 modules went away.
- **Index saves are batched** (#1322, #1363): a save happens after 64 mutations or 2 s, with flushes on shutdown and drop, instead of rewriting the whole index on every write.
- **vecq index is compacted when dead rows pass 25 %** (#1324, #1364).
- **The embedder lock is released between document chunks** (#1323, #1361).
- **`remember` no longer scans the namespace** for dedup and auto-linking (one query over the candidates) and no longer holds the index write lock while wiring edges (#1368, #1371).
- **`uteke.toml` is resolved by one module for the CLI and the server** (#1342, #1354): per-key merge, one untrusted-key policy, per-layer validation; adding a config key now needs only a struct field.
- **All `memory` SELECTs share one column list** with the row decoder (#1339, #1346).
- Edges to deprecated memories no longer count in graph rerank or edge traversal (#1367, #1373).

### Fixed

- **FTS5 results had shifted metadata columns** (#1333): `slug`, `source`, `source_type`, `author_type`, `deprecated_at` were misread on hybrid recall and `recall_explain`.
- **The exclusive index lock was lost after the first save on Unix** (#1333): the flock stayed on the replaced inode.
- **`doc_search` paired chunk scores with the wrong rows** when a chunk row was missing (#1333); `resolve_db_path` no longer `chmod`s a directory it did not create (#1333).
- **Changing a document title failed with "database corruption"** or left stale tokens in the search index (#1349, #1351): the `documents_fts` update/delete triggers now use the FTS5 `'delete'` command; existing stores are healed and the index rebuilt on open.
- **MCP `uteke_graph_add_edge` and `dream` contradiction edges violated the graph FK** (#1365, #1370).
- **Documents**: `has_children` stays in sync on delete and re-parent, `move` of a legacy row with an empty path no longer rewrites every document (#1375); a re-parenting upsert carries its descendants (#1377, #1378).
- **`tags rename` onto an existing tag duplicated it**, `VectorIndex::build` on an empty store reset the dimension to 768, and `recompute_importance` loaded every embedding and committed per row (#1375).
- **CLI**: `verify-checksums --json` exits 1 on a mismatch and matches the file name exactly; `[lifecycle]`, `[aging] max_access_count`, `update_check` and `doctor_footer` in config files are honoured; non-ASCII titles no longer panic; `doc move/update --json` is valid JSON (#1334, #1376).
- **CLI recall flags** the server cannot honour fall back to the local store instead of being dropped; `list --entity/--category` paginates the matches; `doc list --tree` prints descendants; `upgrade` verifies every new binary before installing any; the batch-import bail-out and `onboard` TOML escaping and legacy `migrate_content` are fixed (#1376).
- **`uteke upgrade` verification no longer fails with "Text file busy"** on a freshly written binary (#1338).

### Docs

- Benchmark tooling: `make_fast_eval.py` finds its id list, `modal_fanout.py` takes `LMEVAL_MODEL_DIR`/`UTEKE_RELEASE`, dataset size corrected (#1374).

### Dependencies

- uuid 1.27.0, usearch 2.26.3.

---
## [0.19.1] - 2026-10-05

Patch release. Theme: **upgrade-path reliability** — `uteke upgrade` and the
startup update check resolve the latest release through the 302 redirect again
instead of hammering the rate-limited GitHub API, the API fallback honors
`GITHUB_TOKEN`, and the upgrade workspace is hardened against local tampering.
Also ships the committed Hermes plugin package (#1301) and the plain
`/remember` explicit-type fix (#1303) that were merged after v0.19.0 was tagged.

### Fixed

- **`uteke upgrade` / update check fail with "Failed to determine latest version" under GitHub API rate limiting (#1307, #1308)** - the primary resolution path (HEAD `/releases/latest`, read the 302 `location` header) was dead code because reqwest follows redirects by default and landed on the tag page (200, no header); every check fell through to the unauthenticated GitHub API (60 req/h per IP) and failed hard once exhausted. The probe now disables redirect following, validates the extracted tag (v-prefix, numeric major.minor.patch, query strings stripped), and the API fallback got clearer 403/429 messaging.
- **GitHub API fallback ignores `GITHUB_TOKEN` (#1307, #1309)** - the rate-limit error advised setting `GITHUB_TOKEN` while the request never sent it; the fallback now attaches it as a bearer token (raises the cap to 5,000 req/h) and the 403/429 message distinguishes whether a token was in play.
- **Upgrade workspace hardening (#1307, #1310)** - the temp dir is a private `tempfile::TempDir` (random suffix, 0700) instead of the predictable shared `/tmp/uteke-update-{version}` (symlink-attack + collision surface), and it self-cleans on every early-return path; the archive download client gained 10s connect / 300s overall timeouts; `parse_checksum` requires an exact filename match so a companion artifact (e.g. `.sig`) can never satisfy the lookup.
- **`update_check = false` opt-out now honored on the fresh-cache path (#1307, #1310)** - previously the config opt-out was only checked inside the background thread, so opt-out users still saw the update banner whenever the 24h cache was fresh.
- **Plain `/remember` honors explicit `type` (#1302, #1303)** - an explicit memory `type` on the plain (non-room) remember path is respected, unknown types are rejected with a loud 400, and room-path behavior is unchanged.

### Added

- **Committed Hermes plugin package + drift guard (#1301)** - `integrations/hermes/` ships the rendered plugin package so Hermes Desktop detects the repo in its "Install plugin" dialog and catalog; template edits require re-rendering via `scripts/render-hermes-integration.sh` (byte-parity guard test).

---
## [0.19.0] - 2026-09-29

Minor release. Theme: **agent-facing API surface + audit-grade history** —
machine-readable route introspection, verify/repair over HTTP and MCP, an
append-only audit timeline, budgeted context packing, and two namespace
correctness fixes. Note: the previously prepared [0.18.2] patch line
(unified doc recall fix + honest embedding-write reporting, merged to
develop on 2026-09-18) was never tagged — no v0.18.2 tag or release exists,
the latest release remains v0.18.1 — so its contents ship in this version.

### Added

- **Audit-grade timeline — history survives forget and deprecation (#1280, schema v20)** - the `timeline_events` table is rebuilt without the `ON DELETE CASCADE` foreign key, so deleting a memory no longer wipes its history; `deprecate_with_reason` records a `deprecated` event with its reason (idempotent), hard `forget()` writes a `forgot` tombstone before the delete, and the migration backfills `created` events for memories that predate the timeline. New MCP tool `uteke_timeline` (`id`, optional `limit`) reads the trail, including tombstones of forgotten memories. Owner decision 2026-09-18: the timeline is the audit layer — history is never deleted.
- **Verify/repair over HTTP and MCP (#1272)** - `POST /verify` reports the SQLite row count vs vector index size with a match flag, `POST /repair` rebuilds the vector index from stored embeddings, and MCP gains `uteke_verify`/`uteke_repair` — a live store can be audited and repaired without restarting `uteke-serve` (write-token surface). Motivated by the stale-vector-index failure mode: rows exist in SQLite+FTS5 but not in the vector index, so memories go missing under fusion/hybrid until repaired.
- **SKILL.md ships in version lockstep with the CLI (#1274)** - the bundled agent skill's version line tracks `CARGO_PKG_VERSION`, enforced by two CI tests (parity with the workspace version, byte-equality with the canonical repo copy); content refreshed with the stale-index pitfall and a search-strategy guide (namespace = identity, room = context, tags = scope, when to prefer `fts5`).
- **Tier-tagged API registry + generated CORE contract list (#1276, uteke-cloud #81)** - every registered endpoint carries a contract tier (33 CORE, each verified against uteke-cloud's routers, and 44 LAB); docgen additionally emits `docs/core-contract.json`, the machine-readable CORE/LAB list consumed by uteke-cloud's route-parity gate, and the API Docs Fresh CI gate fails when it goes stale. CORE changes now require the cloud contract process, so semantic drift is flagged automatically.
- **Budgeted context pack: `recall --pack` (#1281 Phase 1)** - `uteke recall --pack [--budget <chars>] [--exclude-ids <ids>]` returns a `{selected, skipped, budget_used, budget_chars}` envelope instead of a bare ranked list: rank-order preserving greedy fill of a character budget, with per-item skip reasons (`excluded` for caller-supplied memory IDs already injected this turn, `budget` for items that no longer fit). Deterministic and LLM-free — ranking is untouched (fusion RRF remains the default strategy); this is a selection primitive, not a re-ranker. Surfaces: CLI flags, HTTP `POST /recall` (`"pack": true`, `"budget_chars"`, `"exclude_ids"`), MCP `uteke_recall` (`pack`, `budget_chars`, `exclude_ids`). Phase 2 (MMR diversity) is an experiment gated on LongMemEval + redundancy benchmarks per the issue.
- **`GET /routes` — machine-readable API route introspection (#1289)** - `uteke-serve` now serves the endpoint registry as JSON: method, path, tier (CORE/LAB), description, request/response types, and related issues for every route, straight from `api_registry::ENDPOINTS` — the same single source of truth that generates `docs/api-reference.md`. Consumers (typed clients, MCP tool descriptions, agent skill notes) can validate against the real contract instead of stale notes, closing the GET-vs-POST and param-name mismatch class that produced false "missing feature" reports. Auth follows the standard rules: anonymous callers get 401 when a token is configured (GET is allowed for read-only tokens, like every read endpoint). Registry entry is LAB tier (introspection only, no CORE contract impact); usage text and docgen grouping updated.

### Changed

- **`remember` reports embedding-write failures honestly (#1273)** - when embedding generation fails after retries, the vector insert fails, or index persistence fails, the memory is still stored (SQLite + FTS5, keyword-searchable) but every surface now says so instead of failing hard or passing silently: `remember_detailed`/`remember_typed_detailed`/`remember_auto_infer_detailed` return a `RememberOutcome { id, embedding_written, warning }`; `POST /remember` and `POST /room/remember` responses carry `embedding_written` + `warning`; the CLI prints a warning line and includes both fields in JSON output; MCP `uteke_remember` appends the warning to its result text. Recoverable any time via `uteke repair`. (Originally slated for the untagged v0.18.2 patch line.)

### Fixed

- **Doc list honors `--namespace` on CLI, HTTP, and MCP (#1268, #1269)** - `doc list` accepted a namespace nowhere despite the server help text advertising one; new `Store::list_documents_ns` applies an exact-match SQL filter, the HTTP `DocListParams` gains a back-compat `namespace` field, MCP `uteke_doc_list` accepts `namespace`, and NULL-namespace documents remain global-view-only by design (consistent with memory listing).
- **Unified recall (`--type all`) no longer floods results with cross-namespace documents (#1270, #1271)** - the document arm ignored the recall's namespace (`doc_search`'s `ns` parameter was unused), so documents from any namespace — including NULL-namespace rows — leaked into every scoped recall; new `Uteke::doc_search_in(query, limit, mode, namespace)` retains only exact-namespace documents (NULL-namespace docs are global-view-only, matching the #1269 doc-list semantics on develop). Document scores are now the raw hybrid RRF sum (~0.016–0.033) instead of the rank-derived `(k+1)/(k+1+rank)` that reported a fake 1.000 for rank-0 regardless of query and outranked every memory fusion score. The memory arm is called with `min_score 0.0` (#1223 rank-based scores) and the caller's threshold is applied post-merge, so `--min`/`--strict` behave consistently on both result types. Unified document results now carry their `namespace`. Core-only change (`crates/uteke-core/src/lib.rs`) — CLI/MCP/HTTP surface unchanged. Design note: documents are global by design (NULL namespace = global view), so namespace-scoped unified recall returns memories only; documents remain discoverable via global `doc search`. (Originally slated for the untagged v0.18.2 patch line.)
- **`GET /room/memories` honors the `namespace` query param (#1288)** - the endpoint parsed only `room_id`, `limit`, and `author`, so any `namespace` value was silently ignored and callers got a 200 with the room's full cross-namespace list — wrong scope presented as success (issue repro: 72 entries returned instead of the 19 in the requested namespace). The param is now parsed in the handler and applied at the SQL level via new `Uteke::recall_room_scoped(room_id, author, namespace, limit)`; `recall_room` remains as a compatibility wrapper with the old cross-namespace default. Filtering happens inside the same query as LIMIT (no fetch-then-post-filter, #1085 class), the four duplicated SQL variants collapse into one dynamically composed WHERE clause (literal fragments stay in SQL text, all values bound as parameters), and usage text, registry description, and `docs/api-reference.md` were regenerated. New core and server tests cover the scoped filter, author+namespace combination, legacy signature, and ghost namespaces.

### Docs

- Evergreen README hero banner + install URL consistency (#1283), star-history embed replaces the self-hosted chart (#1265), AGENTS.md points at the written CORE/LAB contract as source of truth (#1275).

### Dependencies

- clap 4.6.7, clap_complete 4.6.11, uuid 1.26.1, toml 1.1.6+spec-1.1.0, vecq-core 0.3.1.

## [0.18.1] - 2026-09-15

Patch release. Theme: **correctness and operational hardening** - structural
export round-trips cleanly in stores with soft-deleted memories, HTTP write
payloads reject unknown keys, `uteke upgrade` keeps every installed artifact
in sync with the release bundle, and `/health` no longer leaks instance
details to unauthenticated probes.

### Fixed

- **Structural export drops soft-deleted memory references (#1243, #1253)** - `room_memories`, `memory_edges`, and `timeline_events` dumps are filtered by the same liveness predicate as memories; `graph_nodes.memory_id` links to soft-deleted memories are nulled; manifest section counts match the rows actually exported. FK-enforced import into a fresh store now works for real production stores with deprecated memories.
- **HTTP write endpoints reject unknown keys (#1251, #1254)** - `POST /remember` and `POST /room/remember` return 400 naming the offending key (e.g. a v1-style `ns`) instead of silently dropping it and storing the memory in the default namespace.
- **`uteke upgrade` updates companion binaries and ORT libs (#1245, #1255)** - `uteke-serve`, `uteke-mcp`, and the bundled `libonnxruntime*` files are replaced from the same checksum-verified archive (atomically, preserving symlinks); the version comparison normalizes the release tag's `v` prefix so an up-to-date install is no longer re-offered the same release.
- **`GET /health` minimal payload for tokenless requests (#1252, #1257)** - without a valid token the endpoint answers `{"status":"ok"}` only (200, load-balancer friendly); version, memory counts, and update info require a valid bearer token or auth disabled. Server behavior only - CLI/MCP unchanged.

### Added

- **`uteke doctor` success footer (#1246, #1256)** - one quiet line after all checks pass (repo + managed cloud), human output only: skipped for `--json`, non-TTY (CI/pipes), and `doctor_footer = false` in `uteke.toml`.

## [0.18.0] - 2026-09-13

Minor release. Theme: **agent-operable memory plumbing** - ingest with explicit timestamps, full room lifecycle management, and a recall payload contract that keeps benchmark harnesses honest. Retrieval behavior is unchanged from 0.17.0 (revalidated at the published config: recall@5 non-abs 0.9457, identical per-question rankings).

### Added (release highlights)

- **Ingest date anchors: `uteke remember --timestamp` / `import` timestamps (#1232, #1238)** - attach an explicit timestamp at write time (CLI flag + batch import field) so time-travel recall (`at`), temporal boosts, and audit chains no longer depend on ingest order. The `LMEVAL_DATE_ANCHOR` env is benchmark-harness-only and never affects the binary.
- **Room lifecycle management (#1202/#1203)** - `POST /room/rename|/room/update|/room/memory/move`, CLI `uteke room rename|update|move-memory`, MCP `uteke_room_rename|uteke_room_update|uteke_room_memory_move`; schema v19 adds additive `rooms.description` (backward-compatible exports); `Uteke::rename_room` rewrites registry + all room references in ONE transaction. Plus `uteke update <id>` for in-place memory edits.
- **Recall payload conformance tests (#1233, #1239)** - contract tests pinning that recall responses carry the FULL payload (no hit-count stubs) across CLI/HTTP/MCP.

### Added

- **Benchmarks directory restructure** — `benchmarks/` is now the single source of truth: `benchmarks/README.md` (index, policies, reproduction), `internal/` (uteke bench, re-verified on v0.17.0), `longmemeval/` (harness + committed canonical raw artifacts under `results/` + corrected baselines), `locomo/` (planned external benchmark #2). The old `benchmarks/RESULTS.md` stub (stale pre-embedding figures) is removed — real numbers live in `internal/RESULTS.md` and `docs/benchmarks.md`.

### Fixed

- **Default recall `min_score` lowered 0.3 → 0.0 (#1223)** — since the fusion strategy (weighted RRF) became the recall default in 0.16.0, returned scores are rank-based (RRF contribution plus salience/recency boosts, typically ~0.0-0.2) rather than cosine similarity, so the CLI default threshold of 0.3 (a cosine-era value; HTTP/MCP already default 0.0) silently filtered out almost every result — measured on embeddinggemma-q4: all 20 paraphrase probes scored 0.169-0.186 rank-1 while a legacy-distribution 0.3 default expects ~0.5+, making default `uteke recall` return empty. Thresholds remain opt-in via `[recall] min_score`, `--min`, `--strict` (0.5), or HTTP `min_score`; docs now state the score scale per strategy.
- **LongMemEval baseline mislabel** — RESULTS.md previously attributed the 0.854/0.885 (2026-08-13) full-500 baseline to "v0.15.0 hybrid"; those figures are the **vector-only** run (hybrid was validated at 50 questions only). Corrected, with both delta bases stated (+8.9pp full-500, +9.2pp 470-non-abstention).
- **Full-dataset aggregates** — RESULTS.md now labels all three bases explicitly: Overall (470 non-abstention), Abstention (30), and Overall (full 500 = 0.982 recall_any@5 / 0.880 strict recall_all@5); no questions silently dropped from the aggregate rows.
- Removed stale run logs and an outdated metrics snapshot from git tracking (values superseded by recomputation from committed raw artifacts).

- **Room rename, room update, and memory room-move (#1202)** — rooms now have sanctioned lifecycle ops matching the namespace family: `Uteke::rename_room(old, new)` rewrites the registry row and every `room_memories`/`room_documents` reference in ONE transaction (FK-safe insert→repoint→delete order; no `ON UPDATE CASCADE` needed), preserving title/description/namespace; `Uteke::update_room(id, title?, description?)` edits room metadata (schema v19 adds the additive `rooms.description` column; structural export/import carry it and stay backward-compatible with 5-column exports); `Uteke::move_memory_to_room(id, from, to)` moves a memory between rooms preserving the link's `author`/`role`/`joined_at` provenance (`Ok(0)` when not a member of `from`). Surfaces: HTTP `POST /room/rename|/room/update|/room/memory/move` (404 on missing room/link), CLI `uteke room rename|update|move-memory`, MCP `uteke_room_rename|uteke_room_update|uteke_room_memory_move`.
- **`uteke update <id>` CLI** — in-place memory edit (content/tags/importance/pinned/type), closing the CLI surface gap: HTTP `PUT /memory` and MCP `uteke_update` already existed (#1202 item 5).

### Contributors

- [@KazamiHazaki](https://github.com/KazamiHazaki) — binary install ORT lib fixes (#1221)
- [@dependabot](https://github.com/apps/dependabot) — dependency updates (dirs, tokenizers, toml, usearch)

## [0.17.0] — 2026-09-06

Minor release. Theme: **inspectable, trustworthy memory** — explain recall on
every surface, auditable conflict resolution with a measurable payoff, honest
graphs, pagination metadata, and a dual-engine vector layer.

### Added

- **Contradiction benchmark segment (#1172, phase 3)** — `benchmarks/longmemeval/contradiction_segment.py`: 40-topic active-store segment measuring conflict-resolution quality end-to-end. Baseline (both facts active) vs resolved (superseded): fusion winner@1 0.850 → 1.000, stale@5 1.000 → 0.000. Published in `benchmarks/longmemeval/RESULTS.md`. Also adds `uteke supersede <old> <new> [--reason]` — CLI surface parity for supersession (previously MCP/HTTP only).

- **`/list` pagination metadata (#1188)** — `POST /list` accepts `"include_meta": true` to respond with an envelope `{memories, total, has_more, next_offset}` (`next_offset` is `null` on the last page) so clients no longer blind-paginate with 100-row guesses. The default response is unchanged (bare array) — existing clients are untouched; `include_meta` is ignored in `at` (point-in-time) mode, which stays a bare array.

- **Explain recall (#1160)** — `explain` mode on every recall surface shows WHY each memory ranked where it did: vector similarity and rank, FTS rank, RRF score with per-channel fusion contributions, and jaccard/salience/recency/graph boost deltas. Surfaces: `uteke recall "…" --explain` (human-readable, combine with `--json` for machine output), `POST /recall` with `"explain": true` (memory-only — combined with `search_type`/`at`/`before`/`after` returns 400), and the `explain` flag on the MCP `uteke_recall` tool. The explanation path replays the active strategy's exact pipeline (same channel depths, RRF constants, and boost order) while bypassing the recall cache, so the explanation always matches the returned results; fts5 explanation works without an embedder, other strategies embed the query once (~50 ms, same as a cold recall).

- **Contradiction resolution ledger + undo (#1172, phase 2)** — supersessions are now a first-class, auditable ledger instead of a side effect: `Uteke::contradiction_resolutions(namespace, limit)` lists superseded-but-not-restored memories (winner, reason, timestamp via the deprecation row), `Uteke::undo_supersession(id)` restores a retired memory, removes the supersession edge pair, and records a `supersession_undone` event on both sides (only memories carrying a live `superseded_by` edge can be undone — the undo is itself auditable). Ledger membership is edge-driven (deprecated row + `superseded_by` edge), the same predicate undo resolves against, and re-superseding an already-deprecated memory refreshes the stored reason/timestamp so the ledger always names the current winner. Surfaces: `GET /contradictions?namespace=&limit=`, `POST /contradictions/undo` (`{id}`; 404 when nothing to undo), `uteke contradictions list|undo`, and MCP `uteke_contradictions` / `uteke_contradictions_undo`. Fixed in the process: the no-namespace ledger query bound its limit parameter to a nonexistent placeholder (`?2`) and failed at runtime — caught by the new MCP roundtrip test.

- **Provenance data model (#1172, phase 1)** — schema v18 (additive): `memories.source_hash` records the SHA-256 of content at write time (tamper evidence — audits recompute it against live content), and `timeline_events.actor`/`evidence_json` record who performed an event and what evidence supports it. New `Uteke::provenance(id)` returns the full report (provenance fields, trust tier, hash comparison, event chain) — exposed as `GET /provenance?id=`, `uteke provenance <id>`, and the `uteke_provenance` MCP tool.

### Fixed

- **Graph data returned stale nodes (#1189)** — `GET /graph` without a namespace returned every `graph_nodes` row raw, including nodes whose parent memory had been forgotten or deprecated; with soft-delete the store accumulated stale nodes on every conflict resolution. Memory-linked nodes are now filtered by liveness (memory exists and `deprecated = 0`) in every `graph_data` path, edges touching removed nodes are dropped, and `stats` counts the filtered graph.
- **Memory graph nodes labeled with raw UUIDs (#1187)** — `ensure_node_for_memory` now labels new memory nodes with a readable content preview (first 60 chars of the memory) instead of the raw memory UUID, and upgrades legacy UUID-labeled rows in place on next access. Entity nodes are unaffected.

- **Namespace management API (#1181)** — namespaces are a derived view, now with sanctioned ops: `PUT /memory` accepts `namespace` (move a memory — plain column update, no re-embed), `POST /namespaces/rename` (`{from, to}`; existing target = merge, returns `{from, to, moved, target_existed}`), and `POST /namespaces/delete` with an explicit strategy for its memories: `refuse` (default — 409 while any memory references the name), `merge` (move all memories to `target`, the name vanishes), or `deprecate` (soft-delete — restorable via promote, never hard-deleted). `GET /namespaces?with_counts=true` now adds `active`/`deprecated` breakdown fields (`count` stays the total). CLI parity: `uteke namespace move|rename|delete` (delete requires `--confirm`). MCP parity: `uteke_namespace_rename`, `uteke_namespace_delete`, and `namespace` field on `uteke_update`.

### Fixed

- **`POST /graph/edge` always returned 500 for valid memory IDs (#1180)** — the handler validated `source`/`target` as memory IDs but inserted them directly into `graph_edges`, whose foreign keys point at `graph_nodes(id)`. Memory IDs are now resolved to their linked graph node (or a node is ensured automatically) before insertion. `DELETE /graph/edge` accepts memory IDs or graph node IDs the same way, and its documented query params are corrected to `?source=...&target=...`. `POST /graph/edge` now responds with `{ok, source_node, target_node}` so clients can track the created nodes.

## [0.16.0] — 2026-08-28

Minor release. One theme: retrieval quality that ships by default.

The new `fusion` strategy — weighted Reciprocal Rank Fusion of the vector and hybrid rankings — is now the default everywhere: CLI, HTTP API, and MCP. Vector and hybrid fail on different questions; fusing both captures each side's wins. Zero config needed.

### Added

- **`fusion` recall strategy (#1123)** — runs vector and hybrid rankings and RRF-fuses them (k=60, weights tuned on LongMemEval fast50 actual x86 rankings). LongMemEval fast50: R@5 0.98 vs 0.9267 hybrid, R@10 1.0. Available on every surface: `--strategy fusion`, HTTP `strategy: "fusion"`, MCP `strategy: "fusion"`.

### Changed

- **Default recall strategy: `hybrid` → `fusion` (#1123)** — applies ONLY when no strategy is specified (CLI flag, HTTP field, MCP param, or `default_strategy` config). Existing configs with an explicit `default_strategy` are untouched.

### Validated

- **Full-release validation: pure-default 500Q LongMemEval run (2026-08-29)** — zero-config `--strategy default` on the complete validation set: **R@5 0.946 / R@10 0.977** on 470 non-abstention questions (**+9.2 pts** R@5 vs 0.15.0 hybrid baseline 0.854). Binary built from the exact release SHA; aggregate results in `benchmarks/longmemeval/RESULTS.md`, raw per-question results on the benchmark Modal volume for independent verification.
- **Public benchmark page + comparison chart (#1141)** — `docs/benchmarks.md` now publishes the dual-metric view from the same run: recall_any@5 **98.2%** (the metric competitor benchmarks publish) alongside the stricter recall_all family (recall_all@10 95.4%, strict recall_all@5 88.0% with mathematical ceiling 99.4%, coverage@5 94.3%). No other system in the comparison publicly reports the strict family.

## [0.15.0] — 2026-08-19

Minor release. The theme: memory you can trust across surfaces, and a store you can move.

New memories now get UUIDv7 IDs — time-ordered at the front, so indexes and timelines sort naturally instead of jumping around. Existing v4 IDs keep working untouched.

### Added

- **Supersession workflow (#1069)** — mark a stale decision as superseded by a newer one. Recall flags superseded entries so agents stop acting on outdated decisions.
- **Structural export (#1068)** — full-store round-trip: rooms, graph, edges, documents, and timeline export to a single file and import back without loss.
- **MCP `uteke_get` + `uteke_update` (#1067)** — read and edit a single memory by ID, with short-ID resolution on every ID-taking tool.
- **Richer MCP outputs (#1066)** — `uteke_stats` includes tier and namespace breakdowns, `uteke_doc_search` returns scores, room results carry room IDs.

### Fixed

- **`uteke_dream` no longer destructive by default (#1065)** — runs as dry-run first; destructive passes require explicit scope or confirmation.
- **`/export` keeps namespace attribution (#1064)** — exported rows no longer lose which namespace they came from, and the deprecated-row delta is documented.
- **Recall cache score parity (#1063)** — a cache hit used to skip salience and recency boosts, so the same query scored differently cold vs warm. Both paths now score identically.
- **`search_content(None)` no longer collapses to the default namespace (#1062)** — keyword search without an explicit namespace now searches across namespaces as expected.
- **Soft-forgotten memories stay hidden (#1061)** — they were leaking into list, search, and doctor counts.

### Changed

- **UUIDv4 → UUIDv7 for new IDs (#1060)** — time-sortable IDs. Existing v4 IDs are fully compatible; nothing migrates, nothing breaks.

## [0.14.3] — 2026-08-15

Patch release: recall `strategy` now behaves the same everywhere. The CLI got the fix in #900; the HTTP API and MCP server never got the wiring, so the same request quietly returned different results depending on which surface you asked.

### Fixed

- **HTTP recall strategy: default is hybrid, not legacy vector (#1034)** — A request without `strategy` silently fell back to the legacy vector path, and `strategy: "bogus"` returned 200 OK with vector results behind it. Strategy is now resolved once per request (request > `[recall] default_strategy` from uteke.toml > hybrid) and invalid values return HTTP 400 on every path — bare recall, unified search, and v1. The eager legacy recall that ran before strategy resolution is gone, which also removes a wasted query on every memory recall.
- **MCP `uteke_recall` exposes `strategy` (#1035)** — The tool schema didn't list a `strategy` parameter, silently hardcoded vector, and ignored invalid values. The schema now documents `vector | fts5 | hybrid | graph`, the default resolves to hybrid, and invalid values return a loud JSON-RPC error instead of a quiet vector search.
- **Server honors `[recall] default_strategy`** — The HTTP server now reads the config key the CLI has documented all along. A typo'd value is caught at startup with a warning and falls back to hybrid, so one bad config line can't 400 every request with a message blaming the request.
- **Memory recall with entity/category filters** now routes through the hybrid engine with the same 3× over-fetch post-filter the unified path uses, instead of a vector-only path that could miss FTS5 matches.

### Verified

Empirically, against a scratch store with a release build: HTTP matrix 10/10 (default hybrid, all four strategies, 400 on invalid across all three paths, config override, startup sanitization), MCP harness 8/8 (schema, defaults, loud errors, engine parity default == hybrid on warm cache). Workspace suite 538/538.

Known issues filed during this work: #1036 (export drops namespace), #1037 (recall cache-hit skips salience/recency boosts).

## [0.14.2] — 2026-08-14

Patch release to restore the uteke-cli crates.io publish. The CLI crate embedded asset files from outside its package root, which `cargo publish` cannot bundle, so every publish attempt since June failed silently while the release workflow reported success. The crate was stuck at 0.4.3 on crates.io while the repo shipped 0.14.x.

### Fixed

- `uteke-cli` publishes again: the memory-skill and provider templates now live inside `crates/uteke-cli/assets/` and ship inside the `.crate` archive
- The release workflow now verifies every crate reports the tagged version on crates.io and fails the job if a publish step was silently skipped

### Note for `cargo install` users

If you installed `uteke-cli` before this release, you have a build from June. Run `cargo install uteke-cli --version 0.14.2` to get the current CLI.

## [0.14.1] — 2026-08-14

Patch release: two chunker bug fixes found by mutation testing, plus test-suite hardening. No API or behavior changes beyond the fixes.

### Fixed

- **Markdown heading duplicated in oversized sections** — When a markdown section exceeded `max_chunk_chars`, its heading appeared twice in the first sub-chunk: once from `split_by_headings`, then again from the sub-chunking loop. Every oversized markdown document was quietly producing corrupted chunk content, which flows directly into embedding input and degrades retrieval quality. The dead re-prepend path is removed entirely (#1024).

- **Infinite loop on multi-byte text with small chunk sizes** — The zero-progress guard in `split_long_text` advanced by raw byte offsets that could land inside multi-byte UTF-8 characters (CJK, emoji), flooring back to the start position forever. `chunk_markdown("日本語", 2)` would hang. The guard now advances to the next valid character boundary (#1024).

### Changed

- **cargo-mutants configuration moved to `.cargo/mutants.toml`** — The previous config at `crates/uteke-core/mutants.toml` used the key `exclude_files`, which is not a valid field in cargo-mutants v27 and was silently never applied. Migration to `.cargo/mutants.toml` (the location cargo-mutants actually reads) with the correct v27 schema (`exclude_globs`, `exclude_re` as arrays) and workspace-root-relative glob paths. This release is the first where mutant exclusions actually work.

- **Chunker test suite grew from 20 to 60 tests** — Mutation score improved from 50% to 97% (149/164 mutants caught, 0 missed non-equivalent). 3 proven-equivalent mutants are excluded with documented reasoning.

## [0.14.0] — 2026-08-14

Minor release: hybrid recall as default strategy, scene-segmented extraction, memory tools guide, lifecycle introspection, and source provenance. One behavior change (recall default).

### ⚠️ Behavior Change

- **Hybrid (RRF) is now the default recall strategy (#1005)** — Previously defaulted to vector-only. Hybrid combines vector similarity with FTS5 keyword matching via Reciprocal Rank Fusion, improving recall@5 from 85.4% to 98.0% on the internal benchmark. No action needed — existing setups automatically benefit. To revert to vector-only, set `strategy = "vector"` in `[recall]`.

### Added

- **Scene-segmented LLM extraction with priority scoring (#1009)** — When using `--extract` with an LLM, facts are now grouped by topic (scene) and assigned a priority score (0.0–1.0). Each fact gets a `scene:<topic>` tag for filtering, a semantic type (`decision`, `fact`, `preference`), and an importance value reflecting its priority. Offline extraction is unaffected. Backward compatible — flat string arrays from older models still parse correctly.

- **List deprecated memories endpoint (#1007)** — `GET /lifecycle/deprecated` returns deprecated memories with TTL metadata (deprecated date, expiry date, remaining days). Useful for auditing what's slated for pruning before it's gone.

- **Memory tools guide endpoint (#1010)** — `GET /guide` returns an agent-facing reference document covering all available memory operations. Designed for system-prompt injection — agents can discover capabilities without hardcoded instructions.

- **Source provenance for extracted memories (#1012, #1013)** — Memories created via `--extract` now automatically record their source file path and extraction timestamp. CLI and server paths both covered.

### Fixed

- **Cross-compilation fails for Android/iOS targets (#1014)** — `ORT_LIB_NAME` environment variable was not cfg'd for mobile targets, breaking `cargo build --target aarch64-linux-android` and `aarch64-apple-ios`. Fixed with conditional compilation flags.

- **Update check wastes API calls in batch mode (#1006)** — The startup update check ran even during `--batch-dir` imports, adding latency to batch operations. Now skipped when `--batch-dir` is active.

- **Embedding text not pre-truncated before API call (#1002)** — Long content strings were sent to the embedding API untruncated, causing rejections from providers with token limits. Text is now pre-truncated to the configured `max_chunk_tokens`.

### Contributors

- [@ajianaz](https://github.com/ajianaz)

---

## [0.13.2] — 2026-08-11

Patch release with update notifications, a startup crash fix, and benchmark accuracy improvements. No breaking changes.

### Added

- **Update check across all surfaces (#990)** — Uteke now checks GitHub for newer releases on startup (CLI, MCP, HTTP). Uses a 302 redirect as primary source (no API rate limit), REST API as fallback, with a 24-hour cache (`~/.config/uteke/update-cache.json`). MCP server runs the check in a detached background thread to avoid blocking JSON-RPC.

### Fixed

- **NULL embedding rows crash vector index build on startup (#992, #993)** — `load_all()` returned rows with NULL embedding blobs, which `row_to_memory()` silently converted to `vec![]`. When these reached `index.build()`, the dimension validator rejected them (0 ≠ 768), crashing the server on startup and blocking `repair_index`. Fixed with a SQL filter (`WHERE embedding IS NOT NULL`) plus defense-in-depth guards at call sites.

- **Update check redirect parser fails on absolute URLs (#994)** — GitHub 302 redirects return absolute URLs (`https://github.com/.../v0.13.1`), not relative paths. The previous `strip_prefix('/codecoradev/...')` always failed on absolute URLs, falling through to a fallback that required a `v` prefix. Fixed with `find()` to locate the tag marker anywhere in the URL. Also fixed a UTF-8 safety issue: byte-indexed slicing replaced with `split_once()`.

- **LongMemEval benchmark false negatives from CLI score threshold (#995, #996)** — The benchmark harness called `uteke recall` without `--min`, inheriting the CLI default threshold of 0.3. Relevant evidence sessions scoring 0.30–0.40 were silently filtered, causing 8/500 false negatives in the Oracle subset. Fixed by passing `--min 0.0` to evaluate raw ranking quality. Also documented the threshold chain inconsistency: CLI defaults to 0.3 (UX), HTTP API and MCP default to 0.0.

### Changed

- **Branding refresh (#991)** — Tagline updated to "One memory. Every agent. Zero cloud." Install URL changed to `codecora.dev/uteke/install`. MCP compatibility (Claude, Cursor, Copilot) now mentioned in subtitle.

### Contributors

- [@ajianaz](https://github.com/ajianaz)

---

## [0.13.1] — 2026-08-10

Patch release focused on security hardening, data integrity, and query performance. No breaking changes. 13 commits across 32 files.

### Fixed

#### Security
- **Command injection via execSync in Hermes plugin (#973, #969)** — URL parameter was passed unsanitized to a shell command. Now goes through proper argument escaping.
- **install.ps1 checksum mismatch does not stop installation (#980)** — Corrupted or tampered binaries were installed silently. The installer now aborts on checksum failure.

#### Data Integrity
- **aging_cleanup missing pinned filter → data loss (#974)** — Pinned memories could be hard-deleted during aging. Added `WHERE pinned = 0` guard.
- **FTS5 search reads rank from wrong column index (#975)** — `rank` was read from the column position of `importance`, producing wrong relevance ordering.
- **Pinned memory importance always 0.0 in recompute formula (#976)** — The salience multiplier for pinned memories was zeroed out. Recompute now applies the correct weight.
- **update() and update_fields() lack transaction for memory + tags dual-write (#977)** — A crash between the memory write and the tag write left inconsistent state. Both are now in a single transaction.

#### Crash Prevention
- **UTF-8 panic: string slicing at fixed byte offsets in 8+ locations (#978, #969)** — `&str[..N]` panicked on multi-byte characters. Replaced with `safe_truncate()` which checks `is_char_boundary()`. Zero unsafe blocks remain in the codebase.
- **VectorIndex::build() infers dimensions from first item without validation (#979)** — A single malformed vector silently corrupted the index. Now validates dimension count against the configured value.
- **Chunker infinite loop on truncated UTF-8 at boundary (#969)** — Chunk boundaries landing inside a multi-byte character caused the loop to never advance.
- **CLI JSON construction via format! in 6 locations (#981, #984)** — Manual string concatenation risked injection and encoding errors. Replaced with `serde_json::to_string()`.
- **Windows vector.rs cross-process race condition (#982, #984)** — `exists()` + `write()` had a TOCTOU window. Now uses `OpenOptions::new().create(true).write(true).truncate(false)`.
- **Vector dimension growth overflow on large stores (#970)** — Dimension arithmetic could overflow `usize` on very large indices. Switched to `saturating_add`.

#### Concurrency & Stability
- **consolidate.rs holds write lock for entire loop (#986)** — `index.write()` was inside the loop body. Hoisted outside; `index.save()` runs once after.
- **Server backpressure via busy-spin AtomicUsize (#986)** — Replaced spin-loop thread limiter with a Condvar-based semaphore for proper wakeup/sleep semantics.
- **Vector persist path corruption on Windows (#985)** — Path join produced invalid separators on some Windows locales.

### Changed
- **Route matching now case-sensitive (#970)** — Previously `/Rooms/x` and `/rooms/x` were treated as the same route, leaking data across namespaces.
- **Namespace filter bypass in recall (#970)** — Recall could return memories from other namespaces when the filter was set to `None`. Now defaults to the current namespace.
- **Thread cap for batch operations (#985)** — Edge insertion and re-embed loops now cap concurrent operations to avoid exhausting the connection pool.

### Performance
- **N+1 query elimination across recall, graph BFS, rooms, and edge insertion (#987)** — Three new batch methods: `get_by_ids()` (chunked in batches of 900 to stay under SQLite's 999 host parameter limit), `touch_access_batch()`, and prepared-statement reuse in `add_memory_edges_batch()`. Recall now does 1 query instead of N, hybrid search does 1 query per pass instead of N, graph BFS batches per level, and edge insertion prepares once per transaction.
- **Dead code cleanup (#971)** — Four unused `pub fn` marked `#[deprecated]`.

### Infrastructure
- **CLA check workflow (#966, #967)** — Automated CLA verification on PRs, with skip for already-signed contributors.
- **README image cleanup (#965, #968)** — Removed dead PNG and HTML assets unreferenced after the docs restructure.

### Contributors
- [@ajianaz](https://github.com/ajianaz) — all fixes, performance work, and infrastructure

## [0.13.0] — 2026-08-08

Major release: safe memory lifecycle, offline extraction, persistent embedding cache, repair tooling, and 20+ bug fixes across recall, import, and HTTP API.

### Added

#### Safe Memory Lifecycle
- **Safe memory lifecycle (#928–#935, #937)** — Memories transition through a reviewable soft-delete state before any hard deletion. The flow: `ACTIVE → DEPRECATED (hidden, restorable, 30-day TTL) → PRUNED`. Hard delete is confined to exactly two controlled paths: `prune()` (expired TTL) and `forget()` (only when `soft_delete_only = false`). Everything else redirects to soft-delete by default.
- **`LifecycleConfig` (#928)** — 11 configurable fields governing deprecation age thresholds, per-cycle percentage cap (default 1%), TTL, and auto-cycle scheduling. Conservative defaults out of the box.
- **CLI lifecycle commands (#935)** — `uteke lifecycle status`, `uteke lifecycle cycle`, `uteke lifecycle promote <id>`, `uteke lifecycle restore <id>`. All support `--json` output.
- **HTTP API lifecycle endpoints (#935)** — `GET /lifecycle/status`, `POST /lifecycle/cycle`, `POST /lifecycle/promote`.
- **Memory Lifecycle docs page (#937)** — New `/memory-lifecycle` page with best practices, migration notes, and configuration reference.

#### Extraction & Onboarding
- **Offline rule-based extractor as default (#890)** — New extraction mode that works without an LLM. Handles version splits, header-only facts, and parenthetical qualifiers. No API key required for basic knowledge capture.
- **Onboarding wizard improvements (#889)** — Extraction config step, memory test step, and rooms intro added to `uteke init` flow.

#### Performance & Repair
- **Persistent embedding cache (#896)** — Embedding results cached to disk. Repeated `remember()` calls with identical content skip ONNX inference entirely. Lazy ONNX load: model only loads on first embedding, not on startup.
- **`repair --reembed` (#919)** — Regenerates missing or corrupted embeddings. Scans for memories with null/empty vectors and re-embeds them in batches.
- **`repair --rebuild` (#901)** — Rebuilds the usearch index from scratch when corruption is detected. Graceful fallback: corrupt index no longer crashes the server.

#### CLI & UX
- **CLI `context` subcommand (#908)** — Inspect what Uteke knows about a given query without running a full recall. Includes strict strategy validation.
- **Startup update notification (#917)** — Checks for new releases once per 24h (cached). Non-intrusive: prints a one-line notice if an update is available.

### Changed
- **All delete paths now respect `soft_delete_only` (#930–#932)** — `aging_cleanup()`, `consolidate()`, `delete()`, `bulk_delete()`, `forget()`, and `bulk_forget_*()` all redirect to `deprecate()` when `soft_delete_only = true` (the default). No automated process can hard-delete a memory.
- **Server auto-aging thread → auto-lifecycle thread (#934)** — Background maintenance thread now runs the full 2-phase lifecycle cycle (deprecate + prune) instead of just aging cleanup.
- **Dynamic per-cycle cap (#933)** — Each cycle deprecates at most `max_deprecate_percent` (default 1%) of active memories, clamped to `[1, 50]`. Prevents sudden data loss on large stores.
- **Linux release builds pinned to ubuntu-22.04** — Ensures GLIBC backward compatibility for older Linux distributions.

### Fixed

#### Recall & Search
- **`recall_semantic` returns zero results for small rooms (#894)** — Room search in large stores with small rooms returned empty results. Now falls back to exhaustive search when bounded search yields insufficient coverage.
- **Recall strategy flag ignored in unified search (#900)** — `--strategy` flag was silently overridden. Now properly routes through the correct search path.
- **HTTP temporal filters, limit cap, empty query guard (#902, #903, #907)** — Date-range filters now work correctly. Result limit capped to prevent memory exhaustion. Empty query strings no longer cause 500 errors.
- **Aging count discrepancy across namespaces (#905)** — `count_active()` counted deprecated memories in some namespaces. Fixed with `--dry-run` flag to preview changes.

#### Import & Embedding
- **Import JSON array/object support (#904)** — Previously only JSONL was accepted. Now handles JSON arrays, single objects, and validates minimum required fields.
- **Import JSONL fallback strategy (#940)** — Robust parsing with line-by-line recovery. Malformed lines are skipped with warnings instead of aborting the entire import.
- **Embedder lock scope (#920)** — Lock was held too long during re-embed loops, blocking concurrent reads. Moved outside the loop.
- **ONNX auto-detect Python site-packages** — Resolves ORT shared library from Python virtualenvs automatically. No manual `ORT_LIB_PATH` needed for pip installs.

#### Lifecycle & Safety
- **Bounded lock timeout + forget error propagation (#922, #926, #927)** — Lock contention no longer hangs indefinitely. `forget()` on non-existent IDs now returns an error instead of silently succeeding.
- **Migration: `deprecate_reason` column** — Added via `column_exists()` pattern. No schema version bump. Existing databases upgrade transparently.
- **Offline extraction edge cases (#895)** — Version splits, header-only facts, and parenthetical qualifiers now parsed correctly.

#### Comparison Docs
- **Competitor comparison validated against source repos (#924)** — All 8 competitors verified against their actual README/BENCHMARKS/Cargo.toml. Corrected mismatched claims and stale versions.

### Contributors
- [@ajianaz](https://github.com/ajianaz) — lifecycle system, offline extractor, embedding cache, repair tooling, recall/import fixes, comparison validation

## [0.12.0] — 2026-08-05

### Fixed
- **`merge_from_file` skips 5 config sections (#856)** — Config merge now includes `[embed_fallback]`, `[extraction]`, `[recall]` weights (`salience_weight`, `recency_weight`), `[server]` advanced fields, and `[limits]` advanced fields. Previously these sections were silently ignored when loading from `uteke.toml`.
- **`doc_upsert` double-deletes chunks — usearch index orphaned entries (#857)** — Chunk capture now happens *before* `upsert_document` via new `get_chunk_ids_for_documents()` method. Previously the flow deleted chunks after upsert (which re-creates them), causing orphaned entries in the usearch vector index — leading to index bloat and stale results.
- **`delete_document` leaves dangling `room_documents` references (#858)** — Document deletion now cleans up the `room_documents` junction table via `DELETE FROM room_documents WHERE doc_slug = ?1`. Previously junction rows were orphaned since there's no foreign key constraint on the junction table.
- **Default config template only includes 5 of 12 sections (#862)** — `write_default_config()` now emits `[embed_fallback]`, `[extraction]`, `salience_weight`/`recency_weight` in `[recall]`, and other previously missing sections. Users running `uteke init` now get a complete reference template.
- **Misleading MCP tool name `uteke_room_document` (#861)** — Renamed to `uteke_room_summary_document` for clarity (it generates a summary document, not a CRUD operation). Old name kept as backward-compatible alias — no breaking change for existing MCP clients.

### Added
- **MCP + CLI room-document junction tools (#859)** — The HTTP API had 4 junction endpoints (`/room/add-document`, `/room/remove-document`, `/room/list-documents`, `/doc/list-rooms`) but these were not exposed via MCP or CLI. Added 4 new MCP tools (`uteke_room_add_document`, `uteke_room_remove_document`, `uteke_room_list_documents`, `uteke_doc_list_rooms`) and 4 CLI subcommands (`room add-document`, `room remove-document`, `room list-documents`, `room list-rooms`). MCP and CLI clients can now manage room↔document links without HTTP.
- **Windows PowerShell installer (#779)** — Added `install.ps1` for native Windows installation via PowerShell. Mirrors the bash installer (`install.sh`) — auto-detects latest release, downloads binary, adds to PATH.

### Changed
- **FTS5 documents index now includes content body (#860)** — The `documents_fts` virtual table previously indexed only `title` and `slug` columns. Now also indexes `content`, enabling full-text search across document bodies. Schema migration auto-detects old FTS tables (missing `content` column via `pragma_table_info`) and recreates with full indexing + backfill. Fresh databases get 3-column FTS5 from initial schema.

### Contributors
- [@ajianaz](https://github.com/ajianaz) — all fixes, features, and FTS5 migration
- [@KazamiHazaki](https://github.com/KazamiHazaki) — Windows PowerShell installer (#779)
- [@dependabot](https://github.com/apps/dependabot) — dependency updates (toml, clap, clap_complete, serde)

## [0.11.0] — 2026-08-03

### Fixed
- **`POST /doc/move` silent data loss on unknown fields (#833)** — Added `#[serde(deny_unknown_fields)]` to `DocMoveRequest`. Consumers sending wrong field names (e.g. `parent_slug` instead of `new_parent`) now get HTTP 400 instead of doc being moved to root with no error.
- **`doc_move()` UUID fallback for parent resolution (#833)** — `doc_move()` now tries slug lookup first, then UUID lookup for `new_parent`. Consistent with source doc resolution and `doc_delete()` behavior.
- **DB error propagation in doc_move (#833)** — Replaced `.unwrap_or(None)` with proper `?` + `match` pattern. Transient DB errors now propagate correctly instead of being silently swallowed.
- **Recall score reports RRF rank instead of similarity (#831)** — `recall_unified_all` now reports cosine similarity scores instead of rank-derived RRF values when results appear in only one store.
- **MCP/CLI store mismatch — hardcoded `~/.uteke` paths (#830)** — Four call sites hardcoded the old data directory. `uteke-mcp` opened a separate store from the CLI/server. All paths now resolve through `uteke_home()`.
- **`POST /consolidate` rejects string threshold (#826)** — Added `flex_f32` deserializer accepting both numeric and string JSON values for `threshold` parameter. Fixes MCP layers that stringify all parameters.

### Added
- **API route drift guard test (#829)** — Source-backed test extracts handler paths from `handlers.rs` and asserts every handler route is registered in the API registry. 46 handler paths, 57 registered paths, 0 missing.
- **Missing doc endpoints in API reference (#827)** — Registered `/doc/list`, `/doc/search`, `/doc/update` in the docgen registry. Auto-generated `api-reference.md` now covers all document endpoints.

### Changed
- **Open-source governance docs (#834)** — Added `CODE_OF_CONDUCT.md`, rewrote `CONTRIBUTING.md` (solo maintainer context, branch naming convention, test requirements), upgraded PR template (What/Why/How/Testing), replaced `.md` issue templates with YAML forms, added `pr-checks.yml` CI workflow.
- **API reference updated** — 3 new document endpoints documented.

### Contributors
- [@ajianaz](https://github.com/ajianaz) — doc_move fixes, recall score fix, API docs, governance docs
- [@themiguelamador](https://github.com/themiguelamador) — store path resolution via `uteke_home()`, recall similarity reporting (#830, #831)
- [@tomatotomata](https://github.com/tomatotomata) — API route drift guard test (#829)

## [0.10.3] — 2026-08-01

### Fixed
- **ORT init AVX2 early-return skips system fallback (#820)** — `resolve_ort_lib()` no longer returns `Err` when AVX2 library is found but fails to load. Falls through to standard/SSE4.2 system paths with a warning.
- **Misleading "CPU may lack SIMD" error message (#821)** — Error now accurately states "Set ORT_LIB_PATH" or "use the 'legacy' feature" instead of blaming CPU SIMD support.
- **ONNX init retried on every request after failure (#822)** — Embedder init errors are now cached: ONNX failures cached permanently, network backend failures (OpenAI/Ollama) auto-retry after 60s TTL.

### Dependencies
- Bump `thiserror` 2.0.18 → 2.0.19
- Bump `serde_json` 1.0.150 → 1.0.151
- Bump `clap` 4.6.1 → 4.6.4
- Bump `which` 7.0.3 → 8.0.5
- Bump `uuid` 1.23 → 1.24
- Bump `actions/cache` 4 → 6

## [0.10.2] — 2026-07-28

### Fixed
- **SIGILL on CPUs without AVX2 (#709)** — Runtime CPU feature detection now dynamically selects between AVX2 and SSE4.2 ONNX Runtime shared libraries. CI builds a legacy SSE4.2-only ORT sidecar for both Linux and Windows. Use the `*-legacy*` release bundles on older CPUs (e.g., Intel Celeron J4125/N4020).
- **`POST /room/remember` returned 500 for invalid memory types (#789)** — Validation errors now correctly return HTTP 400 instead of 500.
- **Room operations counted deprecated memories (#784)** — `room_stats()`, `recall_room()`, and `get_room_memory_ids()` now filter `deprecated = 0`. Previously caused 76% stat inflation (620 vs 148 active).
- **`POST /room/recall` required query parameter (#785)** — `query` is now `Option<String>` with `#[serde(default)]`. Empty/missing query falls back to chronological recall instead of returning 400.
- **`DELETE /forget` rejected short ID prefixes (#794)** — `list` and `room_recall` display 8-char ID prefixes, but `forget` required full UUIDs. Now resolves short prefixes via SQL `LIKE` with ambiguous-match detection (400 if >1 match).

### Changed
- **ORT loading switched from `download-binaries` to `load-dynamic`** — ORT shared library is now loaded at runtime via `dlopen`/`LoadLibrary` instead of being statically linked. Release bundles now include the ORT `.so`/`.dylib`/`.dll` as sidecar files.

### Added
- **Auto-generated API reference docs (#786)** — New `crates/docgen` binary reads route registry + `schemars::JsonSchema` derives to generate `docs/api-reference.md`. CI `docs-check` job fails if docs are stale. Feature-gated behind `docgen` flag — zero runtime overhead.

### Security
- **Bump quinn-proto 0.11.14 → 0.11.15 (GHSA-4w2j-m93h-cj5j)** — Dependency patch for HTTP/3 stream injection vulnerability.

### Docs
- **Hermes integration docs updated** — Fixed incorrect `room_remember` example (was using `remember` with `room_id` which is not supported by `/remember` endpoint). Added `room_document` action. Added "Valid Memory Types" section. Added "HTTP API Notes" section documenting POST-with-body pattern and known issues (#784, #785, #786).

## [0.10.1] — 2026-07-24

### Changed
- **Default data directory migrated from `~/.uteke` to `~/.codecora/uteke` (#773, #778)** — First launch auto-migrates existing data via atomic `rename` (cross-device fallback: recursive copy). Set `UTEKE_HOME` to override. All docs, CLI help, and config defaults updated.

### Fixed
- **`uteke upgrade` command not found (#777)** — `commands::upgrade` module was private, now `pub(crate)`.
- **`DELETE /doc/delete` ignored query string on CI runners (#777)** — `req.url().query()` returned `None` on some environments; replaced with `req.uri().query()` split pattern.
- **Windows uninstall paths in INSTALL.md (#778)** — All four `~/.uteke` references now point to `~/.codecora/uteke`.
- **Clippy: redundant `&format!` borrow (#778)** — `Error::generic(&format!(…))` → `Error::generic(format!(…))`.
- **Test env var pollution (#778)** — `uteke_home` tests now save/restore `HOME` and `UTEKE_HOME` to prevent parallel test race conditions.

### Contributors
- [@ajianaz](https://github.com/ajianaz) — data dir migration with auto-migrate (#778)
- [@ajianaz](https://github.com/ajianaz) — fix upgrade visibility and doc delete query (#777)

## [0.10.0] — 2026-07-22

### Changed
- **Rust edition 2021 → 2024 (#755)** — Project-wide edition upgrade. Enables `gen` blocks, `let` chains, `unsafe` `extern` blocks, improved `if let`/`while let` chains, and `ref` pattern simplification. Minimum Rust version raised from 1.75 to 1.85.

### Added
- **`POST /room/remember` HTTP endpoint (#762)** — Store a memory and link it to a room in a single API call. Accepts `room_id`, `content`, `tags`, `namespace`, `type`, `metadata`, and `author`. Previously `remember_in_room()` existed in uteke-core but was never exposed via HTTP.

### Fixed
- **`DELETE /forget` returned 200 for non-existent memory IDs (#762)** — Now checks memory existence before calling `forget()` and returns proper 404 when the ID doesn't exist. Previously silently returned success.
- **Clippy lints after edition 2024 upgrade (#755)** — Fixed `repeat("?").take(n)` → `repeat_n("?", n)`, `.map_or(true, |_| true)` → `.is_none_or(|_| true)`, and `let_binding_from_block` in `slug_from_path`.

## [0.9.1] — 2026-07-21

### Fixed
- **API versioning routes return 404** — `ApiVersion::from_path()` stripped `/api/v1/` prefix removing the trailing slash, producing `"recall"` instead of `"/recall"`. All versioned routes (`/api/v1/*`, `/api/v2/*`) returned 404. Fix: strip `/api/v1` without trailing slash, preserving leading `/` in remainder. (#754)

### Contributors
- [@gnoviawan](https://github.com/gnoviawan) — uteke onboard wizard implementation (#743)

## [0.9.0] — 2026-07-20

### Added
- **`uteke onboard` — interactive onboarding wizard (#743)** — guides new users from zero to productive in one command. Detects install, picks AI agent (Hermes/Claude/Cursor/Pi/OpenCode), integration mode (tool vs memory-provider), feature toggles (Aging, Auto-maintenance, Graph rerank, Salience/Recency boost, Server mode), writes `uteke.toml`, runs `uteke init`, feature showcase. Non-interactive: `uteke onboard --yes --agent hermes`.
- **API URL versioning /api/v1 and /api/v2 (#741)** — prefix-based API versioning on uteke-server for backward compatibility.
- **Configurable dream pipeline thresholds (#742)** — dedup threshold, contradiction similarity, tag jaccard, max memories, orphan importance now configurable via config (previously hardcoded).
- **SECURITY.md and PR template (#746)** — security policy with private vulnerability reporting, SLA by severity. GitHub PR template with type checklist and CI verification steps.

### Changed
- **POST /room/document renamed to POST /room/summary-document (#735, #739)** — avoids collision with /room/summary. Old endpoint logs deprecation warning.

### Fixed
- **Deprecated memories appearing in vector search results (#748, #749)** — `recall()` was missing deprecated filter, causing 61.7% deprecated memories to leak into all vector-based search paths (Vector, Hybrid RRF, Graph). FTS5 was already filtered at SQL level.
- **Windows ERROR_LOCK_VIOLATION (OS error 33) (#747)** — usearch index now reads from the locked file handle directly instead of opening a second handle, preventing exclusive lock conflicts on Windows.
- **Embedding model download robustness (#740, #744)** — streaming download (no more buffering 187MB in RAM), retry with 3 attempts, connect/read timeouts, progress indicator, integrity verification.

### Contributors
- [@webhop123](https://github.com/webhop123) — Windows OS error 33 fix (#747)
- [@gnoviawan](https://github.com/gnoviawan) — uteke onboard wizard implementation (#743)

## [0.8.0] — 2026-07-17

### Added
- **`uteke onboard` — interactive onboarding wizard** — guides new users from zero to productive in one command. Detects install, asks which AI agent they use (Hermes/Claude/Cursor/Pi/OpenCode), picks integration mode (tool vs memory-provider), toggles features on/off (Aging, Auto-maintenance, Graph rerank, Salience/Recency boost, Server mode), writes `uteke.toml`, runs `uteke init`, and prints a full feature showcase. Non-interactive mode: `uteke onboard --yes --agent hermes --namespace default`.
- **PUT /memory — partial memory updates (#676)** — Update any combination of content, tags, metadata, importance, pinned state, or memory_type on an existing memory. Content changes trigger embedding regeneration. Replaces the old pattern of forget+remember.
- **POST /memory/pin and POST /memory/importance endpoints (#660)** — Dedicated endpoints for pin/unpin toggle (accepts `pinned` boolean) and importance score setting (0.0–1.0). Both return the updated memory on success.
- **Room ↔ Document junction table — schema v15 (#689, #692)** — New `room_documents` table links rooms to documents bidirectionally. Endpoints: `POST /room/document/list`, `PUT /room/document/add`, `DELETE /room/document/remove`, `POST /doc/room/list`.
- **memory↔document cross-entity linking via [[doc-slug]] wikilinks (#691)** — Memories containing `[[doc-slug]]` patterns are auto-wired to document references. Query endpoints: `POST /memory/doc-refs` (doc slugs for a memory) and `POST /doc/mem-refs` (memory IDs referencing a doc).
- **Schema v14: memory_type added to FTS5 index (#662, #664)** — FTS5 full-text search now indexes `memory_type`, enabling keyword search by type. Migration rebuilds the FTS5 index from existing memories.
- **Trust scoring with feedback API (#718, #725)** — `uteke feedback helpful <id>` (+0.05 importance) and `uteke feedback unhelpful <id>` (-0.10 importance). HTTP endpoint: `POST /memory/feedback` with `{ id, feedback: 'helpful'|'unhelpful' }`. Importance clamped to [0.0, 1.0].
- **Jaccard token similarity as post-RRF reranking signal (#719, #723)** — Token-level Jaccard similarity applied after RRF score normalization in `recall_rrf`. Configurable via `jaccard_weight` in config (default 0.0, opt-in). Module: `jaccard.rs`.
- **Auto-contradiction scan as Dream pipeline phase (#720, #726)** — New Phase 4 (Contradict) in Dream maintenance pipeline. Scans top-200 recently updated memories for pairs with high tag overlap (Jaccard ≥ 0.3) + low embedding cosine similarity (≤ 0.6). Creates `contradicts` graph edges (older → newer). Pipeline order: lint → backlinks → dedup → contradict → orphans → compact → verify.
- **Cross-entity enrichment in recall (#703, #704, #705)** — `--enrich` flag and `enrich` parameter on recall endpoints add cross-entity links to results. Room summaries include `referenced_documents`. `POST /memory/doc-refs` and `POST /doc/mem-refs` for cross-entity queries.
- **Codecora theme adoption (#702)** — VitePress docs now use `@codecora/theme` (Catppuccin Mocha, new base `/uteke/docs/`).
- **Room operations test suite (#701)** — Comprehensive tests for room CRUD and room-document junction operations.
- **Cross-entity integration tests (#706)** — Integration tests covering memory↔document linking, room-document junction, and wikilink resolution.

### Changed
- **Entity/category filter pushed into core recall (#667)** — Entity and category metadata filters now run inside the core recall candidate loop instead of post-fetch amplification. Eliminates the 10x fetch overhead for filtered queries.
- **Full memory detail fields in UnifiedSearchResult (#688)** — Unified search results now include complete memory metadata (tags, importance, pinned, namespace, memory_type, source info) directly in the response, eliminating secondary lookups.
- **Salience/recency boosts enabled by default (#721, #722)** — Default weights changed from 0.0 to 0.1 for both salience and recency. CLI flags now tri-state: `--salience`/`--recency` (explicit), `--no-salience`/`--no-recency` (disable), omit (default 0.1). No longer opt-in.
- **Dream pipeline expanded to 7 phases** — Added Contradict phase between Dedup and Orphans. `all_in_order()` returns 7 phases. CLI `--phases` filter accepts `contradict`.
- **Docs restructured (#716)** — Split getting-started into separate install/comparison/feature pages. Improved navigation and content organization.

### Deprecated
- **hermes-memory-provider extension (#724)** — The Hermes memory provider plugin is deprecated in favor of direct HTTP transport. Use `uteke serve` + HTTP API instead of the plugin wrapper.

### Fixed
- **Search access count tracking (#687)** — Search operations now correctly increment the access count on recalled memories, improving tier scoring accuracy.
- **Windows usearch buffer overflow (#684, #685)** — usearch save/load now serializes via in-memory buffer first, avoiding C++ `fopen` failures on Windows due to MAX_PATH limits and file lock conflicts.
- **Metadata fields propagation (#682, #683)** — Metadata fields set via `POST /remember` are now consistently propagated through all downstream operations (recall, search, export, contradiction detection).
- **Cross-entity linking bugs (#690)** — Fixed edge cases in `[[doc-slug]]` resolution where slugs with special characters or missing documents produced incorrect edges. Fixed O(n) reverse scan in `get_related()`.
- **Room-document validation (#698, #700)** — Room-document junction endpoints now validate that both room_id and doc_slug exist before linking/unlinking.
- **Importance endpoint error dispatch (#697, #699)** — Fixed `POST /memory/importance` to match `Error::Validation` instead of string matching.

### Dependencies
- Bumped `usearch` 2.25.3 → 2.26.0 (#679)
- Bumped `uuid` 1.23.4 → 1.23.5 (#680)
- Bumped `actions/setup-node` 6 → 7 (#678)

## [0.7.3] — 2026-07-13

### Fixed
- **Windows vector index 0 bytes after save (#647)** — usearch's C++ `fopen("wb")` silently fails on Windows due to MAX_PATH limits, file lock conflicts with `fs2` exclusive lock (#543), and Windows Defender interference. Fix: `save()` now serializes to an in-memory buffer via `save_to_buffer()`, then writes to disk using Rust's `std::fs::write()` with atomic temp+rename. Load still uses usearch native `Index::restore()` — the on-disk format is identical. New round-trip test proves compatibility.
- **`recall --json` missing metadata field (#646)** — `UnifiedSearchResult` lacked a `metadata` field, so consumers (Hermes agent, MCP server, benchmarks) had to round-trip lookup by `memory_id` to access metadata stored via `--meta`. Fix: added `metadata` field to `UnifiedSearchResult` and populated it from the recall query.

### Changed
- **README fact-check and optimization (#642, #643)** — Verified all claims against source code and live data. Improved competitive positioning, added infographic, updated benchmarks.

## [0.7.2] — 2026-07-09

### Added
- **Version field in `/health` response (#636)** — `GET /health` now reports the server's crate version (`CARGO_PKG_VERSION`). HTTP clients (e.g. Corin) can gate features against the remote server version instead of guessing from the local CLI. Backward compatible — `version` is an added JSON field.

### Fixed
- **Defensive datetime parsing — tolerate missing timezone in RFC3339 fields (#635)** — A single corrupted row with timezone-less `updated_at` (ISO 8601 but not RFC3339) crashed `load_all()`, making the entire memory database inaccessible. Fix: new `parse_datetime_flexible()` falls back to assuming UTC (`+00:00`) when strict RFC3339 parse fails; new idempotent `repair_datetime_timezones()` scans `memories` + `documents` on every DB open and repairs bad rows in-place.
- **`POST /doc/list` default limit 5 → 1000 (#634)** — Document listing reused the memory pagination default (`5`), silently truncating client-side document trees. Documents are not paginated like memories — added dedicated `default_doc_limit() = 1000`. Memory and room-recall defaults unchanged.

## [0.7.1] — 2026-07-09

### Fixed
- **Vector index silently desyncs from SQLite (#621)** — Memories exist in SQLite but have no vector embedding, invisible to `uteke recall`. Root cause: `index.save()` failure in `remember_precomputed` and `forget` silently returned `Ok(())`. Fix: explicit error propagation + `uteke verify` / `uteke repair` commands.
- **`uteke remember` ignores stdin pipe content (#620)** — Piping content via `cat file | uteke remember -` stored literal `"-"` instead of reading stdin. Fix: added stdin detection when content argument is `"-"`, with `Box::leak` for lifetime extension.
- **`uteke room recall` default limit 20 silently truncates (#623)** — Rooms with >20 memories had results silently cut. Fix: increased default limit to 100.
- **Author metadata not exposed in room recall JSON (#624)** — `room_memories.author` was not selected in the recall SQL query. Fix: added `rm.author` to SELECT with fallback to `"unknown"`.

### Changed
- **Documentation audit (#618)** — Added 9 missing HTTP endpoints to docs, fixed CHANGELOG link, updated sidebar anchors, corrected `doc list` namespace description.

### Dependencies
- `clap_complete` 4.6.6 → 4.6.7

## [0.7.0] — 2026-07-08

### Added
- **Project-aware memory tagging for noise-free recall (#616)** — Tag-based project scoping using `project:<name>` convention. SKILL.md includes mandatory project-aware memory section. pi-memory-provider extension auto-detects project from CWD and auto-tags recall. Hermes hooks detect project from `/repos/<project>/` paths. No binary changes — works with existing `--tags` flag.
- **OpenCode init support (#612)** — `uteke init --agent opencode` generates AGENTS.md with uteke instructions. Bundled SKILL.md updated to v0.6.7.
- **Maintenance HTTP endpoints (#607)** — `POST /prune` (TTL-based deprecated memory cleanup), `POST /consolidate` (near-duplicate merging), `POST /aging` (memory lifecycle: status/preview/cleanup). Write token required.
- **Monitoring HTTP endpoints (#608)** — `POST /importance` (recalculate importance scores), `POST /orphans` (find disconnected low-importance memories, read-only), `POST /rebuild-backlinks` (rebuild referenced_by edges). Orphans accepts read-only token.
- **Extract/Import/Export HTTP endpoints (#604–#606)** — `POST /extract` (LLM fact extraction + auto-store, 1MB limit), `POST /import` (JSONL import with re-embedding, 5MB limit), `GET /export` (JSONL export with optional namespace filter). Extractor moved from uteke-cli to uteke-core (shared module).
- **Document partial update CLI + HTTP (#589, #583)** — `uteke doc update <slug>` for partial document updates (title, content, tags, metadata) with automatic chunk rebuild. `POST /doc/update` endpoint.
- **MCP: pin/unpin tools (#588)** — `uteke_pin` and `uteke_unpin` MCP tools for memory persistence control.
- **MCP: 6 room tools (#586)** — `uteke_room_create`, `uteke_room_delete`, `uteke_room_stats`, `uteke_room_summary`, `uteke_room_document`, `uteke_room_memories` MCP tools for full room management.
- **MCP: tag management tools (#566)** — `uteke_tags_list`, `uteke_tags_rename`, `uteke_tags_delete` MCP tools.
- **MCP: document update + move tools (#589, #438)** — `uteke_doc_update` (partial document update with chunk rebuild), `uteke_doc_move` (move document to new parent).
- **`uteke upgrade` command (#603)** — Renamed from `uteke update` (which conflicted with `uteke doc update`). Self-update mechanism for installing latest Uteke release.

### Changed
- **Documents are now global — no namespace isolation (#614, #615)** — Documents use unique slugs across all namespaces. Schema migration v12→v13 adds `author` column, deprecates namespace on documents, migrates duplicate slugs. All document CRUD (CLI, server, MCP) no longer accepts namespace parameter.
- **Extractor moved to uteke-core** — `Extractor` struct moved from `uteke-cli` to `uteke-core` shared module. CLI extract command delegates to core. Net -213 lines.
- **Schema version v13** — Migration v12→v13: documents namespace deprecated, `author` column added, duplicate slug cleanup, global unique slug index.

### Fixed
- **Security: fail-hard on checksum verification failure (#609)** — `uteke upgrade` now fails with error when checksums download fails or archive checksum is missing, preventing MITM tampering. Found by Cora code review (GLM-5.2).
- **Room tables in SCHEMA constant (#596)** — Fresh databases now include room tables in the base SCHEMA, preventing issues when schema_version check doesn't run migrations.
- **CI: graceful sync workflow (#598)** — Fixed sync workflow + added missing cargo audit ignores for known advisories.
- **Deps: crossbeam-epoch 0.9.18 → 0.9.20 (#597)** — Security update (RUSTSEC-2026-0204).

## [0.6.7] — 2026-07-06

### Added
- **Automatic memory-provider for pi, claude, cursor (#575, #577)** — `uteke init --agent <agent> --memory-provider` now mirrors the Hermes auto-recall experience for all agents. Pi gets a TypeScript extension hooking `before_agent_start` with slash commands. Claude and Cursor get enhanced rules with auto-recall instructions and MCP server config snippets.
- **GET /room/memories endpoint + uteke_room_memories MCP tool (#569)** — Chronological room memory listing with optional author filter.

### Fixed
- **uteke-mcp JSON-RPC 2.0 spec compliance (#573, #576)** — Success responses no longer include `"error": null` (tagged enum replaces flat struct with Option fields). Notifications (requests with no `id`) no longer receive a response. Fixes Claude Code `✗ Failed to connect`.

### Changed
- **Slim Docker image** — Removed bundled embedding model (~208MB) from Docker build. Image size reduced from ~218MB to ~10MB. Model downloads lazily on first container start and persists in the named volume.

## [0.6.6] — 2026-07-05

### Added
- **Tags, pin, timeline, and edges HTTP endpoints (#566)** — 7 new REST endpoints: `GET /tags`, `POST /tags/rename`, `POST /tags/delete`, `POST /pin`, `POST /unpin`, `GET /timeline`, `GET /edges`. Enables full tag management, memory pinning, audit timeline, and graph edge queries via HTTP.

### Fixed
- **Room summary panic on multi-byte Unicode (#565)** — `room_summary()` panicked on Unicode chars (≤, ≥, etc.) because of byte-index slicing. Replaced with char-based truncation (`chars().take(N).collect()`).

## [0.6.5] — 2026-07-05

### Added
- **HTTP graph mutation endpoints (#542)** — `POST /graph/edge` creates a new typed edge between two memories; `DELETE /graph/edge` removes an edge by its ID. Enables programmatic graph editing without the CLI.

### Fixed
- **Cross-process file lock (#543)** — usearch index is now protected by a file lock to prevent race conditions when multiple uteke processes access the same database concurrently.
- **FTS5 initialization on every startup (#544)** — FTS5 virtual table and triggers are now re-created on every startup, not just during schema migration. Fixes missing FTS5 after partial upgrades.
- **Room list `--namespace` filter returns empty array (#545)** — namespace filtering now correctly matches room namespaces instead of returning no results.
- **Room recall `--query` returns empty results (#546)** — semantic search within rooms now returns correct results; the query embedding was being silently discarded.
- **Room document missing sections for note/insight/reference/event types (#547)** — document sections for non-core memory types (note, insight, reference, event) are now generated correctly in room documents.
- **documents_fts migration repair (#549)** — FTS5 virtual table is rebuilt if missing or corrupted during migration, preventing `no such table: documents_fts` errors.
- **Document delete by slug (#550)** — `uteke doc delete` now correctly resolves documents by slug (not just UUID), matching the behavior of `get` and `list`.

### Docs
- **HTTP API documentation for `/recent` and graph mutation endpoints** — `GET /recent` (with query params), `GET /graph`, `POST /graph/edge`, `DELETE /graph/edge` added to HTTP Endpoints table. Graph API section expanded with mutation curl examples.
- **VitePress sidebar entries** — added Document Commands and Graph API links to docs sidebar.

## [0.6.4] — 2026-07-03

### Added
- **Gate ONNX behind `onnx` feature (#533, #534)** — `ort` and transitive `numkong` are now optional, gated behind `default-features = false`. Consumers that don't need ONNX/embedding can opt out entirely, resolving CI build failures on Ubuntu 22.04 (AVX-512) and macOS Intel (no prebuilt).
- **Unified search across memories and documents (#531)** — single search endpoint returns results from both memories and documents.
- **`/namespaces?with_counts=true` + `/recent` endpoints (#527, #528)** — namespace listing with per-namespace memory counts; recent memories across all namespaces.
- **Cross-namespace `/list` and `/list_at_time` (#526)** — calling `/list` without namespace returns results from all namespaces.

### Changed
- **Split uteke-server monolith into modules (#514)** — refactored single-file server into modular structure for maintainability.

### Fixed
- **Read-only token on POST read endpoints (#524)** — read-only tokens now work on POST-based read endpoints (search, list, graph, etc).
- **SQLite count column type** — use `u32` instead of `usize` (no `FromSql` impl for `usize`).
- **`Option<String>` to `Option<&str>`** — fixed `list()` call parameter type.
- **CodeCora alerts** — min_score in document path + improved error logging.

## [0.6.3] — 2026-07-01

### Fixed
- **Docker ARM64 libmvec.so.1 missing** — ARM64 binaries built on `ubuntu-24.04-arm` (glibc 2.39) require `libmvec.so.1` (ARM SVE math library), which doesn't exist in Debian Bookworm (glibc 2.36). Upgraded Dockerfile base image to `debian:trixie-slim` (glibc 2.41) and added `libstdc++6` runtime dependency. Also removes incorrect `libgomp1` from v0.6.2.

## [0.6.2] — 2026-07-01

### Fixed
- **Docker image missing libgomp1** — `uteke-serve` failed with `libmvec.so.1` on Debian runtime. Added `libgomp1` to Dockerfile runtime dependencies. (Incorrect fix — see v0.6.3)

### Changed
- **Docker Hub multi-push** — Release workflow now publishes to Docker Hub (`codecoradev/uteke`) in addition to GHCR, conditional on `DOCKERHUB_USERNAME` / `DOCKERHUB_TOKEN` org secrets. Falls back to GHCR-only when secrets are absent.

## [0.6.1] — 2026-06-30

### Fixed
- **#500: Schema migration v11→v12 missing has_children column** — Partially-migrated databases (schema_version=12 but missing `has_children`) now get the column repaired on next open. `uteke repair` also fixes schema inconsistencies.

### Changed
- **#501: install.sh now installs uteke-mcp** — All three binaries (uteke, uteke-serve, uteke-mcp) are now installed via the quick-install script.

### Docs
- Updated version strings to 0.6.0 in cli-reference.md, roadmap.md, AGENT.md.

## [0.6.0] — 2026-06-30

### Added
- **Batch import (`--batch-dir`)** — import all `.md`/`.markdown`/`.txt`/`.jsonl` files from a
  directory in one command. Two strategies: **Document** (`.md` → auto-chunk →
  embed, no LLM) and **MemoryExtract** (`.txt`/`.jsonl` → LLM fact extraction).
  Use `--as-doc` or `--as-memory` to override auto-detection (mutually exclusive).
  `--recursive` for nested directories, `--dry-run` to preview, `--max-size` to
  skip large files. Path is canonicalized before traversal to prevent symlink
  escapes (#492 review).
- **Embed fallback** — optional cloud embedding API fallback when local ONNX fails.
  Configured via `[embed_fallback]` in `uteke.toml` or env vars
  `UTEKE_EMBED_FALLBACK_*`. Validates dimension compatibility at startup.
  Requires all three fields (`api_key`, `base_url`, `model`) — partial config
  produces a warning instead of a runtime crash.
- **Mode C documentation** — `docs/integrations/hermes.md` now documents all three
  Hermes integration modes (A: uteke-tool, B: memory-provider, C: shell hook).
  Getting-started callout updated to reference all modes.
- **Migration upgrade regression test** — simulates v0.4.x DB (schema_version=11)
  and verifies migration v11→v12 completes with all hierarchy columns and indexes.

### Changed
- `ensure_embedder()` now wraps `OnnxEmbedder` in `FallbackEmbedder` when
  fallback settings are present and dims match.

### Fixed
- **#492: Schema migration crash on upgrade from v0.4.x** — duplicate document
  hierarchy indexes (`idx_documents_path/parent/depth/sort`) in the `SCHEMA`
  constant caused `execute_batch()` to fail before versioned migrations ran.
  Columns didn't exist yet in existing DBs. Moved indexes to
  `migrate_v11_to_v12()` where they belong.
- **Batch import path canonicalization** — `--batch-dir` now resolves symlinks
  and `..` components before traversal.
- **Batch import silent errors** — `read_dir` failures on entries now logged
  instead of silently swallowed.
- **Fallback embedder partial config** — `is_configured()` now requires all
  three fields (`api_key`, `base_url`, `model`). Partial config produces a
  clear warning instead of a confusing runtime crash on first embed call.

## [0.5.0] — 2026-06-27

### Added
- **Hermes memory-provider plugin** — `uteke init --agent hermes --memory-provider`
  installs a `MemoryProvider` plugin to `~/.hermes/plugins/uteke/` that makes
  uteke Hermes's default long-term memory: automatic recall injected into the
  prompt each turn, plus opt-in LLM fact extraction on session end / pre-compress.
  Talks to the `uteke` binary directly (no `uteke-serve` daemon) and has a
  circuit breaker so a bad endpoint never blocks the agent. Templates live in
  `extensions/hermes-memory-provider/` and are embedded via `include_str!`.
  Docs: `docs/integrations/hermes.md` (Mode B). Complements the existing
  `uteke-tool` plugin (Mode A) rather than replacing it.
- **#46: LLM-backed fact extraction on import** — `uteke import --extract`
  distills noisy source text (chat transcripts, long notes, exported dumps)
  into atomic facts via an OpenAI-compatible chat-completions endpoint, storing
  one memory per fact instead of importing raw text verbatim. Opt-in and
  offline-first: without `--extract` the importer makes no network calls and
  behaves exactly as before. Configurable via the `[extraction]` config section
  or `UTEKE_EXTRACTION_*` env vars (`MODEL`, `API_KEY`, `BASE_URL`,
  `ENDPOINT_PATH`, `MAX_FACTS`), plus per-run flags `--extract-model`,
  `--extract-api-key`, `--extract-base-url`, and `--extract-max-facts`. The
  extraction API key falls back to the embedding/`OPENAI_API_KEY` credential so
  an existing OpenAI-compatible setup needs no duplication.
- **#473: Configurable embedding endpoint path** — `endpoint_path` in `[embedding]`
  config or `UTEKE_EMBEDDING_ENDPOINT_PATH` env var. Auto-normalizes leading
  slash for non-standard API paths (e.g. Azure, custom proxies).
- **#472: Default max_seq_length increased to 2048** — ONNX embedding backend
  now defaults to 2048 tokens (was 256). Configurable via `max_seq_length` in
  config or `UTEKE_MAX_SEQ_LENGTH` env var.
- **#466: Public `store()` accessor** — `Uteke::store()` exposes the internal
  `Store` handle for downstream crates that need direct room/tag operations.

### Changed
- **rusqlite 0.31 → 0.40** — upgraded to match CorIn's dependency. All
  `COUNT(*)` results and `LIMIT`/`OFFSET` bindings migrated from `usize` to `i64`
  (rusqlite ≥0.32 breaking change).

## [0.4.3] — 2026-06-22

### Fixed
- **#463: Binary version mismatch** — Cargo.toml on main was 0.3.2
  despite develop being 0.4.2. Merge conflicts resolved to wrong side.
  Now all crates report correct version.
- **#458: Release workflow** — filename order, double v, CHANGELOG dupes.
- **#467: Bump actions/checkout v6 to v7.**

## [0.4.2] — 2026-06-22

### Fixed
- **#458: Release workflow** — filename mismatch, double v in UTEKE_VERSION,
  duplicate CHANGELOG entries. Binary download table now matches actual
  filenames. Quick start command no longer produces \.

## [0.4.1] — 2026-06-22

### Added
- **uteke_context MCP tool** — smart project summary for agent prompts
- **uteke_dream MCP tool** — trigger dream cycle from any agent
- **POST /context** and **POST /dream** API endpoints
- **Auto-dream** — server background thread runs dream every 3 days
- **Configurable maintenance daemon** — [maintenance] config section
- **Safe aging defaults** — pinned protection, max 100/cycle, configurable thresholds
- **Dedup on insert** — cosine >= 0.95 returns existing memory ID

### Fixed
- **#442: server deadlock** — RwLock deadlock in remember_precomputed
- **#448: recall without namespace** — now searches ALL namespaces (was: only "default")
- **Pinned memories could be deleted** by aging cleanup — added pinned=0 guard
- **Schema migration v7→v11** — indexes now created after migrations complete

## [0.4.0] — 2026-06-22

### Added

- **Hierarchical documents — depth-10 tree engine** (#438 #440)
  - Schema v12: `parent_id`, `path` (materialized), `depth`, `sort_order`,
    `has_children` columns on documents table
  - Tree operations: create with parent, children, descendants, move,
    breadcrumbs
  - `MAX_DEPTH = 10` enforced in `move_document()`
  - `uteke doc create --parent <slug>`, `uteke doc children`, `uteke doc
    descendants`, `uteke doc move`, `uteke doc breadcrumbs`
  - `uteke doc list --tree` for indented tree view

- **Hybrid document search** (#440)
  - `uteke doc search <query>` with 3 modes:
    - `semantic`: usearch chunk embeddings with `chunk:` prefix
    - `fts`: FTS5 keyword search on title and slug
    - `hybrid` (default): Reciprocal Rank Fusion of semantic + FTS (k=60)
  - FTS5 virtual table `documents_fts(title, slug, content)` with
    INSERT/UPDATE/DELETE sync triggers
  - Chunk embeddings auto-inserted into usearch on document upsert
  - Old chunks cleaned from usearch on update and delete

### Fixed

- **move_document descendant path predicate** used UUID instead of full
  materialized path. Descendants of nested documents were not updated after
  move operations.
- **delete_document cascade** hardcoded `/{uuid}/%` prefix that never
  matched actual materialized paths. Now fetches document path first.
- **doc_delete namespace** hardcoded `DEFAULT_NAMESPACE`. Now accepts
  `namespace: Option<&str>` parameter.
- **move_document** now recomputes `has_children` on old parent after
  moving last child away.


## [0.3.2] — 2026-06-22

### Fixed

- **Harden schema migrations for partially-migrated databases** (#435)
  - `migrate_v9_to_v10` now uses `column_exists()` guard before `ALTER TABLE
    ADD COLUMN` for `source` and `source_type`. Prevents "duplicate column
    name" crash on databases that were partially migrated by a buggy binary
    (e.g. v0.3.0 which ran SCHEMA_INDEXES before migrations).
  - `migrate_v7_to_v8` now creates `idx_memories_slug` index as a separate
    statement instead of inside `execute_batch`, producing clearer error
    messages on failure.

### Docs

- Added detailed documentation checklist to AGENT.md release process (#434).

## [0.3.1] — 2026-06-21

### Fixed

- **Critical: schema migration failure for existing databases**
  - DBs created with v0.2.x or earlier (schema v7) failed to open after
    upgrading to v0.3.0. `CREATE INDEX ... ON memories(slug)` in the SCHEMA
    constant was executed BEFORE migrations added the `slug` column.
  - Fix: Split schema init into two phases. `SCHEMA` contains only
    `CREATE TABLE` + safe indexes. `SCHEMA_INDEXES` (indexes on
    migration-added columns) runs AFTER `ensure_schema_version()` completes.
    Index creation is best-effort (errors logged, not fatal).
  - The problematic indexes (`idx_memories_namespace`, `idx_memories_deprecated`,
    `idx_memories_slug`) are now created post-migration.

## [0.3.0] — 2026-06-21

### Added

- **Document engine — wiki/knowledge base** (#406)
  - Schema v11: `documents` + `document_chunks` tables
  - Full markdown content with slug, title, tags, version
  - Auto-chunking via markdown chunker (#405) + per-chunk embeddings
  - Foundation for Obsidian/Outline-style wiki

- **Document CLI commands** (#411)
  - `uteke doc create/get/list/delete/export`
  - Accept content from --file, --content, or stdin
  - Auto-derive title from first heading

- **Markdown/prose chunker** (#405)
  - Split by headings (levels 1-6), respect code block fences
  - Paragraph-level fallback for oversized sections
  - `TextChunk { heading, content, level, char_start, char_end }`

- **Embed-aware chunking** (#407)
  - `chunk_markdown_embed_aware()` derives chunk size from `embedder.max_seq_len()`
  - ~4 chars per token heuristic

- **Cosine-based auto-linking + dedup** (#401)
  - `auto_link_cosine()` runs after every `remember()`
  - `similar_to` edge when cosine >= 0.80
  - `possible_duplicate` edge when cosine >= 0.92
  - Namespace-scoped (no cross-namespace links)

- **Configurable limits** (#404)
  - `LimitsConfig` struct with env var overrides
  - MAX_CONTENT_LENGTH: 10K → 100K
  - `[limits]` section in uteke.toml

- **`/graph` API endpoint** (#408)
  - `GET /graph` returns all nodes + edges + stats as JSON
  - For visualization clients

- **View-only API key** (#409)
  - `--read-only-token` for GET-only access
  - Dual-role: Admin (full) + ReadOnly (GET only)
  - Env vars: `UTEKE_AUTH_TOKEN`, `UTEKE_READ_ONLY_TOKEN`

- **Hermes plugin room_remember** (#410)
  - New `room_remember` action in plugin template

### Changed

- Schema version bumped from v10 to v11
- Internal dependency versions widened from `0.2.0` to `0.3`
- `serialize_embedding` visibility changed to `pub(crate)`

## [0.2.1] — 2026-06-21

### Added

- **Hermes plugin auto-install** (#385)
  - `uteke init --agent hermes` now installs directly to
    `~/.hermes/plugins/uteke-tool/` instead of generating to CWD.
  - Plugin uses Python stdlib only (no `requests` dependency needed).
  - MCP server discovery: README documents `hermes mcp add uteke --command
    uteke-mcp` as an alternative integration path.

- **Room operations in Hermes plugin** (#395)
  - Plugin now exposes `room_create`, `room_recall`, `room_list`,
    `room_summary`, `room_stats`, `room_delete` actions.
  - Added server endpoints: `POST /room/create`, `GET /room/list`,
    `POST /room/stats`, `DELETE /room/delete`.

- **`uteke room create` command** (#393)
  - Explicit room creation: `uteke room create <id> [--title "Name"]`

### Fixed

- **Room list cross-namespace visibility** (#392)
  - `uteke room list` now shows ALL rooms by default, not just those in
    the current `--namespace`. Rooms are collaboration spaces spanning
    namespaces.

- **Schema mismatch error message** (#394)
  - Error now includes binary name and version: "please upgrade uteke
    (current binary: uteke-core v0.2.0, schema v10)".

- **Hermes plugin missing `__init__.py`** (#402)
  - `uteke init --agent hermes` now generates `__init__.py` in the plugin
    directory. Without it, Hermes logs a warning and the plugin never
    loads.

- **Contradictory server detection log** (#403)
  - When server was detected but command unsupported via HTTP (aging,
    doctor, etc.), the fallback path logged "No server detected" —
    contradicting the earlier detection message. Now logs accurately
    based on actual server state.

- **Misleading `db_size_bytes` in stats** (#403)
  - Stats output now labels database size as "(global, shared)" to
    clarify it reflects the entire shared SQLite file, not just the
    queried namespace.

### Added (previous)

- **MCP Streamable HTTP transport** (#381)
  - `uteke-mcp` protocol version bumped from `2024-11-05` to `2025-06-18`
    (current MCP spec).
  - New `POST /mcp` endpoint on `uteke-server` exposing the full MCP
    JSON-RPC API over HTTP. Returns `Content-Type: application/json` with
    `MCP-Protocol-Version: 2025-06-18` header.
  - Shared handler extracted into `uteke_mcp` library crate — used by both
    the stdio binary (`uteke-mcp`) and the HTTP endpoint (`uteke-serve`).
  - Enables remote MCP clients (Claude Desktop, web agents) to connect
    without spawning a subprocess.

- **Citation & source attribution** (#348)
  - Schema v10 migration: adds `source` and `source_type` columns to
    `memories` table. Existing rows get `source_type = 'unknown'`.
  - Source types: `user`, `url`, `file`, `import`, `derived`, `system`,
    `unknown`.
  - `Memory` struct gains `source: Option<String>` and `source_type: String`
    fields. Defaults: `source=None`, `source_type="user"`.
  - `Uteke::set_source(id, source, source_type)` for post-insert provenance
    updates.
  - `ExportEntry` gains optional `source` field for round-trip preservation.
  - CLI: `--source <URL/path>` and `--source-type <type>` flags on
    `uteke remember`.
  - Import sets `source_type = 'import'` with `source = 'import:<filename>'`.

- **Dream cycle** (#353)
  - New `crates/uteke-core/src/dream.rs` module: coordinated maintenance
    pipeline that runs all 6 phases in dependency order, all local, zero
    LLM. Inspired by GBrain's overnight dream cycle.
  - Phases:
    1. **Lint** — type validation + broken-ref count
    2. **Backlinks** — rebuild `referenced_by` edges (#350)
    3. **Dedup** — find & merge near-duplicates (existing `consolidate`)
    4. **Orphans** — detect disconnected memories (#351-compatible inline
       SQL when #351 is not yet merged)
    5. **Compact** — aging cleanup + prune cold memories (existing)
    6. **Verify** — schema + index integrity check (existing `verify`)
  - `DreamPhase` enum, `DreamReport`, `PhaseResult`, `PhaseStatus` types.
  - `Uteke::dream(namespace, dry_run, phases)` orchestrator.
  - CLI: new `uteke dream [--phases] [--skip] [--dry-run] [--quiet]`
    command. Exits non-zero on errors (cron-friendly).

- **Orphan detection** (#351)
  - New `crates/uteke-core/src/orphans.rs` module: detect memories with no
    graph edges, no recall access, not pinned, and below an importance
    threshold.
  - Detection is a single SQL pass (LEFT JOIN on `memory_edges` twice) —
    no O(n²) scan.
  - `OrphanMemory` struct with `orphan_score` (0.0..=1.0):
    `(1 - edge_density) × 0.4 + (1 - access_freq) × 0.3 + (1 - importance) × 0.3`.
  - `Uteke::find_orphans(namespace, threshold, limit)` with namespace
    scoping and `DEFAULT_ORPHAN_THRESHOLD = 0.3`.
  - CLI: new `uteke orphans [--threshold 0.3] [--limit 50]` command.
  - Leverages #350 backlinks: any memory referenced by another is
    automatically excluded (it has an incoming `referenced_by` edge).

- **Timeline event tracking** (#347)
  - New `crates/uteke-core/src/timeline.rs` module: append-only audit log
    per memory in the `timeline_events` table (schema v9).
  - Event types: `created`, `updated`, `recalled`, `consolidated`, `tagged`,
    `forgot`. Each event has optional JSON `event_data`.
  - Store methods: `add_timeline_event`, `list_timeline_events`,
    `count_timeline_events`.
  - Uteke methods: `timeline(memory_id, limit)`,
    `count_timeline_events(memory_id)`, `try_timeline_event()` (best-effort
    append that never fails the primary operation).
  - Auto-emission: `remember_precomputed` now emits a `created` event.
  - CLI: new `uteke timeline <id> [--limit N]` command (default 20 events).
  - Schema migration v8 → v9 (idempotent, no data backfill — timeline
    tracking starts from this version forward).

- **Memory type formalization** (#349)
  - `MemoryType` enum expanded from 5 to 9 variants: original (Fact,
    Procedure, Preference, Decision, Context) + new (Note, Insight,
    Reference, Event).
  - Pattern-based auto-inference (`MemoryType::infer_from_content`):
    URL prefix → `Reference`; decided/chose/will use → `Decision`;
    realized/learned/discovered → `Insight`; how-to/numbered list →
    `Procedure`; always/never/prefer/hate → `Preference`; ISO date +
    time word → `Event`; fallback → `Note`. Zero LLM.
  - When callers pass the default `"fact"`, `remember_typed` now runs
    inference and overrides with a more specific type when one is
    detected (falls back to `Fact` for ambiguous content, preserving
    backward compatibility).
  - `MemoryType::recall_boost()` — small additive score boost per type
    (Decision/Preference +0.05, Insight +0.03, Event +0.02, Note -0.02).
    To be wired into recall scoring by #352.
  - CLI: `--type` help text documents the new types and auto-inference.

- **Salience + recency dual-axis recall ranking** (#352)
  - New `crates/uteke-core/src/salience_recency.rs` module with two
    orthogonal, additive boost functions:
    - `salience_score(memory)` — 0..=1 blend of `access_count`, `importance`,
      and `pinned` (importance × 0.5 + access_freq × 0.3 + pinned 0.2).
    - `recency_score(memory, now)` — per-type exponential decay
      (`exp(-age_days / τ)`). Time constants: Decision/Preference 365d,
      Fact/Reference 180d, Insight 240d, Event 30d, default 90d.
      (τ is the age at which recency drops to ~0.37 = 1/e.)
  - `SalienceRecencyConfig { salience_weight, recency_weight }` defaults
    to zero (opt-in per query). `sanitized()` clamps weights to [0, 1].
  - `Uteke::set_salience_recency_config()` for per-query override.
  - Boosts applied AFTER recall cache lookup (cache stays time-independent).
  - CLI: `--salience` / `--recency` flags on `recall`. Default weights
    (0.15 each) configurable via `[recall]` in `uteke.toml`.
  - Public exports: `salience_score`, `recency_score`, `type_half_life_days`,
    `apply_boosts`, `SalienceRecencyConfig`.

- **Backlink auto-generation** (#350)
  - Bidirectional links: whenever memory A creates a forward edge to B
    (`references`, `tagged_as`, `supersedes`, `replies_to`), an inverse
    `referenced_by` edge from B → A is automatically inserted. Makes the
    graph navigable in both directions without an O(n) scan.
  - New `Store::ensure_backlink()` (idempotent),
    `Store::add_memory_edge_with_backlink()`, and
    `Store::rebuild_backlinks()` (scan + repair pass).
  - `add_memory_edges_batch()` (used by `wire_edges` on every `remember`)
    now also ensures the backlink for each forward edge.
  - New `Uteke::link_memories()` public API for explicit edges with
    automatic backlink.
  - New `Uteke::rebuild_backlinks()` for one-time migration of pre-#350
    stores.
  - New CLI command `uteke rebuild-backlinks [--quiet]` rebuilds all
    `referenced_by` edges from existing forward edges.
  - `uteke edges <id>` gains `--direction <incoming|outgoing|both>`
    (default `both`); `incoming` shows backlinks.
  - New public exports: `backlink_type_for`, `EdgeList`, `MemoryEdge`,
    `EDGE_REFERENCES`, `EDGE_REFERENCED_BY`, `EDGE_REPLIES_TO`,
    `EDGE_SUPERSEDES`, `EDGE_TAGGED_AS`.

- **Graph-augmented RAG reranking** (#378)
  - New recall strategy `graph`: runs the hybrid (RRF) pipeline, then fuses
    graph signals from the `memory_edges` table into each result's score.
    Well-connected memories drift upward; isolated memories are untouched.
  - New `crates/uteke-core/src/graph_rerank.rs` module:
    - `compute_graph_signals()` — single batched SQL query over
      `memory_edges` computes per-memory `edge_count`, `neighbor_count`,
      `edge_type_diversity`, `incoming_count`, `outgoing_count`.
    - `rerank_with_graph()` — additive, log-scaled density + authority
      boosts (`ln(1+x) * weight`), capped at 1.0. Disabled or empty-signal
      inputs are a no-op (cold-start safe).
    - `GraphRerankConfig { density_weight, authority_weight, enabled }`
      with `sanitized()` clamping.
  - `RecallStrategy::Graph` variant added (`memory/types.rs`); wired into
    `recall_hybrid` so the boost runs *before* caching (cache is
    strategy-keyed → `graph` has its own entries, no collision with
    `hybrid`/`vector`/`fts5`).
  - New `Uteke` field + `open_with_embedding_and_graph` constructor so the
    CLI passes the merged `[recall]` weights.
  - CLI: new `--strategy <vector|fts5|hybrid|graph>` flag on `recall`
    (defaults to `[recall].default_strategy`, itself defaulting to
    `vector` — preserves original behavior). Unknown strategies warn and
    fall back to `vector`.
  - Config: `[recall]` gains `default_strategy`, `graph_density_weight`,
    `graph_authority_weight`, `graph_rerank_enabled`, plus env overrides
    `UTEKE_RECALL_STRATEGY`, `UTEKE_GRAPH_DENSITY_WEIGHT`,
    `UTEKE_GRAPH_AUTHORITY_WEIGHT`, `UTEKE_GRAPH_RERANK_ENABLED`.
  - 10 new unit tests covering signal counting, hub boost, log-saturation,
    score capping, cold-start no-op, disabled-flag no-op, and a <10ms
    latency guard over 5000 edges.
  - Backward compatible: existing strategies are unchanged; `graph` is opt-in.

### Changed

- **Bump sha2 0.10 → 0.11** (supersedes Dependabot PR #364)
  - sha2 0.11 dropped the `LowerHex` impl on the digest output, breaking
    `format!("{:x}", hasher.finalize())` in `engine.rs`.
  - Fix: iterate the digest bytes and format each as `{:02x}`.
  - Unifies the crate on a single sha2 version (uteke-server was already
    on 0.11).

### Added

- **OpenAI + Ollama embedding backends** (#337)
  - New `OpenAiEmbedder` (`crates/uteke-core/src/embed/openai.rs`) — HTTP
    call to `{base_url}/embeddings`, default model `text-embedding-3-small`
    (1536d). Azure OpenAI compatible via `base_url`.
  - New `OllamaEmbedder` (`crates/uteke-core/src/embed/ollama.rs`) — HTTP
    call to `{base_url}/api/embed`, default model `nomic-embed-text` (768d).
  - `[embedding]` config section extended with `api_key`, `base_url`, `dims`.
  - New env vars: `UTEKE_EMBEDDING_BACKEND`, `UTEKE_EMBEDDING_MODEL`,
    `UTEKE_EMBEDDING_API_KEY` (fallback: `OPENAI_API_KEY`),
    `UTEKE_EMBEDDING_BASE_URL`, `UTEKE_EMBEDDING_DIMS`.
  - Dim mismatch detection: opening an existing store with a backend that
    produces a different dims now returns a clear error pointing the user
    at `uteke repair` instead of silently corrupting the index.
  - `reqwest` `json` feature added (always included — no feature flag).
  - 16 new unit tests (backend construction, endpoint normalization, default
    constants, response parsing, config merge + env var precedence).
  - ONNX remains the default — fully backward compatible.

- **Auto-wired memory edges** (#346)
  - New `memory_edges` SQLite table (schema v8) for typed edges between
    memories.
  - Optional `slug` column on memories for `[[slug]]` Wikilink-style
    references.
  - Pattern-based entity extraction on every `remember()` call — zero LLM,
    pure string parsing:
    - `[[slug]]` → `references` edge
    - `@tag` → `tagged_as` edge (most recent memory with that tag)
    - `^<uuid>` → `supersedes` edge
    - `><uuid>` → `replies_to` edge
    - `rel:<type>:<uuid>` (legacy `--meta` form) → `<type>` edge
  - New `uteke edges <id> [--deep N]` CLI subcommand: lists direct edges or
    runs BFS across the edge table.
  - Rewrote `get_related()` to prefer the edge table (indexed SQL) over the
    old O(n) JSON metadata scan. Legacy path retained as fallback.
  - Migration v7→v8 backfills existing `metadata.relationships` JSON entries
    into `memory_edges` rows.
  - 20 new unit tests (extraction patterns, edge roundtrip, BFS cycle safety,
    slug/tag resolution).

### Changed

- Schema version v7 → v8.
- `Memory` struct gains optional `slug: Option<String>` field.
- Clippy: cleaned up pre-existing `else { if .. }` collapse warnings in
  `commands/graph.rs` (3 sites) so `cargo clippy --workspace -- -D warnings`
  now passes cleanly.

## [0.2.0] — 2026-06-14

### Added

- **SQLite knowledge graph storage** (#317)
  - `graph_nodes` + `graph_edges` tables (schema v7)
  - `uteke graph nodes/edges/neighbors/path/query/stats`
  - BFS pathfinding with parent tracking
  - `GraphStore` API: upsert_node, add_edge, find_path, query_relation
- **Structured memory — JSON content** (#293)
  - Auto-detect JSON content, sets `content_type='json'`
  - Schema v6: `content_type TEXT NOT NULL DEFAULT 'text'`
  - Flatten JSON for embedding: `{"name":"Alice"}` → `"name: Alice"`
  - CLI: `--where key=value` filters JSON memories
  - CLI: `--content-format json` pretty-prints JSON output
- **External knowledge import** (#46)
  - `uteke import <file> --tags a,b --format markdown`
  - Auto-detect: `.md`, `.jsonl`, `.txt` from extension or content
  - Markdown: split by headings, each section becomes a memory
  - Text: split by double newline (paragraphs)
  - Stdin: `echo 'text' | uteke import - --tags note`
- **AST-aware code chunking** (#245)
  - Regex-based chunker (zero tree-sitter dependency)
  - Languages: Rust, Go, Python, TypeScript/JS, Dart
  - `detect_language()`, `chunk_code()`, `extract_imports()`
  - Fallback: whole file for unknown languages
- **Hermes plugin integration guide** (#55)
  - `docs/integrations/hermes.md` — complete setup guide
- **Docker quickstart** (#336)
  - `docker-compose.yml` with healthcheck + volume persistence
  - `docs/docker.md` — full Docker guide
  - README Docker section with localhost-only binding
- **Environment variable coverage** (#338)
  - `UTEKE_LOG_LEVEL`, `UTEKE_SERVER_HOST/PORT`
  - `UTEKE_RECALL_MIN_SCORE/STRICT`
  - Resolution: CLI flag > env var > config file > default
  - Invalid values logged as warning

### Changed

- **Schema v7**: graph_nodes + graph_edges tables
- **Schema v6**: content_type column (text vs json)
- `PRAGMA foreign_keys=ON` enabled for cascade deletes

### Fixed

- **Recall `--json` output consistency** — empty results always output `[]`
  instead of `{"results":[]}` when min_score threshold is active

## [0.1.0] — 2026-06-13

### Added

- **Performance benchmark command** (#49)
  - `uteke bench` — generates synthetic memories and benchmarks insert/recall at scale
  - `--counts 100,1000,10000` — configurable memory counts
  - `--json` — machine-readable output
  - Measures: insert ops/sec, recall avg/p95 latency, DB/index size
- **LongMemEval retrieval harness** (#316)
  - `benchmarks/longmemeval/` — evaluates retrieval accuracy vs LongMemEval benchmark
  - Session-level Recall@5/10/50, NDCG@5/10/50
  - Per-question-type breakdown
  - Comparison table vs Mem0/Hindsight
- **Time-travel queries** (#292)
  - `uteke recall --at 2026-06-01T12:00:00Z` — recall memories as they existed at a specific point in time
  - `uteke list --at 2026-06-01T12:00:00Z` — list memories that existed at timestamp
  - Filters by created_at, valid_from/valid_until, deprecated status
  - Server: `/recall` and `/list` accept `"at"` field
- **Pluggable embedding models** (#249)
  - New `Embedder` trait — enables different embedding backends (ONNX, OpenAI, Ollama)
  - `EmbeddingEngine` renamed to `OnnxEmbedder`, implements `Embedder`
  - Config: `[embedding] backend = "onnx"` (default)
  - Lazy backend selection via `embedder_backend` field
- **Room document view** (#306)
  - `uteke room document <room>` — generate structured document from room memories
  - Sections grouped by memory_type: 📋 Decisions, 🔍 Facts, ⚙️ Procedures, 🎨 Preferences, 💬 Context
  - Pinned memories get 📌 section first
  - Server: `POST /room/document`
- **Semantic room recall** (#304)
  - `uteke room recall <room> --query "topic"` — semantic recall within a room
  - `/room/recall` endpoint
- **Room summary** (#305)
  - `uteke room summary <room>` — LLM-free room summary via tag clustering
  - `/room/summary` endpoint
- **Configurable recall threshold** (#252)
  - `uteke recall --min 0.7` — set minimum similarity score
  - `uteke recall --strict` — use 0.7 default threshold
  - `[recall] min_score = 0.7` in config
- **Room-based memory** (#286)
  - `uteke room create/list/add/recall/remove/delete` — full room management
  - Memories can belong to rooms with author attribution
  - `/room/*` endpoints
- **Agent recall optimization** (#181)
  - Recall cache: LRU with TTL (5min, 256 entries) — avoids redundant embedding (~50ms) for repeated queries
  - `uteke recall --context` — formatted output for AI prompt injection
  - Cache metrics in `uteke stats` (hits, misses, hit rate)
  - Auto-invalidation on remember/forget mutations
  - `recall_context()` library API for direct prompt injection
- **Relationship graph layer between memories** (#246)
  - `uteke recall --related --depth N` — follow relationship edges via BFS traversal
  - `uteke remember --meta "rel:supersedes:ID"` — link memories with typed relationships
  - Relationship types: supersedes, contradicts, part_of, references
  - Score decay per depth level (0.8x) to rank direct matches higher
  - No new tables — relationships stored in metadata JSON

### Fixed

- **Recall `--json` output consistency** — empty results now always output `[]`
  instead of `{"results":[]}` when min_score threshold is active. Ensures
  machine consumers (cora-cli, scripts, MCP) can parse output reliably.

### Changed
  - New `memory_tags` junction table for O(log n) tag lookups
  - Schema v5: creates table, populates from existing JSON tags
  - Dual-write: insert/update writes to both JSON column and junction table
  - All tag queries use junction table instead of json_each()
  - Backward compat: JSON `tags` column preserved
- **Smart memory decay and importance scoring** (#247)
  - Composite importance score: 0.3*access + 0.3*recency + 0.2*connectivity + 0.2*pinning
  - `uteke pin <id>` / `uteke unpin <id>` — pin memories so they never decay
  - `uteke importance` — recalculate importance scores for all memories
  - Schema v4: `importance REAL` and `pinned INTEGER` columns
  - Exponential recency decay (half-life: 30 days)
  - Connectivity score from relationship graph (#246)


## [0.0.15] — 2026-06-12

### Changed

- **CLI cold start: ~3s → ~20ms for non-embedding commands** (#185)
  ONNX embedding model is now loaded lazily on first use. Commands like
  `list`, `get`, `stats`, `tags`, `forget`, `namespace`, `aging`, `export`,
  `doctor`, and `verify` start instantly without waiting for model load.
  Commands that need embedding (`remember`, `recall`, `search`) still take
  ~3s on first use per process invocation.
- **Refactor CLI into modular structure** (#131)
  CLI argument definitions extracted to `cli.rs`, logging setup to `logging.rs`.
  main.rs reduced from 449 to ~100 lines for easier maintenance.
- Release workflow now decoupled: crates.io publish runs in parallel with
  builds, GitHub Release only waits for builds. Single platform failure
  no longer blocks release.
- Shell hook scripts inlined into uteke-cli crate for crates.io compatibility.
- Added `.cora.yaml` config and pre-commit hook (Cora v0.5.0).

## [0.0.14] — 2026-06-12


### Security

- Set owner-only file permissions (0700/0600) on database and model directories (#134)
- Add SHA256 checksum verification for downloaded ONNX model files (#134)
- Pin expected model checksums to detect corrupted/tampered downloads

### Added

- Indonesian README translation (README.id.md) with language switcher (#277)
- TLS & Reverse Proxy documentation page (Caddy, Nginx, Cloudflare Tunnel) (#100)
- Crates.io metadata in all Cargo.toml files (#136)

### Changed

- **Server now handles requests concurrently** via thread-per-request (#233)
  Uses `Arc<Mutex<Uteke>>` for safe shared access across threads.
- Contradiction threshold is now a parameter instead of hardcoded 0.65 (#253)
- Rename `euclidean_to_cosine` to `cosine_distance_to_similarity` (#232)
- 9 code quality improvements from Cora scan (#232)

## [0.0.13] — 2026-06-10

### Added

- **FTS5 hybrid search with RRF** — Full-text search (FTS5) as parallel retrieval channel merged with vector search via Reciprocal Rank Fusion (RRF, k=60). New `RecallStrategy` enum: `hybrid` (default), `vector`, `fts5`. FTS5 virtual table auto-created; existing DBs get schema migration v1→v2. Phrase search + token-OR fallback. Deprecated memories excluded from FTS5. 6 new tests (#250, PR #261)
- **Metadata enrichment via CLI flags** — `--entity`, `--category`, `--meta key:value,...` on `remember`. Post-filter on `recall` and `list` by `--entity` and `--category`. `parse_meta_pairs()` with auto type detection (string/number/bool). JSON output includes metadata when present (#251, PR #262)
- **Concurrent reads via RwLock** — `Mutex<VectorIndex>` → `RwLock<VectorIndex>` for read-heavy workload. Multiple concurrent recalls share read lock. Embedder remains `Mutex` (ONNX tokenizer requires `&mut self`) (#209, PR #260)

### Fixed

- **Vector index consistency** — Atomic save for `.keys` sidecar file (temp + rename). `insert()` and `build()` now return `Result` for error propagation (#139, PR #263)
- **FTS5 BM25 score conversion** — Negative unbounded BM25 values were always clamped to 0.0. Fixed to proper sigmoid-based normalization (PR #264)
- **RRF normalization** — `.min(1.0)` → `.clamp(0.0, 1.0)` with clearer math (PR #264)
- **`memories.remove().unwrap()`** — Replaced with `.expect()` for meaningful panic message (PR #264)
- **Server-mode metadata support** — `remember` via HTTP API now includes entity, category, and meta in request body (PR #264)
- **Clippy `collapsible_else_if`** — 2 pre-existing warnings fixed (PR #260)

### Changed

- **Repository transferred** — `ajianaz/uteke` → `codecoradev/uteke`. All references updated across 16 files
- **Cora Review CI** — switched from local Infisical OIDC action to `codecoradev/cora-review-action@v1` with GitHub Secrets. Removed `.cora.yaml` project config
- **README simplified** — 400 → 97 lines. Detailed content moved to VitePress docs (`docs/architecture.md`, `docs/cli-reference.md`, etc.)
- **Roadmap cleaned** — consolidated old versions, removed speculative Phase B/C phases
- **CONTRIBUTING.md** — added Cora CLI integration docs, CI checks table, architecture updated to 3 crates, Key Design Decisions section
- **AGENT.md** — new file with persistent AI agent context: critical rules, architecture, lessons learned, proven workflow
- **docs/architecture.md** — new VitePress page with system overview, data flow diagrams, performance benchmarks, design decisions
- **docs/roadmap.md** — v0.0.12 section added, old versions consolidated, "What's Next" list
- **Star History chart** added to README (cora-cli + uteke)

## [0.0.12] — 2026-06-07

### Fixed

- **TOCTOU race in tag operations** — `rename_tag` and `delete_tag` now start transaction before SELECT, preventing lost updates from concurrent writers (#235)
- **TOCTOU race in aging/prune** — `aging_cleanup` and `prune` now delete by specific IDs instead of re-querying by criteria, preventing vector index orphans (#235)
- **bulk_forget_* lock order** — All 3 bulk delete methods now acquire index lock before SQLite delete, matching the pattern from `forget()` (#236)
- **Server 500 leaks internals** — 500 responses now return generic "Internal server error" to client; full error logged server-side (#237)
- **Server JSON fallback** — `json_response` fallback now uses `serde_json::json!` instead of `format!`, preventing broken JSON (#237)
- **Atomic write tmp naming** — Temp files now named `filename.tmp` instead of fragile extension swapping (#238)

### Added

- **`Store::delete_by_ids()`** — New method for atomic batch deletion by specific IDs

## [0.0.11] — 2026-06-07

### Fixed

- **[CRITICAL] Timestamp format mismatch** — Aging/pruning queries never matched because SQLite `datetime('now')` format differs from stored RFC3339 timestamps. Now computes cutoffs in Rust using `chrono` (#221)
- **Namespace=None inconsistency** — Tag operations (`tags_with_counts`, `rename_tag`, `delete_tag`, `count_by_tag`) treated `None` as "default" namespace instead of "all namespaces". Now consistent with `unique_tags` behavior (#222)
- **Non-atomic model file write** — Model downloads now use atomic write (`.tmp` + rename) to prevent corrupt files on crash. Cleans up leftover `.tmp` files on startup (#225)
- **`uteke_home()` panic** — Replaced `.expect()` with `Result` return type to prevent crashes in minimal Docker/CI environments (#226)
- **Server path matching** — `DELETE /forget` now uses exact path match, preventing false matches on `/forgetful` etc. (#228)
- **Query param parsing** — Use `splitn(2, '=')` to preserve values containing `=` (#228)
- **Missing CLI arg value** — `--host`/`--port` without value now prints error instead of silently ignoring (#228)
- **404 path reflection** — Generic "Not found" message instead of echoing request path (#228)
- **SQLite/index inconsistency** — `forget()` now acquires index lock before SQLite delete to narrow the inconsistency window (#231)
- **Memory type validation** — `remember_typed()` now validates `memory_type` against known variants (#229)

### Added

- **Security scanning workflow** — New `security.yml` CI workflow with `cargo audit` + Trivy filesystem scan. Runs on push, PRs, and daily schedule (#177, #220)
- **quinn-proto update** — Updated to v0.11.14 fixing CVE-2026-31812 (DoS via crafted QUIC packet)
- **`Error::Generic` variant** — New error type for general-purpose errors

### Changed

- **`uteke_home()` returns `Result`** — All callers updated to handle potential failure

## [0.0.10] — 2026-06-07

### Fixed

- **Safe slice for deprecated IDs** — `dep_id.get(..8).unwrap_or(dep_id)` prevents panic on short IDs (#192)
- **Index lock before SQLite write** — Acquire vector index lock before any SQLite writes so lock failures are detected early, preventing false errors (#191)
- **HTTP status checking** — Server proxy now validates response status codes, returning proper error messages instead of silently accepting failures (#193)
- **Aging cleanup filter** — `cleanup_aged` now includes `deprecated = 0` filter matching `find_aged` criteria (#189)
- **Schema migration transactions** — Each migration step + version stamp wrapped in SQLite transaction (#188)
- **Batch bulk deletes** — Replace N individual DELETE statements with single batched query for better performance (#190)

### Changed

- **Store module split** — `store.rs` (2,065 LOC) split into 8 focused modules: schema, crud, tags, aging, bulk, vector, types, store (#179)
- **Commands module split** — `commands.rs` (820 LOC) split into 9 per-command modules (#180)
- **SQLite-first dual-write** — `remember()` now writes to SQLite before vector index, matching `forget()` pattern (#182)
- **Embedding docs corrected** — All docs now correctly state 768d (not 256d) for EmbeddingGemma (#183)
- **Shell hook guards** — Bash `PROMPT_COMMAND` and Zsh `chpwd_functions` now have idempotency guards (#143)
- **Hermes branding removed** — All product-specific branding replaced with generic names; only `--namespace` examples remain (#178)

## [0.0.9] — 2026-06-07

### Changed

- **Website migrated to VitePress** — SvelteKit (3,750 LOC, 10 deps) → VitePress (1,300 LOC markdown, 2 deps) (#194)
  - Built-in full-text search (previously missing)
  - Build time: ~15s → ~6s
  - Content now editable via markdown
  - Brand theme (amber/dark) preserved

## [0.0.8] — 2026-06-04

### Added

- **Architecture: module split** — `lib.rs` (1471→352) and `main.rs` (1538→422) broken into focused modules: `operations`, `maintenance`, `consolidate`, `error`, `types`, `import_export`, `commands`, `init`, `output`, `bench`
- **Input validation** — Max content 10K chars, max 20 tags, max server payload 1MB (#132)
- **Binary checksums** — SHA256 checksums in release artifacts + `verify-checksums` subcommand (#134)
- **Schema versioning** — `schema_version` table + migration framework for future DB upgrades (#138)
- **Error handling rewrite** — `Error` enum with sanitized user-friendly messages, ~90 call sites migrated from raw rusqlite/usearch/ONNX errors (#144)
- **Python wrapper expansion** — 7→21 methods covering all CLI commands, namespace support, type hints, Google-style docstrings (#137)
- **Memory benchmark** — `memory-bench` binary for library-level timing across dataset sizes (#49)
- **Memory consolidation** — `consolidate` command to find and merge near-duplicate memories
- **Import/Export** — JSONL-based memory backup and restore via `import` / `export` commands

### Changed

- **Contradiction detection** — Now read-only during check; deprecation happens after new memory is safely persisted (prevents data loss on insert failure) (#139)
- **README** — v0.0.8 badge, Design Philosophy section, Performance benchmarks

### Fixed

- **Deadlock in `check_contradiction`** — Mutex re-acquire pattern fixed by separating read-only check from mutation (#139)

### Security

- **Error sanitization** — Internal error details (file paths, SQL, model names, ONNX internals) no longer exposed to users (#144)

## [0.0.7] — 2026-06-02

### Added

- **Tag storage: `json_each()` queries** — All 8 tag query methods refactored from `LIKE '%\"tag\"%'` to `json_each()` for exact matching and performance (#120)
- **Config wiring: tier thresholds** — `TierConfig` struct with configurable `hot_days`, `warm_days`, `hot_boost`; `Uteke::open_with_tier()` accepts custom config (#127)
- **Test coverage: 34 → 94 tests** — Comprehensive tests for store, lib, and config modules (#129)
- **Config tests** — 7 new tests for `merge_from_file`, `expand_tilde`, `set_namespace_in_toml` (#129)

### Changed

- **`MemoryTier::from_last_accessed()`** — Now accepts `hot_days` and `warm_days` parameters (was hardcoded 7/30)
- **`tags_with_counts()`** — N+1 query pattern replaced with single `GROUP BY` via `json_each()`
- **`unique_tags()`** — SQL returns individual tag values directly (no in-Rust JSON parsing)
- **`tier_counts()` and `bulk_delete_cold()`** — Now accept configurable threshold parameters

### Fixed

- **Tag substring false positives** — Tag `"rust"` no longer matches memory tagged `"rustacean"`
- **README configuration docs** — Fixed config search paths, removed non-existent `--config` flag, corrected TOML format (#128)

## [0.0.6] — 2026-06-02

### Fixed

- **JSON output omits embedding vector** — `Memory.embedding` now uses `#[serde(skip_serializing, default)]`
  - Reduces JSON response size by ~3KB per memory
  - Embeddings are populated programmatically via ONNX, not from JSON
- **`import()` now persists vector index** — previously imported memories were lost on restart because the index was never saved
- **CI: Node.js 24 enforcement** — added `FORCE_JAVASCRIPT_ACTIONS_TO_NODE24` to all workflows
- **Docker: non-root container** — added `USER uteke` directive (uid/gid 1000) with owned `/data` directory
- **CI: removed unused `musl-tools`** install — targets are glibc only

### Added

- **Dependabot** — automated dependency updates for cargo, GitHub Actions, and Docker

## [0.0.5] — 2026-06-01

### Added

- **UTEKE_HOME environment variable** — single env var to override all `dirs::home_dir()` paths
  - Affects: database path (`uteke.db`), vector index (`uteke_index.usearch`), model cache (`models/`)
  - Default: `$HOME/.uteke` when not set
  - Essential for Docker volume mounts and custom data directories
- **Server reads uteke.toml config** — `uteke-serve` now respects configuration file
  - Reads `[server]` section: `host`, `port`
  - Default host changed to `0.0.0.0` (was `127.0.0.1`) for Docker/network compatibility
  - Config loaded at startup, printed to logs
- **Smart server fallback** — CLI auto-falls back to local mode for server-unsupported commands
  - Commands not yet available via HTTP API gracefully fall back to local execution
  - No more error when `server.enabled = true` and command lacks server endpoint
- **API parity — expanded remember endpoint** — `POST /remember` now accepts all CLI fields
  - `memory_type`, `detect_contradiction`, `valid_from`, `valid_until` parameters
  - Returns contradiction detection result when enabled
- **GET /memory endpoint** — retrieve single memory by ID via `GET /memory?id=<id>`
- **DELETE /forget bulk operations** — `DELETE /forget?all=true&cold=true` for mass deletion
- **Multi-stage Dockerfile** — production-ready Docker image for `uteke-serve`
  - Base: `debian:bookworm-slim` (glibc/ONNX compatible)
  - Model baked into image at build time (~208MB total)
  - Non-root user, health check endpoint, configurable via env vars
- **Docker image CI** — automatic build and push to GHCR on release
  - Multi-platform: `linux/amd64` + `linux/arm64`
  - Buildx with cache, tags: `latest` + version tag
- **Release notes from CHANGELOG.md** — dynamic extraction via `awk` (no hardcoded notes)

### Changed

- Server default host: `127.0.0.1` → `0.0.0.0` (Docker/network accessible)
- Cora review action: hardcoded version → `latest` (auto-updates)

### Fixed

- Pre-existing format issue: `.to_string_lossy().to_string()` chain cleaned up

## [0.0.4] — 2026-05-31

### Added

- **Daemon/server mode** — `uteke-serve` for persistent HTTP API (new `uteke-server` crate)
  - Endpoints: `/health`, `/remember`, `/recall`, `/search`, `/list`, `/forget`, `/stats`, `/namespaces`
  - CORS enabled for browser/extension access
  - Graceful shutdown (SIGINT)
  - Warm recall: **~21ms** vs CLI cold start ~980ms (45x faster)
  - Configuration via `[server]` section in `uteke.toml`
- **CLI auto-routes to server** — CLI detects running server and routes commands via HTTP
  - Transparent fallback to local store if server is not running
  - Config: `[server] enabled = true` in `uteke.toml`
  - Latency: recall 21ms, stats 34ms, remember 32ms (via server)
- **Namespace switching & defaults** — `uteke namespace list/stats/switch`
  - Layered resolution: CLI flag > env `UTEKE_NAMESPACE` > config > default
  - Config persistence in `uteke.toml` under `[store]`
  - `uteke namespace switch <name>` sets default namespace
- **Auto-forget & temporal facts** — contradiction detection and time-bounded memories
  - `--detect-contradiction` flag on `remember` — detects conflicting memories (threshold 0.65)
  - `--type` flag: fact, procedure, preference, decision, context
  - `--valid-from` / `--valid-until` for temporal facts
  - `uteke prune --ttl N --dry-run` — remove deprecated/expired memories
  - DB migration: `deprecated`, `valid_from`, `valid_until`, `memory_type` columns
- **Consolidation & deduplication** — `uteke consolidate --threshold 0.90 --dry-run`
  - O(n²) cosine similarity pairwise comparison
  - Merges duplicates: keeps newer memory, removes older
  - `SimilarPair` and `ConsolidationResult` types
- **Bulk operations** — mass delete by tag, cold tier, or all
  - `forget --tag <tag>`, `forget --cold`, `forget --all`
  - Confirmation flags: `--confirm` or `--dry-run`
- **CI: Cora AI code review** — automated PR review via composite action

### Changed

- Version bumped from 0.0.3 → 0.0.4
- Embedding model confirmed: embeddinggemma-q4 (256 dim)
- Contradiction threshold calibrated at 0.65 for small embedding models
- Consolidate default threshold 0.90 (recommend 0.60-0.70 for small models)

### Stress Test Results

| Test Suite | Operations | Result |
|---|---|---|
| CLI cold start (92 ops) | 92/92 | ✅ (avg ~950ms/op) |
| Server warm (112 ops) | 112/112 | ✅ (avg ~35ms/op) |
| Full functional retest | 15 phases | ✅ All pass |

## [0.0.3] — 2026-05-30

### Added

- **Graceful shutdown** — SIGINT (Ctrl+C) handler via `ctrlc` crate
  - Saves usearch index to disk before exit
  - Prevents index corruption on interrupt
- **File logging with daily rotation** — via `tracing-appender`
  - Logs written to `~/.uteke/logs/uteke.log`
  - Automatic daily rotation (`uteke.log.YYYY-MM-DD`)
  - Non-blocking async writer
- **Configuration file** — `uteke.toml` with layered resolution
  - Search order: `./uteke.toml` → parent dirs → `~/.config/uteke/uteke.toml` → defaults
  - Configurable: `store_path`, `log_level`, `log_dir`, `default_namespace`
  - New `--config` flag to override config file path
- **Tag management commands** — `tags list`, `tags rename`, `tags delete`
  - `tags list [--by-count]` — list all tags with usage counts
  - `tags rename <old> <new>` — rename tag across all memories
  - `tags delete <tag>` — remove tag from all memories
- **`--tags` filter for search** — filter search results by tags
  - `uteke search "query" --tags "rust,cli"`
- **Memory aging with auto-cleanup** — `aging status`, `aging preview`, `aging cleanup`
  - `aging status` — show hot/warm/cold/never-accessed breakdown
  - `aging preview --days N` — preview memories older than N days
  - `aging cleanup --days N [--confirm]` — delete stale memories
- **Shell hook for auto-context loading** — `hook install`
  - Supports bash, zsh, fish
  - Walks up from cwd to find `.uteke/uteke.db`
  - Auto-loads project-scoped context on shell init
  - Shell scripts loaded via `include_str!` from canonical files
  - `SupportedShell` enum for parse-time shell validation
- **Node.js 24** — CI upgraded from Node.js 20 → 24

### Changed

- Version bumped from 0.0.2 → 0.0.3

### Stress Test Results (50 memories)

| Phase | Result | Time |
|---|---|---|
| WRITE (50 memories) | 50/50 ✅ | 49.6s (~1.0/s) |
| RECALL (5 queries) | 5/5 ✅ | 4.8s |
| SEARCH (5 queries) | 5/5 ✅ | 4.7s |
| EXPORT/IMPORT | 51/51 ✅ | - |
| TAGS (list/rename/delete) | ✅ | - |
| AGING | ✅ | - |
| VERIFY + DOCTOR | ✅ All pass | - |
| CLEANUP (50 delete) | 50/50 ✅ | 50.2s |

## [0.0.2] — 2026-05-29

### Added

- **Website** — https://github.com/codecoradev/uteke (SvelteKit 5 + Tailwind)
  - Landing page, docs, roadmap
  - Auto-deploy via CF Pages + Infisical OIDC
- **Release matrix** — 4 platforms: Linux x64, Linux ARM64, macOS ARM64, Windows x64
- **Persistent vector index** — replaced in-memory HNSW with usearch (persistent HNSW)
  - Cold start: loads from disk (~5ms) instead of rebuilding from SQLite (~5s at 10K memories)
  - Incremental delete: `remove()` in ~0.1ms instead of full index rebuild
  - Index persisted as `uteke_index.usearch` + `uteke_index.keys` sidecar
  - Auto-migration: builds usearch index from SQLite on first load
- **Multi-agent namespaces** — isolated memory spaces per agent
  - `--namespace` global flag on all commands
  - SQLite `namespace` column with index
  - Auto-migration of existing databases (zero data loss)
  - Each namespace is fully isolated: recall, search, list, stats scoped
  - Default namespace: `"default"` (backward compatible)
- **Tiered memory** — access-based scoring with Hot/Warm/Cold tiers
  - `access_count` and `last_accessed` tracked per memory
  - Hot memories (accessed within 7 days) get +0.1 score boost in recall
  - Warm (30 days) and Cold (>30 days) tiers for visibility
  - `uteke stats` shows tier breakdown: 🔥 Hot / 🟡 Warm / ❄️ Cold
  - Auto-migration: columns added to existing databases
- **Health check commands** — `doctor`, `verify`, `repair`
  - `uteke doctor` — checks SQLite DB, usearch index, embedding model, consistency
  - `uteke verify` — compares DB count vs index count
  - `uteke repair` — rebuilds usearch index from SQLite
  - All support `--json` output

### Changed

- **License:** MIT → Apache 2.0
- **Vector index:** HNSW (in-memory) → usearch (persistent, incremental)
- **Delete:** rebuild-based → incremental `remove()` + save
- **Startup:** rebuild from SQLite → `restore()` from disk
- **Binary size:** 26MB (v0.0.1) → 28MB (v0.0.2, +usearch)
- **CI:** only runs on PR to develop and push to main (eliminates duplicate runs)
- **Release:** versioned artifact filenames (`uteke-{version}-{target}.tar.gz`)
- **CI secrets:** Infisical OIDC for CF Pages deploy (website workflow)

### Removed

- Old deps: `hnsw`, `rand_pcg`, `space` (replaced by `usearch`)
- macOS Intel (`x86_64-apple-darwin`) from release matrix
- Windows ARM64 (`aarch64-pc-windows-msvc`) from release matrix (numkong incompatibility)

### Docs

- **INSTALL.md:** Windows setup guide (pre-built + build from source)
- **CONTRIBUTING.md:** HNSW → usearch references updated
- **README:** architecture table, tiered memory, health check commands

## [0.0.1] — 2026-05-29

### Added

- **Core memory engine** — store, recall, search, forget, list, get operations
- **Semantic search** — vector similarity using HNSW index with cosine scoring
- **ONNX embedding** — EmbeddingGemma Q4 model (768d), auto-downloaded on first run
- **SQLite storage** — embedded database with indexed tags and metadata
- **CLI** — full command-line interface with clap
  - `remember` — store memories with optional tags
  - `recall` — semantic search with `--limit` and tag filter
  - `search` — keyword text search
  - `list` — paginated listing with `--tag` filter
  - `get` — retrieve single memory by ID
  - `forget` — delete memory by ID
  - `stats` — show store statistics
  - `completions` — generate shell completions (bash, zsh, fish)
- **JSON output** — `--json` flag on all commands for machine-readable output
- **Python wrapper** — zero-dependency `UtekeMemory` class (stdlib only, Python 3.8+)
- **Custom store path** — `--store` flag to override default `~/.uteke` location
- **Verbose logging** — `--verbose` flag for debug output
- **CI pipeline** — GitHub Actions with check, fmt, clippy, test, build jobs
- **Workspace structure** — `uteke-core` library + `uteke-cli` binary crates
- **No unsafe code** — `unsafe_code = "forbid"` in workspace lints

### Technical Details

- **Embedding model:** onnx-community/embeddinggemma-300m-ONNX (Q4 quantized, 768 dimensions)
- **Vector index:** HNSW with configurable ef and k parameters
- **Storage:** SQLite via rusqlite (bundled) with WAL mode
- **Tokenization:** HuggingFace tokenizers crate
- **Binary name:** `uteke`
- **Minimum Rust version:** 1.75+

[Unreleased]: https://github.com/codecoradev/uteke/compare/v0.21.0...HEAD
[0.21.0]: https://github.com/codecoradev/uteke/compare/v0.20.1...v0.21.0
[0.20.1]: https://github.com/codecoradev/uteke/compare/v0.20.0...v0.20.1
[0.20.0]: https://github.com/codecoradev/uteke/compare/v0.19.1...v0.20.0
[0.19.1]: https://github.com/codecoradev/uteke/compare/v0.19.0...v0.19.1
[0.19.0]: https://github.com/codecoradev/uteke/compare/v0.18.1...v0.19.0
[0.18.1]: https://github.com/codecoradev/uteke/compare/v0.18.0...v0.18.1
[0.18.0]: https://github.com/codecoradev/uteke/compare/v0.17.0...v0.18.0
[0.17.0]: https://github.com/codecoradev/uteke/compare/v0.16.0...v0.17.0
[0.16.0]: https://github.com/codecoradev/uteke/compare/v0.15.0...v0.16.0
[0.15.0]: https://github.com/codecoradev/uteke/compare/v0.14.3...v0.15.0
[0.14.3]: https://github.com/codecoradev/uteke/compare/v0.14.2...v0.14.3
[0.14.2]: https://github.com/codecoradev/uteke/compare/v0.14.1...v0.14.2
[0.14.1]: https://github.com/codecoradev/uteke/compare/v0.14.0...v0.14.1
[0.14.0]: https://github.com/codecoradev/uteke/compare/v0.13.2...v0.14.0
[0.13.2]: https://github.com/codecoradev/uteke/compare/v0.13.1...v0.13.2
[0.13.1]: https://github.com/codecoradev/uteke/compare/v0.13.0...v0.13.1
[0.13.0]: https://github.com/codecoradev/uteke/compare/v0.12.0...v0.13.0
[0.12.0]: https://github.com/codecoradev/uteke/compare/v0.11.0...v0.12.0
[0.11.0]: https://github.com/codecoradev/uteke/compare/v0.10.3...v0.11.0
[0.10.3]: https://github.com/codecoradev/uteke/compare/v0.10.2...v0.10.3
[0.10.2]: https://github.com/codecoradev/uteke/compare/v0.10.1...v0.10.2
[0.10.1]: https://github.com/codecoradev/uteke/compare/v0.10.0...v0.10.1
[0.10.0]: https://github.com/codecoradev/uteke/compare/v0.9.1...v0.10.0
[0.9.1]: https://github.com/codecoradev/uteke/compare/v0.9.0...v0.9.1
[0.9.0]: https://github.com/codecoradev/uteke/compare/v0.8.0...v0.9.0
[0.8.0]: https://github.com/codecoradev/uteke/compare/v0.7.3...v0.8.0
[0.7.3]: https://github.com/codecoradev/uteke/compare/v0.7.2...v0.7.3
[0.7.2]: https://github.com/codecoradev/uteke/compare/v0.7.1...v0.7.2
[0.7.1]: https://github.com/codecoradev/uteke/compare/v0.7.0...v0.7.1
[0.7.0]: https://github.com/codecoradev/uteke/compare/v0.6.7...v0.7.0
[0.6.7]: https://github.com/codecoradev/uteke/releases/tag/v0.6.7
[0.6.6]: https://github.com/codecoradev/uteke/releases/tag/v0.6.6
[0.6.5]: https://github.com/codecoradev/uteke/releases/tag/v0.6.5
[0.6.4]: https://github.com/codecoradev/uteke/releases/tag/v0.6.4
[0.6.3]: https://github.com/codecoradev/uteke/releases/tag/v0.6.3
[0.6.2]: https://github.com/codecoradev/uteke/releases/tag/v0.6.2
[0.6.1]: https://github.com/codecoradev/uteke/releases/tag/v0.6.1
[0.6.0]: https://github.com/codecoradev/uteke/releases/tag/v0.6.0
[0.5.0]: https://github.com/codecoradev/uteke/releases/tag/v0.5.0
[0.4.3]: https://github.com/codecoradev/uteke/releases/tag/v0.4.3
[0.4.2]: https://github.com/codecoradev/uteke/releases/tag/v0.4.2
[0.4.1]: https://github.com/codecoradev/uteke/releases/tag/v0.4.1
[0.4.0]: https://github.com/codecoradev/uteke/releases/tag/v0.4.0
[0.3.2]: https://github.com/codecoradev/uteke/releases/tag/v0.3.2
[0.3.1]: https://github.com/codecoradev/uteke/releases/tag/v0.3.1
[0.3.0]: https://github.com/codecoradev/uteke/releases/tag/v0.3.0
[0.2.1]: https://github.com/codecoradev/uteke/releases/tag/v0.2.1
[0.2.0]: https://github.com/codecoradev/uteke/releases/tag/v0.2.0
[0.1.0]: https://github.com/codecoradev/uteke/releases/tag/v0.1.0
[0.0.15]: https://github.com/codecoradev/uteke/releases/tag/v0.0.15
[0.0.14]: https://github.com/codecoradev/uteke/releases/tag/v0.0.14
[0.0.13]: https://github.com/codecoradev/uteke/releases/tag/v0.0.13
[0.0.12]: https://github.com/codecoradev/uteke/releases/tag/v0.0.12
[0.0.11]: https://github.com/codecoradev/uteke/releases/tag/v0.0.11
[0.0.10]: https://github.com/codecoradev/uteke/releases/tag/v0.0.10
[0.0.9]: https://github.com/codecoradev/uteke/releases/tag/v0.0.9
[0.0.8]: https://github.com/codecoradev/uteke/releases/tag/v0.0.8
[0.0.7]: https://github.com/codecoradev/uteke/releases/tag/v0.0.7
[0.0.6]: https://github.com/codecoradev/uteke/releases/tag/v0.0.6
[0.0.5]: https://github.com/codecoradev/uteke/releases/tag/v0.0.5
[0.0.4]: https://github.com/codecoradev/uteke/releases/tag/v0.0.4
[0.0.3]: https://github.com/codecoradev/uteke/releases/tag/v0.0.3
[0.0.2]: https://github.com/codecoradev/uteke/releases/tag/v0.0.2
[0.0.1]: https://github.com/codecoradev/uteke/releases/tag/v0.0.1
