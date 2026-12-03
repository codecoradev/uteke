# DELIVERY — `uteke skill` cloud routing + doctor target detection (#804 fase 2)

Branch: `feat/cli-skill-cloud-mode` (base `develop`). Worktree: `/opt/data/worktrees/uteke-cli-skill`.

## What was built

### 1. Skill cloud routing (`crates/uteke-cli/src/commands/cloud.rs`)

With `UTEKE_BASE_URL` + `UTEKE_CLOUD_TOKEN` set (and no `--store`), four skill
subcommands route to the remote:

| CLI | Wire |
|---|---|
| `uteke skill search <query> [--limit --mode --approved]` | `POST {base}/api/v2/skill/search` `{query, mode, limit, approved_only}` |
| `uteke skill list [--status --limit]` | `POST {base}/api/v2/skill/list` `{status, limit}` |
| `uteke skill show <slug>` | `POST {base}/api/v2/skill/show` `{slug}` |
| `uteke skill similar <slug> | --text | --file` | `POST {base}/api/v2/skill/similar` `{slug?, text?, threshold, limit}` |

- Same REMOTE read-only shapes the OSS server serves (`crates/uteke-server/src/handlers/skills.rs`
  → `uteke_core::skill_remote`); `/api/v2/` is the versioned alias the server
  dispatches identically (`ApiVersion::from_path`). No upload subcommand exists
  locally, so nothing was added on the write side.
- **Local by design** (`runs_locally` passthrough, no refusal): `skill index`,
  `approve`, `record`, `lint` — the local library is personal; the team library
  is Cloud via MCP/portal. A one-line stderr notice announces the local run.
- `--json` prints the server envelope as-is (search wraps its hits; list/show
  omit `source_path`). Human output reuses the local renderers where the wire
  shape matches (`search` hits, `similar` report) and has dedicated renderers
  for the remote list/show shapes.
- Unreachable remote → hard error (`Cloud error: …`), never a silent local
  fallback; a wrong token surfaces the remote's 401/404 like the other routed
  commands.

### 2. Doctor target detection (`maintenance.rs` + `cloud.rs`)

Doctor already existed (`uteke doctor`), so per the owner decision the target
line was added to it:

- Probe `GET {base}/api/v2/stats` (a CORE read). 200 →
  `Target: Uteke Cloud (<base>) — team skill library available`;
  anything else → `Target: Uteke Cloud (<base>) — unreachable: <reason>`.
- No base URL → `Target: local library (no server configured)`;
  `--store` with base URL set → `Target: local library (--store overrides the configured server)`.
- Human: first line of `uteke doctor`; `--json`: `target` field.
- Doctor now runs in cloud mode (it was refused before) as a local report plus
  the target line.

## Decisions (ambiguous points)

1. **Cloud vs OSS server not distinguishable over REST.** A 200 on
   `/api/v2/stats` is answered by `uteke-serve` too; only MCP
   `serverInfo.name` (`uteke-cloud` vs `uteke`) tells them apart. The CLI has
   no MCP client, so a 200 is reported as "Uteke Cloud" per the owner's probe
   rule. Pointing `UTEKE_BASE_URL` at a local `uteke-serve` therefore shows
   the Cloud label. Full MCP-based detection = follow-up.
2. **Skill writes fall through instead of refusing.** Mission says
   `index`/`approve`/`record` "stay local"; the existing cloud convention
   refuses non-routed commands. Implemented as an explicit passthrough with a
   stderr notice (`Cloud mode: 'skill' runs against the local store.`), not a
   silent local run — avoids the #1439 split-brain without breaking the
   mission wording. `doctor` got the same passthrough.
3. **`serde::Deserialize` added to core wire types** (`skill_library.rs`,
   `skill_remote.rs`: `SkillHit`, `SkillSimilarReport`, `SkillRemoteSummary`,
   `SkillRemoteDetail`, `SkillSearchAnswer`, `SkillListAnswer`, plus the
   nested `SkillVersion`/`SkillUsage`/`LedgerEntry`/`VersionLine` and
   `PackageRejection`). Additive derives only; no serialization changes. This
   lets the CLI reuse the exact local renderers instead of duplicating them
   over `serde_json::Value`.
4. **Skill search/list human renderers reuse local output**; the remote list
   empty-case message differs ("The remote skill library is empty.") because
   the local hint (`uteke skill index <dir>`) would be wrong for the team
   library.

## Tests

- Unit (`cloud.rs` tests module): `skill_routing_decisions` — the 4 reads are
  routed, `index`/`approve`/`record`/`lint` and `doctor` are local passthrough,
  reads are never passed through.
- E2E (`tests/cloud_mode.rs`, real `uteke-serve` + embedder stub):
  - `cloud_env_routes_skill_reads_to_the_remote` — pre-indexes skills into the
    store the server serves, then proves search/list/show/similar round-trips,
    the envelope shape (no `source_path`), 404 surfacing on an unknown slug,
    the untouched local store, and local `skill index` while cloud env is set.
  - `cloud_skill_reads_fail_loudly_when_the_remote_is_down` — closed port →
    command fails with `Cloud error`.
  - `doctor_reports_the_target_line` — Cloud target with live and down
    endpoints, and the local-only line.
- `Remote::start_with_home` added to the harness so a server can serve a
  store prepared by a prior CLI `skill index` run.

## Test results (this environment)

- `cargo check -p uteke-cli`: ✅ clean
- `cargo clippy -p uteke-cli --all-targets`: ✅ clean (no warnings)
- `cargo test -p uteke-cli --bin uteke`: ✅ (unit tests incl. routing decisions)
- `cargo test -p uteke-cli --test cloud_mode`: ✅ (incl. the 3 new E2E tests)
- `cargo test -p uteke-cli`: see commands above; full-suite run not re-run
  separately — the two targeted runs above cover the changed surface.
  (`tests/skill_index_onnx.rs` stays `#[ignore]`d as before — needs a real
  ONNX model download; not part of the default suite.)

## Debt / follow-ups

- MCP `initialize` probe (`serverInfo.name`) for true Cloud-vs-OSS target
  detection (decision 1).
- Full doctor (latency probes, auth health, skill-library reachability) is a
  follow-up; this change adds only the target line.
- `skill upload` remains undefined until the cloud upload wire exists.

## Files

- `crates/uteke-core/src/skill_library.rs` — `serde::Deserialize` derives
- `crates/uteke-core/src/skill_remote.rs` — `serde::Deserialize` derives
- `crates/uteke-core/src/skill_package.rs` — `Deserialize` on `PackageRejection`
- `crates/uteke-cli/src/commands/cloud.rs` — skill routing, local passthrough,
  target notice/probe, unit tests
- `crates/uteke-cli/src/commands/skill.rs` — `pub(crate)` helpers reused by cloud
- `crates/uteke-cli/src/commands/maintenance.rs` — doctor target line
- `crates/uteke-cli/src/main.rs` — local passthrough in the cloud dispatch
- `crates/uteke-cli/tests/cloud_mode.rs` — 3 new E2E tests + harness additions
