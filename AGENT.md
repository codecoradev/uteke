# Uteke — Agent Context

> This file is permanent context for AI agents working in this repository. Read it fully before you start coding.

## Project Overview

**Uteke** is a local-first semantic memory engine for AI agents. Single Rust binary, fully offline, ~30ms recall. No API key, Docker, or cloud service needed.

- **Repo:** `codecoradev/uteke` (remote GitHub), local clone
- **Version:** 0.18.2
- **License:** Apache 2.0
- **Main branches:** `develop` (default branch, all PRs go here), `main` (release mirror)

## Architecture

### Workspace Crates (6 crates)

| Crate | Path | Purpose |
|-------|------|---------|
| `uteke-privacy` | `crates/uteke-privacy/` | Library — secret detector and redactor (regex only, no IO), shared with tole; re-exported by `uteke-core` |
| `uteke-core` | `crates/uteke-core/` | Library — storage, embedding, vector search, FTS5, operations |
| `uteke-cli` | `crates/uteke-cli/` | CLI binary — clap commands, JSON output, server proxy |
| `uteke-server` | `crates/uteke-server/` | HTTP server — persistent daemon for fast agent access |
| `uteke-mcp` | `crates/uteke-mcp/` | MCP server — JSON-RPC for AI tool integration |
| `docgen` | `crates/docgen/` | Dev tool — regenerates `docs/api-reference.md` from server routes (CI enforces freshness) |

### Module Structure

```
crates/uteke-core/src/
├── lib.rs              # Uteke struct — main public API
├── operations.rs       # High-level ops (remember, recall, search, forget, etc.)
├── error.rs            # Error enum, sanitized messages
├── consolidate.rs      # Memory consolidation (cosine dedup)
├── maintenance.rs      # Doctor, verify, repair
├── import_export.rs    # JSONL import/export
├── embed/
│   ├── mod.rs          # Embedder struct — ONNX inference
│   └── engine.rs       # Engine trait + ONNX implementation
└── memory/
    ├── mod.rs          # Module re-exports
    ├── store.rs        # Store struct — SQLite operations
    ├── vector.rs       # VectorIndex — usearch HNSW + RwLock
    ├── fts5.rs         # FTS5 full-text search + RRF fusion
    ├── schema.rs       # Schema versioning + migrations
    ├── crud.rs         # CRUD operations (insert, get, update, delete)
    ├── types.rs        # Type definitions (Memory, RecallResult, RecallStrategy, etc.)
    ├── tags.rs         # Tag operations (json_each queries)
    ├── aging.rs        # Aging tier operations
    ├── bulk.rs         # Bulk delete operations
    └── vector.rs       # Vector index management

crates/uteke-cli/src/
├── main.rs             # Entry point (logging, config, dispatch)
├── cli.rs              # Clap structs + enums (Cli, Commands, etc.)
├── config.rs           # Config file loading (uteke.toml)
├── logging.rs          # Console + daily file appender setup
├── output.rs           # Print helpers (human + JSON formatters)
├── init.rs             # Agent init (pi, claude, cursor, copilot, codex)
├── bench.rs            # Benchmark helpers
└── commands/
    ├── mod.rs           # Command dispatch
    ├── remember.rs      # --entity, --category, --meta flags
    ├── recall.rs        # --entity, --category filter, hybrid search
    ├── list.rs          # --entity, --category filter
    ├── server.rs        # HTTP proxy to uteke-serve
    └── ...              # Other per-command modules

crates/uteke-server/src/
└── main.rs             # Actix-web server
```

### Key Components

| Component | Technology | Details |
|-----------|------------|---------|
| Vector Index | usearch v2.25.3 | Persistent HNSW, `RwLock` for concurrent reads |
| Full-Text Search | SQLite FTS5 | Virtual table, phrase + token-OR fallback |
| Hybrid Search | RRF (k=60) | Reciprocal Rank Fusion merges vector + FTS5 results |
| Storage | SQLite (rusqlite) | WAL mode, schema v15 |
| Embedding | EmbeddingGemma Q4 ONNX | 768d vectors, `Mutex` (ONNX tokenizer needs `&mut self`) |
| CLI | clap v4 | Standard Rust CLI |
| Server | actix-web | CORS enabled, ~42ms warm recall |
| MCP | JSON-RPC over stdin/stdout | 5 tools: remember, recall, list, forget, stats |
| Embedder Trait | `Box<dyn Embedder>` | Pluggable: ONNX (default), future: OpenAI, Ollama |

