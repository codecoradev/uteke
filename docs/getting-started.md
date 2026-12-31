---
title: Getting Started
---

# Getting Started

## Install

```bash
curl -fsSL https://raw.githubusercontent.com/codecoradev/uteke/main/install.sh | sh
```

See the [Installation guide](/install) for all methods (Cargo, binary, Docker).

> 💡 First run downloads the embedding model (~200MB). No API keys needed.

## Interactive Onboarding

New to uteke? Run the onboarding wizard: it detects your install, configures extraction, tests your memory system, and introduces Rooms:

```bash
uteke onboard
```

Non-interactive mode (use defaults, skip prompts):

```bash
uteke onboard --yes --agent hermes
```

The wizard covers:

1. **Install detection**: checks if `uteke` is on PATH and if a store exists
2. **Agent selection**: Hermes, Claude, Cursor, Pi, or OpenCode
3. **Integration mode**: manual tool (explicit calls) vs memory-provider (auto recall + extraction)
4. **Namespace**: keep `default`; namespaces are deprecated in favour of rooms, tags and author
5. **Extraction configuration**: choose offline (rule-based, zero API), external LLM (OpenAI-compatible), or manual-only
6. **Feature toggles**: Aging, Auto-maintenance, Graph rerank, Salience/Recency boost, Server mode
7. **Config write**: generates `~/.codecora/uteke/uteke.toml` with your choices
8. **Agent init**: runs `uteke init --agent <your-choice>` automatically
9. **Memory system test**: stores and recalls a test memory to verify everything works
10. **Rooms intro**: optionally creates your first Room for multi-agent memory sharing
11. **Feature showcase**: prints all uteke commands grouped by category

## Your First Memory

```bash
# Store a memory with metadata enrichment
uteke remember --tags project "My app uses SvelteKit 5 with Tailwind" \
  --entity my-app --category frontend

# Fusion recall — weighted RRF of vector + hybrid rankings (default since 0.16.0)
uteke recall "What frontend framework do I use?"

# Filter by entity or category
uteke recall "frontend" --entity my-app
uteke list --category frontend

# Text search with tag filter
uteke search "SvelteKit" --tags project

# List all memories
uteke list

# Check system health
uteke doctor
```

## Tag Management

```bash
# List all tags with usage counts
uteke tags list --by-count

# Rename a tag across all memories
uteke tags rename old-name new-name

# Delete a tag from all memories
uteke tags delete unused-tag
```

## Multiple Agents

Give agents a shared room and record who wrote each memory with `--author`.
(Namespaces still work but are deprecated and will be removed in a future 0.x
release.)

```bash
uteke room create backend --title "Backend decisions"

# Each agent writes with its own name
uteke remember "We chose PostgreSQL for ACID compliance" --room backend --author architect
uteke remember "Local database runs on port 5432" --room backend --author dev

# Search the room, or only one agent's memories in it
uteke room recall backend "database"
uteke room recall backend "database" --author architect
```

See [Rooms](rooms.md) for linking documents and moving memories between rooms.

## Recall Cache

The recall cache eliminates redundant embedding for repeated queries (~50ms savings). It's automatic: no configuration needed. Use `--context` for AI-prompt formatted output:

```bash
# AI-optimized context output
uteke recall "api design" --context
```

## Export & Import

Port your memories anywhere:

```bash
# Export to JSONL (no embeddings — small, portable)
uteke export > memories.jsonl

# Import on another machine
uteke import memories.jsonl

# Import with LLM fact extraction (distills raw text into atomic facts)
uteke import notes.txt --extract
```

## MCP Integration

Add uteke as an MCP server to your AI coding agent in seconds:

**Claude Code**. Add to `.mcp.json`:

```json
{ "mcpServers": { "uteke": { "command": "uteke-mcp" } } }
```

**With HTTP** (requires `uteke-serve`):

```json
{ "mcpServers": { "uteke": { "url": "http://127.0.0.1:8767/mcp" } } }
```

