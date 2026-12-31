---
title: Skills
---

# Skills

The skill library stores the instructions your agents load, makes them searchable by meaning, and puts a human approval on every version they may use. A skill is a directory with a `SKILL.md` (YAML frontmatter with `name` and `description`, then the instructions) and any reference files below it; the directory name is the slug (lower-case letters, digits and single hyphens, at most 64 characters).

This page is the workflow guide. Every command, flag and bound is specified in [CLI Reference → Skill Library Commands](/cli-reference#skill-library-commands-1731-search-list-show-and-similar-are-core).

## On this machine (shipped since v0.24.0)

The local loop: index what is on the disk, find what fits a task, and anchor trust on the exact version a human approved.

```bash
# Index the skills of this machine (reads files, never modifies them)
uteke skill index ~/.claude/skills

# Find the few that fit
uteke skill search "rotate the signing keys" --approved
uteke skill show deploy-check

# Anchor trust: record that a human approved exactly these bytes
uteke skill approve deploy-check@sha256:<hash> --actor alice

# Record which version an agent actually ran
uteke skill record deploy-check loaded
```

The approval is the trust anchor a client checks before loading a skill: the package hash covers every file in the directory, not only `SKILL.md`, so a changed reference file fails the check. `skill search`, `skill list`, `skill show` and `skill similar` are also read-only HTTP routes and MCP tools, so agents can look without being able to write. All details and bounds: [the CLI reference](/cli-reference#skill-library-commands-1731-search-list-show-and-similar-are-core).

## Sync with Uteke Cloud

> ⚠️ **Version marker:** `uteke skill push`, `pull`, `outdated`, `update` and `rollback` ship with v0.24.3, which is **not released yet**. On v0.24.2 they answer "unrecognized subcommand". This section describes `develop`; it will say "requires v0.24.3" once the tag is cut.

Push and pull move skill packages between this machine and the shared registry on Uteke Cloud. Both commands talk to the remote named by the cloud-mode environment pair and **never open the local store** (`--store` makes no difference):

```bash
export UTEKE_BASE_URL=https://uteke.app/api/v2
export UTEKE_CLOUD_TOKEN=<your key>

uteke skill push ~/.claude/skills            # every skill under the directory, as drafts
uteke skill push ./deploy-check --dry-run    # check and report, upload nothing
uteke skill pull deploy-check --dir ~/.claude/skills
```

**push** lints each package, uploads it, and checks that the package hash Cloud computes equals the one computed locally; a package Cloud already holds (in force or waiting for review) is reported `unchanged` instead of uploaded again.

**pull** downloads the **approved** version of one skill, re-checks the package hash, and only then writes the directory: the files are staged next to the target and moved into place, so a failure never leaves a half-written skill. An existing skill directory is replaced only with `--force`.

### Keep pulled skills up to date

```bash
uteke skill outdated --dir ~/.claude/skills               # what is behind
uteke skill update --all --dir ~/.claude/skills           # install the newer approved versions
uteke skill rollback deploy-check --dir ~/.claude/skills  # back to the version before
```

Pull records the hash of what it installed, so an update knows when you edited a skill here and refuses to replace it without `--force`. The version an update replaces is kept, one per skill, and `rollback` brings it back without a connection. Details: [the CLI reference](/cli-reference#uteke-skill-outdated-uteke-skill-update-uteke-skill-rollback).

### Lifecycle: draft → approval → in force

1. **Push** always creates a **draft** version on Cloud.
2. An **administrator approves** the draft in Cloud. Nothing changes for agents until then: they keep using the approved version in force.
3. Approval puts the new version **in force** and thereby supersedes the previous approved version; the old version stays in the version history.
4. `uteke skill list --status draft` (the local library, or with `UTEKE_BASE_URL` set the versions waiting for review in Cloud) and `skill show` let you see what is current, and `uteke skill approve` records local approvals with the same hash discipline.

There is no CLI command to delete a skill from Cloud; removal and retention are governed by the Uteke Cloud privacy notice.

## What cloud mode sends, and how to delete it

::: warning What cloud mode sends — and how to delete it
With `UTEKE_BASE_URL` set, the payload of every routed command goes to that endpoint and is stored there instead of your local store: the text you `remember`, the query text of `recall`/`search`, document content (`doc create`), and skill packages (`skill push`). Unrouted commands (`dream`, `graph`, `import`) are **refused** while cloud mode is active — unset `UTEKE_BASE_URL` (or pass `--store`) to run them locally. Keep the `[privacy]` secret filter on (default `redact` — `mode = "off"` stores secrets verbatim) when you route to a remote store. Cloud-stored content is deleted with the same routed commands: `uteke forget` for memories, `doc delete` for documents. Retention and account-level deletion are governed by the Uteke Cloud privacy notice.
:::

## Point hook agents at the cloud

For hook-based agents (Claude Code, Codex, Cursor), `uteke connect --cloud` wires the installed hooks to the remote store instead of the local one:

```bash
UTEKE_CLOUD_TOKEN=<key> uteke connect claude --cloud https://uteke.app/api/v2
```

The token can also live in a file passed with `--cloud-token-file <path>`; the hook commands re-read it on every run. Full routing rules, strict mode and the fail-closed behavior: [Configuration → Cloud Mode](/configuration#cloud-mode-1791).