### Schema Versioning

- `schema_version` table with integer counter
- Current: **v15** (room↔document junction table — #689)
- Auto-migration on upgrade, zero data loss

---

## Onboarding Flow (`uteke onboard`)

The `onboard` command is the front door for new users. It lives in
`crates/uteke-cli/src/onboard.rs` and is dispatched early in `main.rs` (like
`init` and `completions` — no store open needed).

### Flow Steps

1. **Detect install** — `which::which("uteke")` checks PATH
2. **Check store** — looks for `~/.uteke/uteke.db`
3. **Pick agent** — hermes, claude, cursor, pi, opencode (or custom name)
4. **Pick integration mode** — tool (manual) vs memory-provider (auto recall + extraction)
5. **Pick namespace** — for multi-agent isolation
6. **Feature toggles** — ON/OFF for: Aging, Auto-maintenance, Graph rerank, Salience boost, Recency boost, Server mode
7. **Write config** — generates `~/.uteke/uteke.toml` with selections
8. **Run `uteke init`** — calls `crate::init::run_init()` directly (no subprocess)
9. **Feature showcase** — prints all uteke commands grouped by category

### Non-interactive mode

`uteke onboard --yes --agent hermes --namespace default` skips all prompts.

### Adding new toggleable features

Add an entry to `FEATURE_TOGGLES` in `onboard.rs` and a matching line in
`write_config()` that maps the toggle to a TOML key.

---

## Critical Rules — MUST FOLLOW

### 1. Always `cargo fmt` Before Commit

CI runs `cargo fmt --check` and **will fail** if there are formatting issues. A single space or newline mistake is enough to fail the PR.

```bash
# ALWAYS run before commit
cargo fmt
```

### 2. Run Cora Review Locally Before Push

Cora CLI has found **real bugs** in this project (BM25 score always 0, RRF normalization wrong, metadata missing in server mode). Don't wait for CI.

```bash
cora review --base origin/develop --format text
```

If Cora finds error-level issues, **fix first** before pushing.

### 3. Clippy = Error

CI runs `cargo clippy -- -D warnings`. All warnings are treated as errors.

```bash
cargo clippy --workspace --all-targets -- -D warnings
```

### 4. Branch Protection & GitFlow

#### GitFlow (CRITICAL — read carefully)

```
feature branch → PR → develop (default branch)
                       ↓
              PR develop → main (saat rilis)
                       ↓
              tag vX.Y.Z dari main commit
                       ↓
              release workflow auto-publish
```

**Rules:**
- `develop` is the **default branch**. All development work goes here via PR.
- `main` is a **release mirror**. It only receives updates via PR from develop.
- **Never** push directly to main. **Never** PR directly to main (except develop→main).
- **Before tagging**: merge develop → main via PR FIRST. Then tag from main.
- Tag must point to a commit **on main**, not develop.
- Release workflow has `verify-main` job that aborts if tag is not on main.

#### `main` branch
- PR required (no direct push) — **enforce_admins: true**
- `allow_force_pushes: false`
- `required_linear_history: true`
- `allow_deletions: false`
- Required checks: Build, Check, Clippy, Format, Test

#### `develop` branch
- All changes via PR — no direct push
- Required checks: Build, Check, Clippy, Format, Test, Cora Review, Cargo Audit, Trivy FS Scan

### 5. Release Process

**Prerequisite:** All milestone issues closed, docs updated.

#### Release Branch Checklist

When creating a release branch (`release/vX.Y.Z`), these changes MUST be in the branch:

1. **Version bump** — `Cargo.toml` `[workspace.package].version` → new version
2. **Inter-crate version pins** — every `crates/*/Cargo.toml` that references workspace crates must match the new version
3. **CHANGELOG.md** — move entries from `[Unreleased]` to `[X.Y.Z] — YYYY-MM-DD`, add empty `[Unreleased]`
4. **AGENT.md** — update version string + any stale references (schema version, etc.)
5. **README.md / README.id.md** — version badge if applicable

#### Release Flow

```bash
# 1. Create release branch from develop with version bump + CHANGELOG + AGENT.md
# 2. PR release/vX.Y.Z → develop, merge
# 3. PR develop → main, merge
# 4. Tag from main commit:
git checkout main
git pull origin main
git tag vX.Y.Z -m "vX.Y.Z — Description"
git push origin vX.Y.Z
# 5. Release workflow auto-builds: binaries, crates.io, Docker, GitHub Release
```

**Never tag without merging develop → main first.**
The `verify-main` CI job will abort the release if the tag is not on main.

### 6. Never `.unwrap()` in Production Code

Use `.expect("clear message")` or `if let` / `match` patterns. `.unwrap()` without context makes debugging impossible if it panics.

```rust
// ❌ Don't
memories.remove(0).unwrap()

// ✅ Correct
memories.remove(0).expect("guaranteed by prior count check")

// ✅ Better
if let Some(memory) = memories.into_iter().next() { ... }
```

### 7. Atomic File Writes

For all file I/O that writes important data (index, config, model), use this pattern:

```rust
// Write to .tmp first, then rename (atomic on POSIX)
let tmp_path = path.with_extension("tmp");
fs::write(&tmp_path, &data)?;
fs::rename(&tmp_path, &path)?;
```

### 8. SQLite-First Dual-Write Pattern

- `remember()`: Write to SQLite **first**, then vector index
- `forget()`: Acquire index lock **first**, then SQLite delete
- This pattern prevents inconsistency between DB and index

### 9. Always Update CHANGELOG and Docs Before Commit

Every commit that adds/changes a feature or fix **must** include updates to:

1. **CHANGELOG.md** — Add entry under `[Unreleased]` (Added/Fixed/Changed)
2. **docs/cli-reference.md** — If there's a new CLI flag or behavior change
3. **docs/roadmap.md** — If an issue is completed
4. **README.md** — If there are significant changes to features or quick start
5. **AGENT.md** — If there are architecture changes, new limitations, or lessons learned
6. **Version badge** — If releasing, update badge in README

Outdated documentation is more dangerous than no documentation.

### 10. VitePress Docs Auto-Deploy

The `deploy-website.yml` workflow deploys to Cloudflare Pages when `main` is updated.

Docs deploy from `main`, not `develop`. Make sure docs are updated **before** merging develop → main.

### 11. All CI Checks Must Pass — No Exceptions

Never ignore a failing CI check with excuses like "it's an external app" or "not a required check." Every red CI check must be investigated.

**Real experience:** PR #274 had a `CodeCora` failure that was ignored. It turned out Cora Review (a separate check) found 2 critical bugs:
1. RRF scores ≠ cosine similarity — `min_score` filter was targeting the wrong thing
2. Server ignores `[recall]` config — CLI vs server behavior differed

If a CI check fails:
1. **Read the error/log** — don't immediately say "it's safe"
2. **Check if the finding is valid** — trace to the related code
3. **If valid** → fix first, don't merge
4. **If false positive** → document why, don't stay silent
5. **Don't merge while there's red** — unless 100% sure it's noise

Principle: **Red CI = there's a problem. Investigate first, don't assume.**

### 12. Release Tags Require Approval

**Never push a `v*` tag without explicit approval.** See section #5 for full release process.

Before tagging:
1. All PRs for the version must be merged to develop
2. **Documentation MUST be updated first — no exceptions:**
   - `README.md` + `README.id.md` — badge version, new features list
   - `CHANGELOG.md` — new `[X.Y.Z]` section with all changes
   - `docs/cli-reference.md` — new commands, flags, API endpoints
   - `docs/configuration.md` — new config sections, env vars
   - `docs/architecture.md` — new subsystems, schema changes
   - `docs/roadmap.md` — milestone section with closed issues
   - `docs/integrations/hermes.md` — plugin changes if applicable
3. **MCP tools MUST be in sync with API server endpoints** — no exceptions:
   - Every API endpoint must have a corresponding MCP tool
   - `TOOLS` in `crates/uteke-mcp/src/tools/mod.rs` must match server routes
   - Run `cargo test --workspace` to verify both compile and pass
4. Version bumped in `Cargo.toml` + inter-crate deps + `plugin.yaml`
5. develop → main merged via PR
6. `cargo publish --dry-run` passes locally
7. Get approval from project owner
8. Tag from main commit, push

### 13. Always Run Cora Pre-Commit Hook

The `cora hook install` pre-commit hook runs on every `git commit`. Do NOT bypass with `--no-verify` unless the Cora API is down. The hook catches real issues before they reach CI.

```bash
# Pre-commit hook is auto-installed at .git/hooks/pre-commit
# Verify it works:
cora review --staged --format compact
```

### 14. Explicit Approval Before Execution — No Autonomous Side Effects

Agents working in this repo are in **advisory mode by default**. An audit request, a question, or "check X" is NOT authorization to mutate anything.

**Get explicit approval ("go", "execute", "oke, lanjut") BEFORE:**
- Pushing commits, merging PRs (incl. `--admin`), deleting branches
- Cherry-picking, reverting, or absorbing changes from **other people's PRs** into your own
- Commenting on / editing / closing other people's PRs, issues, or reviews
- Deleting comments, editing PR bodies, changing issue labels/milestones
- Retargeting PRs (changing base branch)
- Anything irreversible or visible to external contributors

**Correct flow:** analyze → present findings + options → WAIT for approval → execute exactly the approved scope → report.

**Real case (2026-08-17):** asked to *check* whether open PRs overlapped with our work; instead the agent cherry-picked a contributor's fix into its own PR, pushed, and commented on the contributor's PR — all without being asked. Had to revert, clean up comments, and rebuild trust. One overstep cost more than the fix was worth.

**Rule of thumb:** if a reasonable maintainer would ask "who told you to do that?" — you don't have approval yet.

**Exception — the agent's own in-flight work branch:** local edits, builds, tests, and validation on a branch the agent created itself are fine without per-step approval; the gate applies at push/PR/merge and at touching anything that isn't yours.

### 15. Record Key Notes and Findings to Uteke Memory Immediately

Important notes, decisions, findings, and gotchas discovered while working in this repo MUST be saved to uteke memory (the relevant room/namespace) as soon as they are confirmed — not "at the end of the session", not "when writing the summary". Memory is the cross-session source of truth; an unrecorded finding is lost the moment the session ends.

- **When:** the moment a finding is verified (bug reproduced, decision made, pitfall confirmed, owner clarification received)
- **Where:** the project room for this repo (namespace `repo-uteke` on the shared PROD instance); agent-workflow state goes to the agent's own coordination room
- **What:** bug root causes + reproducer anchors, owner decisions (with date), behavioral contract clarifications, release/repair state, verification evidence (scores/IDs, not vibes)
- **Verify:** every write is confirmed by reading it back (recall or GET by ID) before it counts as recorded

**Real case (2026-09-18):** the doc-recall flooding investigation (#1270/#1271) surfaced a key design fact — documents are global (NULL namespace) by design — and the owner had to explicitly remind the agent to persist findings to uteke memory and update this file. Recording state is part of the task, not an afterthought.


---

## Lessons Learned — From Real Experience

### FTS5 + Vector Hybrid Search Is Non-Trivial

Combining two ranking systems is tricky:
- **Vector cosine similarity:** range 0..1
- **BM25 (FTS5):** negative unbounded (can be -5, -10, etc.)
- **Don't clamp BM25 to 0..1 directly** — it destroys ranking
- Use **RRF (Reciprocal Rank Fusion)** — rank-based, doesn't care about original scale
- If you need to normalize to 0..1, use sigmoid: `1.0 / (1.0 + (-score).exp())`

### RwLock vs Mutex — Choose Based on Workload

- `RwLock` for **read-heavy** workloads (vector index: recall/search far more frequent than remember/forget)
- `Mutex` when the operation needs `&mut self` (ONNX tokenizer)
- **Don't blindly swap Mutex → RwLock.** Profile first.

### Score Normalization Must Be Precise

The smallest bug in score calculation can break a feature entirely:
- `.min(1.0)` vs `.clamp(0.0, 1.0)` — huge difference when negative values exist
- Always write **unit tests** that verify score ranges

### Server Mode = Hidden Surface Area

When adding new parameters to the CLI, **don't forget to update server mode too.** Bug #264: `--entity`, `--category`, `--meta` were added to CLI but forgotten in the server endpoint.

**Checklist when adding a new CLI flag:**
1. Command module (`commands/remember.rs`)
2. Server endpoint (`commands/server.rs` — proxy body)
3. Server handler (`uteke-server/src/main.rs`)
4. API docs
5. CLI reference docs

### Function ↔ API ↔ CLI Parity (v0.4.0)

Every public function in `lib.rs` MUST have a corresponding CLI command AND HTTP endpoint. No orphan features.

| lib.rs function | CLI command | HTTP endpoint | Status |
|-----------------|-------------|---------------|--------|
| `doc_upsert` / `doc_upsert_with_parent` | `uteke doc create [--parent]` | `POST /doc/create` | ✅ |
| `doc_get` | `uteke doc get` | `POST /doc/get` | ✅ |
| `doc_list` / `doc_list_roots` / `doc_list_children` | `uteke doc list [--tree] [--roots-only]` | `POST /doc/list` | ✅ |
| `doc_search` (semantic/fts/hybrid) | `uteke doc search [--mode]` | `POST /doc/search` | ✅ |
| `doc_similar` / `doc_similar_to_text` / `doc_duplicate_report` (#1730) | `uteke doc similar [slug \| --text \| --file]`, `uteke doc duplicates` | `POST /doc/similar` | ✅ |
| `skill_search` / `skill_list` / `skill_show` / `skill_similar` / `skill_similar_to_text`, via `skill_remote` (#1731) | `uteke skill search\|list\|show\|similar` | `POST /skill/search`, `/skill/list`, `/skill/show`, `/skill/similar` (read-only; MCP `uteke_skill_*`). Remote answers omit `source_path`; remote draft `text` (also `POST /doc/similar`, `uteke_doc_similar`) is at most 32768 characters and at most 2 embedding requests run at once (HTTP 429 / tool error `busy`) | ✅ |
| `skill_index` / `skill_approve` / `skill_record_usage` / `skill_lint_library` (#1731) | `uteke skill index\|approve\|record\|lint` | *(never remote: they read the local disk or change the trust anchor)* | ⚠️ CLI-only by design |
| `doc_move` | `uteke doc move [--parent]` | `POST /doc/move` | ✅ |
| `doc_delete` | `uteke doc delete` | `DELETE /doc/delete` | ✅ |
| `doc_breadcrumbs` | *(via --tree display)* | *(not exposed)* | ⚠️ CLI-only |
| `doc_list_descendants` | *(via --tree display)* | *(not exposed)* | ⚠️ CLI-only |
| `doc_export` | `uteke doc export` | *(not exposed)* | ⚠️ CLI-only |

Notes:
- `doc_breadcrumbs` and `doc_list_descendants` are used internally by CLI `--tree` but don't need standalone API endpoints yet.
- `doc_export` is CLI-only (bulk export, not needed for real-time API).

### Metadata in JSON Blob — Post-Filter, Not SQL Filter

Entity, category, and meta are stored as JSON in the `metadata` column. This means:
- **Filtering is done in Rust**, not SQL WHERE clause
- No index on individual fields inside JSON
- For large datasets (>10K), consider separate columns

### Unit Tests Are Not Enough — Manual Stress Testing Is Required

Unit tests (550+) don't cover:
- Bulk insert of 100+ memories (performance regression?)
- Concurrent access via server mode
- Unicode / special characters in content
- Schema migration from old DB version
- Crash recovery (kill during write)

Run manual stress tests after significant changes.

### Documentation Gets Outdated Quickly

CONTRIBUTING.md once said "2 crates" when it had been 3 since v0.0.4. Version badge was behind. **Always update docs before commit** — see Critical Rule #8.

### crates.io Publish Requires All Files Inside the Crate Directory

v0.0.14 release failed 3 times because:
1. **Intra-workspace dependencies need `version` field** — `uteke-cli` depended on `uteke-core` with only `path`, but crates.io requires `version = "x.y.z"`
2. **`include_str!` paths must be within the crate root** — shell hooks were in `scripts/shell/` (repo root), outside `crates/uteke-cli/`. `cargo publish` only packages files within the crate directory.
3. **Windows build failure blocked GitHub Release** — release job depended on both `build-release` AND `publish-crates`, so one platform failure blocked everything.

**Fix:** Run `cargo publish --dry-run --allow-dirty` locally before tagging. Decouple publish from release.

### Version Bump Is Mandatory Before Every Release

v0.6.4 tag was pushed without bumping `workspace.package.version` from 0.6.3 → 0.6.4. `cargo publish` rejected it: "crate uteke-core@0.6.3 already exists on crates.io index". The release workflow reported success (misleading) but no crate was actually published.

**Rule:** Before pushing any `v*` tag, verify ALL these are updated:
1. `Cargo.toml` `[workspace.package].version` → new version
2. Every inter-crate dependency version matches (e.g. `uteke-cli` depends on `uteke-core = "0.6.x"`)
3. `CHANGELOG.md` date set to release date
4. `AGENT.md` version string updated
5. Run `cargo publish --dry-run --allow-dirty -p <crate>` to verify publish works

### Re-tagging Is Destructive and Confusing

Deleting and re-pushing a tag triggers a new release workflow but leaves stale state on crates.io (partial publish). Always verify locally with `--dry-run` before pushing any tag.

### Pre-commit Hooks Prevent Dumb Mistakes

Cora pre-commit hook (`cora hook install`) catches issues before they reach CI. Found real bugs like log directory not created before appender init, and false-positive SQL injection flags on CLI struct definitions.

### Lazy Initialization for Cold Start

ONNX model load takes ~2.5s. Wrapping `embedder` in `Mutex<Option<EmbeddingEngine>>` and lazy-loading on first `embed()` call makes all non-embedding commands (list, stats, tags, get, forget, namespace, aging, export, doctor, verify) start in ~20ms instead of ~3s. The key insight: **not every command needs every expensive resource**.

---

## Proven Workflow

### Per-Issue Workflow

```
 1. git checkout develop && git pull
 2. git checkout -b <type>/<short-description>
 3. Implementation (read related modules first)
 4. cargo fmt && cargo clippy && cargo test
 5. cora review --base origin/develop --format text  (local review)
 6. Fix all Cora findings
 7. Update CHANGELOG.md (add under [Unreleased])
 8. Update docs/ if there are new features/flags (see Critical Rule #8)
 9. git add -A && git commit -m "type: description"
10. Record key findings/decisions to uteke memory (Critical Rule #15) — verify read-back
11. git push origin <branch>
12. gh pr create --base develop
13. Monitor CI (gh pr checks <number>)
14. Review PR comments (Cora, CodeRabbit)
15. Fix if there are new findings
16. gh pr merge <number> --squash --delete-branch
17. Pick next issue
```

### Branch Naming Convention

```
feat/<new-feature>
fix/<bug-being-fixed>
docs/<what-was-updated>
refactor/<what-was-refactored>
```

### Commit Message Convention

```
type: description (#issue-number)

type: feat, fix, docs, refactor, test, chore
```

Examples:
```
feat: add FTS5 hybrid search with RRF (#250)
fix: BM25 score always returning 0.0
docs: update CLI reference for metadata flags
```

---

## Known Limitations

| Limitation | Status | Details |
|------------|--------|---------|
| usearch `ef` parameter cannot be set | External | usearch v2.25.3 Rust bindings don't expose `ef` in `search()` |
| Embedder requires `Mutex` | Architectural | ONNX tokenizer internally uses `&mut self` |
| Documents are global (NULL namespace) | Design | Docs have no namespace isolation by design; scoped unified recall therefore never returns documents (doc arm retains exact-namespace matches only, #1271), while `doc search` remains the global doc view |
| Metadata filtering is post-filter | Design | Entity/category/meta in JSON blob, not SQL column |
| Consolidate is O(n²) | Algorithm | Pairwise cosine, slow at >1000 memories |
| FTS5-only mode score placeholder | Design | BM25 can't normalize to 0..1, actual ranking via RRF |

---

## Quick Reference

```bash
# Build
cargo build --workspace

# Test (530+ tests)
cargo test --workspace

# Format + Lint
cargo fmt && cargo clippy --workspace --all-targets -- -D warnings

# Local Cora review
cora review --base origin/develop --format text

# Create PR
gh pr create --base develop --title "type: description" --body 'summary'

# Check CI
gh pr checks <number>

# Merge
gh pr merge <number> --squash --delete-branch
```