See [MCP Server](/mcp) for all supported clients and tools.

> 💡 **Hermes users?** Three integration modes available:
> - **Mode C (shell hook):** Lightest: automatic recall via `pre_llm_call` hook, no plugin/daemon needed. See [Hermes integration](/integrations/hermes).
> - **Mode B (memory-provider):** Full auto: `uteke init --agent hermes --memory-provider`. Automatic recall + LLM fact extraction.
> - **Mode A (uteke-tool):** Manual: `uteke init --agent hermes`. Explicit `uteke(action="...")` calls with multi-agent room support.
>
> The install script installs all three binaries (`uteke`, `uteke-serve`, `uteke-mcp`) so MCP integration is available immediately.

## Cloud Mode

Everything above runs on your machine. With one environment pair, the same CLI talks to a remote uteke store instead:

```bash
export UTEKE_BASE_URL=https://uteke.app/api/v2
export UTEKE_CLOUD_TOKEN=<your key>

uteke remember "deploy checklist lives in the runbook"   # stored remotely
uteke recall "deploy checklist"
```

The routed commands (`remember`, `recall`, `search`, `list`, `get`, `stats`, `forget`, `room`, `doc`) talk to the remote store; anything else is refused while cloud mode is active: unset `UTEKE_BASE_URL` (or pass `--store`) to run it locally. A room must exist before you store into it: `uteke room create project:shop`.

For hook-based agents (Claude Code, Codex, Cursor), wire the installed hooks to the remote store in one command:

```bash
UTEKE_CLOUD_TOKEN=<key> uteke connect claude --cloud https://uteke.app/api/v2
```

::: warning What cloud mode sends — and how to delete it
With `UTEKE_BASE_URL` set, the payload of every routed command goes to that endpoint and is stored there instead of your local store: the text you `remember`, the query text of `recall`/`search`, document content (`doc create`), and skill packages (`skill push`). Unrouted commands (`dream`, `graph`, `import`) are **refused** while cloud mode is active — unset `UTEKE_BASE_URL` (or pass `--store`) to run them locally. Keep the `[privacy]` secret filter on (default `redact` — `mode = "off"` stores secrets verbatim) when you route to a remote store. Cloud-stored content is deleted with the same routed commands: `uteke forget` for memories, `doc delete` for documents. Retention and account-level deletion are governed by the Uteke Cloud privacy notice.
:::

Details: [Configuration → Cloud Mode](/configuration#cloud-mode-1791). To share agent skills through the cloud registry, see [Skills](/skills).

## Troubleshooting

If something goes wrong, uteke has built-in self-healing:

```bash
# Check system health (DB, index, model, consistency)
uteke doctor

# Verify DB and index consistency
uteke verify

# Repair index by rebuilding from SQLite
uteke repair
```

## Where is Data Stored?

All data lives in `~/.codecora/uteke/`:

```
~/.codecora/uteke/
├── uteke.db                    # SQLite (memories + metadata + FTS5)
├── uteke_index.usearch         # Persistent HNSW vector index
├── uteke_index.keys            # Index key mapping
├── embeddinggemma-q4/          # Local ONNX embedding model (~200MB)
│   └── onnx/                   # model_q4.onnx + model_q4.onnx_data
└── logs/
    ├── uteke.log               # Current log
    └── uteke.log.YYYY-MM-DD    # Rotated logs
```

Copy the entire folder to back up or transfer to another machine.

## Next Steps

- [Installation](/install): all install methods
- [Rooms](/rooms): **multi-agent shared memory with author attribution**
- [Time-Travel Queries](/time-travel): recall memories at any point in time
- [Smart Decay](/smart-decay): pinning, importance scoring, aging
- [Relationship Graph](/relationship-graph): link and traverse memories
- [Benchmarks](/benchmarks): performance numbers
- [MCP Server](/mcp): AI agent integration
- [Skills](/skills): store, approve and sync agent skill packages
- [CLI Reference](/cli-reference): complete command reference
- [Configuration](/configuration): config file and options
