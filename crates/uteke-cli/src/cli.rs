//! CLI argument definitions (clap structs and enums).
//!
//! All clap-derived types live here so main.rs stays focused on
//! orchestration (logging, config, dispatch).

use clap::{Parser, Subcommand};
use clap_complete::Shell;

/// Uteke — persistent memory engine for AI agents.
#[derive(Parser)]
#[command(
    name = "uteke",
    about = "The Brain for Your AI — persistent memory engine",
    version
)]
pub struct Cli {
    /// Store path override (default: ~/.codecora/uteke)
    #[arg(long, global = true)]
    pub store: Option<String>,

    /// Namespace (default: "default"). DEPRECATED: namespaces will be removed
    /// in a future 0.x release; prefer rooms, tags and author
    /// (writes to a non-default namespace print a warning on stderr)
    #[arg(long, global = true)]
    pub namespace: Option<String>,

    /// Output as JSON
    #[arg(long, global = true)]
    pub json: bool,

    /// Enable verbose logging
    #[arg(long, global = true)]
    pub verbose: bool,

    #[command(subcommand)]
    pub command: Commands,
}

/// Shell names accepted by the removed `hook` command.
#[derive(Clone, Copy, clap::ValueEnum)]
pub enum SupportedShell {
    Bash,
    Zsh,
    Fish,
}

/// `uteke tombstone` subcommands (#1597).
#[derive(Subcommand)]
pub enum TombstoneCommands {
    /// List the rejected values, newest first
    List,
    /// Allow a rejected value again: give a hash prefix (8+ characters) or
    /// the id of the forgotten memory
    Remove {
        /// Hash prefix or memory id
        key: String,
    },
}

/// `uteke extract-queue` subcommands (#1466).
#[derive(Subcommand)]
pub enum ExtractQueueCommands {
    /// Counts of captured turns: pending, extracting, done, failed
    Status,
    /// Extract up to N pending sessions now (one extractor call each)
    Run {
        /// Sessions to extract (default: [capture] budget_per_run, 10)
        #[arg(long)]
        budget: Option<usize>,
    },
}

/// All top-level CLI subcommands.
#[derive(Subcommand)]
pub enum Commands {
    /// Store a new memory
    Remember {
        /// The content to remember
        content: String,
        /// Tags for categorization (comma-separated)
        #[arg(long, value_delimiter = ',')]
        tags: Vec<String>,
        /// Memory type: fact, procedure, preference, decision, context,
        /// note, insight, reference, event. Without it the type is inferred
        /// from the content (#349), falling back to fact.
        #[arg(long)]
        r#type: Option<String>,
        /// Enable contradiction detection (auto-deprecate conflicting memories)
        #[arg(long)]
        detect_contradiction: bool,
        /// Entity identifier for structured metadata
        #[arg(long)]
        entity: Option<String>,
        /// Who authored the memory: human or agent (#1084). Default: agent
        /// (matches the schema default, #1083).
        #[arg(long)]
        author_type: Option<String>,
        /// Category classification
        #[arg(long)]
        category: Option<String>,
        /// Arbitrary key:value metadata pairs (comma-separated)
        #[arg(long, value_delimiter = ',')]
        meta: Vec<String>,
        /// Room ID to link this memory to (collaborative context)
        #[arg(long)]
        room: Option<String>,
        /// Who wrote this memory: agent, user or tool name (1 to 128
        /// characters). Recorded on the memory with or without --room; with
        /// --room it is also the room author (default there: anonymous)
        #[arg(long)]
        author: Option<String>,
        /// Source provenance: URL, file path, or identifier (#348)
        #[arg(long)]
        source: Option<String>,
        /// Source type: user, url, file, import, derived, system, unknown (#348)
        #[arg(long)]
        source_type: Option<String>,
        /// Timestamp anchor: prepend "[Session date/time: ...]" to the content
        /// so recall can answer temporal questions (#1232). Accepts RFC 3339,
        /// "YYYY-MM-DD HH:MM:SS", or "YYYY-MM-DD".
        #[arg(long)]
        timestamp: Option<String>,
        /// When the fact became true (RFC3339). Read by `recall --at` and
        /// `list --at`; defaults to the write time (#1598)
        #[arg(long)]
        valid_from: Option<String>,
        /// When the fact stopped being true (RFC3339). Without --valid-from it
        /// must be later than now (#1598)
        #[arg(long)]
        valid_until: Option<String>,
    },
    /// Recall memories relevant to a query (semantic search)
    Recall {
        /// The search query
        query: String,
        /// Maximum results to return
        #[arg(long, default_value = "10")]
        limit: usize,
        /// Filter by tags (comma-separated)
        #[arg(long, value_delimiter = ',')]
        tags: Vec<String>,
        /// Filter by entity name
        #[arg(long)]
        entity: Option<String>,
        /// Filter by category
        #[arg(long)]
        category: Option<String>,
        /// Minimum similarity score (0.0-1.0). Results below are filtered.
        /// `--min-score` is accepted as an alias (#1593).
        #[arg(long, alias = "min-score")]
        min: Option<f32>,
        /// Confident matches only: keep a result when its vector similarity
        /// (the `similarity` field) reaches `[recall] min_score_strict`
        /// (default 0.5). Hits found by full-text search only have no
        /// similarity and are dropped. `score` and `--min` are unchanged.
        #[arg(long)]
        strict: bool,
        /// Lowest provenance tier to return: human, agent, external or
        /// untrusted. Filters the tier (author_type + source_type) before
        /// the limit; author_type is self-declared, so this is a convenience
        /// filter, not a security boundary.
        #[arg(long)]
        min_trust: Option<String>,
        /// Recall strategy: vector, fts5, hybrid, graph, or fusion (fusion =
        /// weighted RRF of vector×1.7 + hybrid×1, #1123; graph = hybrid +
        /// graph-signal reranking, #378). Defaults to config's
        /// `[recall].default_strategy` (fusion).
        #[arg(long)]
        strategy: Option<String>,
        /// Salience boost (how much each result matters) (#352, #721).
        /// Absent: weight 0.1. `--salience true`: the configured
        /// `[recall].salience_weight` (default 0.15). `--salience false`: off.
        #[arg(long)]
        salience: Option<bool>,
        /// Recency boost (how fresh each result is) (#352, #721).
        /// Absent: weight 0.1. `--recency true`: the configured
        /// `[recall].recency_weight` (default 0.15). `--recency false`: off.
        #[arg(long)]
        recency: Option<bool>,
        /// Explain each result: show the ranking signals behind it (#1160)
        #[arg(long)]
        explain: bool,
        /// Follow relationship edges in memory metadata
        #[arg(long)]
        related: bool,
        /// Depth of relationship traversal (default: 1, use with --related)
        #[arg(long, default_value = "1")]
        depth: usize,
        /// Output as formatted context for AI prompt injection
        #[arg(long)]
        context: bool,
        /// Query memories as they existed at this timestamp (RFC3339, e.g. 2026-06-01T12:00:00Z)
        #[arg(long)]
        at: Option<String>,
        /// Deprecated, no effect: --at always includes memories deprecated
        /// after that time (#1598). Kept so existing scripts keep working.
        #[arg(long, requires = "at")]
        history: bool,
        /// Content display format: 'auto' (detect), 'text' (force text), 'json' (pretty-print JSON)
        #[arg(long, default_value = "auto")]
        content_format: String,
        /// Filter results by JSON field (format: key=value, e.g. --where role=CTO)
        #[arg(long)]
        r#where: Option<String>,
        /// Search type filter: 'all' (default, unified), 'memory', or 'doc'.
        /// 'all' searches both memories and documents merged via RRF.
        /// 'memory' returns memories only (backward compatible).
        /// 'doc' returns documents only.
        #[arg(long)]
        r#type: Option<String>,
        /// Enrich results with cross-entity links (doc↔memory references).
        /// Populates linked_doc_slugs on memory results and linked_memory_ids
        /// on document results (#689).
        #[arg(long)]
        enrich: bool,
        /// Return a budgeted context pack instead of a bare ranked list
        /// (#1281): rank-order preserving greedy fill of a character budget,
        /// deterministic and LLM-free. Pair with --budget and --exclude-ids.
        #[arg(long)]
        pack: bool,
        /// Character budget for --pack (default: 4000).
        #[arg(long, default_value = "4000")]
        budget: usize,
        /// Memory IDs to exclude from a --pack result (already injected this
        /// turn), comma-separated (#1281).
        #[arg(long, value_delimiter = ',')]
        exclude_ids: Vec<String>,
    },
    /// Show project context summary (memory counts, top tags, recent activity)
    Context {
        /// Namespace to summarize (default: resolved namespace)
        #[arg(long)]
        namespace: Option<String>,
    },
    /// Search memories by content keywords (text search)
    Search {
        /// Keywords to search for
        query: String,
        /// Maximum results to return
        #[arg(long, default_value = "10")]
        limit: usize,
        /// Filter by tags (comma-separated)
        #[arg(long, value_delimiter = ',')]
        tags: Vec<String>,
    },
    /// List memories, optionally filtered by tag
    List {
        /// Filter by tag
        #[arg(long)]
        tag: Option<String>,
        /// Maximum results to return
        #[arg(long, default_value = "10")]
        limit: usize,
        /// Offset for pagination
        #[arg(long, default_value = "0")]
        offset: usize,
        /// Filter by entity name
        #[arg(long)]
        entity: Option<String>,
        /// Filter by category
        #[arg(long)]
        category: Option<String>,
        /// List memories as they existed at this timestamp (RFC3339)
        #[arg(long)]
        at: Option<String>,
        /// Deprecated, no effect: --at always includes memories deprecated
        /// after that time (#1598). Kept so existing scripts keep working.
        #[arg(long, requires = "at")]
        history: bool,
    },
    /// Get a single memory by ID
    Get {
        /// Memory ID (UUID)
        id: String,
    },
    /// Update a memory in place (content/tags/importance/pinned/type) (#1202)
    Update {
        /// Memory ID (UUID)
        id: String,
        /// New content (omit to keep the current one)
        #[arg(long)]
        content: Option<String>,
        /// New tags, comma-separated (replaces the current set)
        #[arg(long)]
        tags: Option<String>,
        /// Importance override (0.0–1.0)
        #[arg(long)]
        importance: Option<f64>,
        /// Pinned state (never decays, boosted in recall)
        #[arg(long)]
        pinned: Option<bool>,
        /// Memory type: fact, procedure, preference, decision, context, note, insight, reference, event
        #[arg(long = "type")]
        r#type: Option<String>,
        /// When the fact became true (RFC3339, #1598)
        #[arg(long)]
        valid_from: Option<String>,
        /// When the fact stopped being true (RFC3339, #1598)
        #[arg(long)]
        valid_until: Option<String>,
    },
    /// Delete a memory by ID
    Forget {
        /// Memory ID (UUID)
        id: Option<String>,
        /// Delete all memories with this tag
        #[arg(long)]
        tag: Option<String>,
        /// Delete all cold (not accessed in 30+ days) memories
        #[arg(long)]
        cold: bool,
        /// Delete ALL memories in namespace (requires --confirm)
        #[arg(long)]
        all: bool,
        /// Confirm destructive operations (the non-interactive equivalent of
        /// the y/N prompt; scripts and cron jobs must pass this)
        #[arg(long)]
        confirm: bool,
        /// Why the memory is forgotten (with an ID). `wrong` or `wrong: <note>`
        /// also records the value as rejected, so it cannot be stored again
        /// (#1597; see `uteke tombstone`). Other text is kept on the memory.
        #[arg(long, requires = "id", conflicts_with_all = ["tag", "cold", "all"])]
        reason: Option<String>,
    },
    /// Values forgotten as wrong, which writes refuse (#1597)
    Tombstone {
        #[command(subcommand)]
        command: TombstoneCommands,
    },
    /// Queue one conversation turn for later extraction (#1466). Reads the
    /// text from the argument or stdin. Needs `[capture] enabled = true`.
    Capture {
        /// Session the turn belongs to (an agent's conversation id)
        #[arg(long)]
        session: String,
        /// Who said it: user, assistant or tool (a tool result is kept as a
        /// summary of its first 2000 characters)
        #[arg(long)]
        role: String,
        /// Where it came from (agent or machine name)
        #[arg(long)]
        source: Option<String>,
        /// The text; read from stdin when omitted
        text: Option<String>,
    },
    /// Turn captured sessions into memories, on a budget (#1466)
    ExtractQueue {
        #[command(subcommand)]
        command: ExtractQueueCommands,
    },
    /// Show memory store statistics
    Stats,
    /// Print agent-facing memory tools guide for system prompt injection (#1010)
    Guide,
    /// Check system health (DB, index, model, consistency)
    Doctor,
    /// Verify DB and index consistency
    Verify,
    /// Verify binary integrity against SHA256 checksums
    VerifyChecksums {
        /// Path to CHECKSUMS.txt file
        #[arg(long, default_value = "CHECKSUMS.txt")]
        checksums_file: String,
        /// Path to the binary to verify
        #[arg(long)]
        binary: String,
    },
    /// Repair index by rebuilding from SQLite.
    /// Use --rebuild to delete corrupt index files first.
    /// Use --reembed to regenerate embeddings for memories missing them.
    Repair {
        /// Delete existing index files before rebuilding (ignores corrupt index).
        /// Use when the index is corrupted and normal repair fails.
        #[arg(long)]
        rebuild: bool,

        /// Re-generate embeddings for memories with missing/empty vectors.
        /// Makes previously invisible memories searchable via semantic recall.
        #[arg(long)]
        reembed: bool,

        /// With --reembed: stop after N rows were embedded (memories first, then
        /// document chunks; a row that fails does not count). Run it again to
        /// continue; the report says how many were not tried (#1608).
        #[arg(long, requires = "reembed")]
        limit: Option<usize>,

        /// With --reembed: pause this many milliseconds between rows, to leave
        /// the CPU to other work (#1608).
        #[arg(long, requires = "reembed", default_value_t = 0)]
        pause_ms: u64,

        /// With --reembed: replace the vector of every memory and document
        /// chunk, not just the missing ones (#1842). Use it after changing the
        /// embedding model (see `uteke doctor`). Stop uteke-serve first.
        #[arg(long, requires = "reembed", conflicts_with = "limit")]
        force: bool,
    },
    /// Export all memories to JSONL file (no embeddings — portable)
    Export {
        /// Output file path (use - for stdout)
        #[arg(default_value = "-")]
        output: String,
        /// Full structural export: rooms, graph, edges, documents, chunks,
        /// timeline (manifest + tagged NDJSON) — round-trips the whole store (#1057)
        #[arg(long)]
        full: bool,
    },
    /// Import memories from JSONL, Markdown, or text files (re-embeds content)
    Import {
        /// Input file path (use - for stdin)
        #[arg(default_value = "-")]
        input: String,
        /// Tags to apply to all imported memories (comma-separated)
        #[arg(long, value_delimiter = ',')]
        tags: Vec<String>,
        /// Import format: auto, jsonl, markdown, text (default: auto-detect)
        #[arg(long, default_value = "auto")]
        format: String,
        /// The input must be a bundle from `uteke export --full`: restores the
        /// documents (slug, title, hierarchy, content), rooms, graph and the
        /// rest, and regenerates the vectors. A structural bundle is also
        /// detected without this flag; with it, any other file is an error.
        #[arg(long)]
        full: bool,
        /// Distill the input into atomic facts before storing.
        ///
        /// Extraction mode depends on config:
        /// - offline (default): rule-based, zero API calls, no key needed.
        /// - llm: requires an OpenAI-compatible endpoint + API key.
        #[arg(long)]
        extract: bool,
        /// Override the extraction model (only used in LLM mode;
        /// else [extraction] model / UTEKE_EXTRACTION_MODEL)
        #[arg(long)]
        extract_model: Option<String>,
        /// Override the extraction API key (only used in LLM mode;
        /// else config / UTEKE_EXTRACTION_API_KEY / OPENAI_API_KEY)
        #[arg(long)]
        extract_api_key: Option<String>,
        /// Override the extraction base URL for LLM mode
        /// (e.g. http://localhost:11434/v1 for Ollama)
        #[arg(long)]
        extract_base_url: Option<String>,
        /// Max facts to keep per document (0 = default)
        #[arg(long)]
        extract_max_facts: Option<usize>,
        /// Batch import: directory path (imports all .md/.txt/.jsonl files)
        #[arg(long, conflicts_with = "input")]
        batch_dir: Option<String>,
        /// Force document strategy (no LLM extraction) for all files
        #[arg(long, requires = "batch_dir", conflicts_with = "as_memory")]
        as_doc: bool,
        /// Force memory extraction strategy (LLM) for all files
        #[arg(long, requires = "batch_dir", conflicts_with = "as_doc")]
        as_memory: bool,
        /// Dry run: show what would be imported without actually importing
        #[arg(long)]
        dry_run: bool,
        /// Max file size in bytes (default: 1MB)
        #[arg(long, default_value = "1048576")]
        max_size: usize,
        /// Recurse into subdirectories
        #[arg(long, default_value_t = false)]
        recursive: bool,
        /// Timestamp anchor: prepend "[Session date/time: ...]" to the imported
        /// content (text format only) so recall can answer temporal questions
        /// (#1232). Accepts RFC 3339, "YYYY-MM-DD HH:MM:SS", or "YYYY-MM-DD".
        #[arg(long)]
        timestamp: Option<String>,
        /// JSON/JSONL only: store the rows without a vector and embed them
        /// later with `uteke repair --reembed [--limit N]` (#1608). The import
        /// does not wait on the embedder; rows are keyword-searchable at once,
        /// and only exact copies are skipped as duplicates.
        #[arg(long, conflicts_with_all = ["full", "extract", "batch_dir"])]
        defer_embed: bool,
        /// JSON/JSONL only: skip a live row whose content matches only a
        /// deprecated copy (forgotten, superseded, consolidated or pruned)
        /// instead of importing it as a new live memory (#1716). A skipped row
        /// counts as a duplicate.
        #[arg(long, conflicts_with_all = ["full", "extract", "batch_dir"])]
        skip_deprecated_copies: bool,
    },
    /// Generate shell completions
    Completions {
        /// Shell type
        shell: Shell,
    },
    /// Initialize uteke integration for an AI agent
    Init {
        /// Agent type: pi, claude, cursor, opencode, hermes
        #[arg(long, default_value = "pi")]
        agent: String,
        /// For --agent hermes: install the memory-provider plugin (automatic
        /// recall + extraction as Hermes's default memory) instead of the
        /// uteke-tool plugin (manual HTTP-backed actions).
        #[arg(long, default_value_t = false)]
        memory_provider: bool,
    },
    /// Memory aging: status, preview cleanup, cleanup
    Aging {
        #[command(subcommand)]
        command: AgingCommands,
    },
    /// Removed: prints a no-op so an existing `eval "$(uteke hook zsh)"` in a
    /// shell config keeps working; a project store is set with `.uteke/uteke.toml`.
    #[command(hide = true)]
    Hook {
        /// Shell type: bash, zsh, fish
        shell: SupportedShell,
    },
    /// Install the capture and recall hooks of an agent app (#1465):
    /// claude, codex, cursor; pi and hermes get their memory-provider plugin.
    /// Run again to refresh them; `disconnect` removes exactly them.
    Connect {
        /// Agent app: claude, codex, cursor, pi, hermes
        agent: String,
        /// Show what would change and write nothing
        #[arg(long)]
        dry_run: bool,
        /// Write this binary's absolute path into the hook commands instead of
        /// resolving `uteke` through PATH (re-run after the binary moves)
        #[arg(long)]
        absolute_path: bool,
        /// Wire the hook commands to a remote endpoint (#1822): the hooks' uteke
        /// calls then carry the cloud-mode environment (#1791). The value is
        /// the API base, e.g. --cloud https://uteke.app/api/v2 for Uteke Cloud.
        /// Needs a token: --cloud-token-file, or
        /// UTEKE_CLOUD_TOKEN in this shell. Hook agents only (claude, codex,
        /// cursor).
        #[arg(long)]
        cloud: Option<String>,
        /// The file the cloud token lives in. The hook commands re-read it on
        /// every run, so the token never lands in the agent config and can be
        /// rotated without re-connecting.
        #[arg(long)]
        cloud_token_file: Option<String>,
    },
    /// Remove the hooks `uteke connect` installed, leaving everything else
    Disconnect {
        /// Agent app: claude, codex, cursor, pi, hermes
        agent: String,
        /// Show what would change and write nothing
        #[arg(long)]
        dry_run: bool,
    },
    /// Run one agent hook event (what `uteke connect` installs). Reads the
    /// agent's payload from stdin; always exits 0 and logs errors to
    /// ~/.codecora/uteke/hook.log.
    #[command(hide = true)]
    HookRun {
        /// session-start, prompt or stop
        event: String,
        /// The agent the payload comes from
        #[arg(long, default_value = "claude")]
        agent: String,
    },
    /// Open the read-only browser viewer: lists memories, namespaces, rooms and
    /// health on a loopback page guarded by a per-launch token (printed as the
    /// URL). Runs `uteke-serve --viewer`; Ctrl+C stops it.
    View {
        /// Port to listen on (default 8768; 0 picks a free one)
        #[arg(long)]
        port: Option<u16>,
        /// Address to bind (default 127.0.0.1). A non-loopback address is
        /// refused unless the server auth token (UTEKE_AUTH_TOKEN) is set.
        #[arg(long)]
        host: Option<String>,
    },
    /// Print the state of every connected agent's hooks as JSON (what `uteke
    /// doctor` reports under `agent_hooks`). Run by `uteke upgrade` on the new
    /// binary; needs no store.
    #[command(hide = true)]
    HookStatus,
    /// Namespace management: list, stats
    Namespace {
        #[command(subcommand)]
        command: NamespaceCommands,
    },
    /// Manage tags: list, rename, delete
    Tags {
        #[command(subcommand)]
        command: TagCommands,
    },
    /// Prune deprecated memories (auto-forget with TTL)
    Prune {
        /// TTL in days — deprecate memories older than this
        #[arg(long, default_value = "30")]
        ttl: u32,
        /// Dry run — show what would be pruned without deleting
        #[arg(long)]
        dry_run: bool,
    },
    /// Memory lifecycle management (#935): cycle, promote, status
    Lifecycle {
        #[command(subcommand)]
        command: LifecycleCommands,
    },
    /// Consolidate near-duplicate memories
    Consolidate {
        /// Similarity threshold (0.0-1.0) for detecting duplicates
        #[arg(long, default_value = "0.90")]
        threshold: f32,
        /// Dry run — show duplicates without merging
        #[arg(long)]
        dry_run: bool,
    },
    /// Pin a memory so it never decays
    Pin {
        /// Memory ID (UUID)
        id: String,
    },
    /// Unpin a memory
    Unpin {
        /// Memory ID (UUID)
        id: String,
    },
    /// Record feedback on a memory's usefulness (#718)
    ///
    /// Boosts (helpful) or reduces (unhelpful) the memory's importance score.
    /// Helpful: +0.05, Unhelpful: -0.10 (asymmetric — penalty > reward).
    Feedback {
        /// Memory ID (UUID)
        id: String,
        #[command(subcommand)]
        action: FeedbackAction,
    },
    /// Recalculate importance scores for all memories
    Importance,
    /// Room management: list, stats, recall
    Room {
        #[command(subcommand)]
        command: RoomCommands,
    },
    /// Run performance benchmarks with synthetic data
    Bench {
        /// Memory counts to benchmark (default: 100, 1000, 10000)
        #[arg(long, value_delimiter = ',', default_value = "100,1000,10000")]
        counts: Vec<usize>,
        /// Output as JSON
        #[arg(long)]
        json: bool,
    },
    /// Knowledge graph operations
    Graph {
        #[command(subcommand)]
        command: GraphCommands,
    },
    /// List auto-wired edges for a memory (v8, #346)
    Edges {
        /// Memory ID (UUID)
        id: String,
        /// Multi-hop traversal depth. 0 (default) = list direct edges only.
        /// N>0 performs BFS across the edge table and returns reachable memory ids.
        #[arg(long, default_value = "0")]
        deep: usize,
        /// Filter by edge direction: `incoming`, `outgoing`, or `both` (default).
        ///
        /// `incoming` is useful for viewing backlinks (#350).
        #[arg(long, default_value = "both")]
        direction: String,
    },
    /// Rebuild `referenced_by` backlinks from existing forward edges (#350)
    RebuildBacklinks {
        /// Show only the count, no per-row detail (default: false)
        #[arg(long)]
        quiet: bool,
    },
    /// Run the full maintenance pipeline: lint → backlinks → dedup → orphans → compact → verify (#353)
    Dream {
        /// Comma-separated list of phases to run (default: all)
        #[arg(long, value_delimiter = ',')]
        phases: Vec<String>,
        /// Phases to skip (comma-separated)
        #[arg(long, value_delimiter = ',')]
        skip: Vec<String>,
        /// Dry-run mode: report only, make no changes
        #[arg(long)]
        dry_run: bool,
        /// Quiet mode: warnings/errors only
        #[arg(long)]
        quiet: bool,
    },
    /// Find orphan memories — disconnected nodes with low importance (#351)
    Orphans {
        /// Importance threshold below which a memory is a candidate (default 0.3)
        #[arg(long)]
        threshold: Option<f64>,
        /// Maximum results (0 = all, default 50)
        #[arg(long, default_value = "50")]
        limit: usize,
    },
    /// Show timeline events for a memory (audit log, #347)
    Timeline {
        /// Memory ID (UUID)
        id: String,
        /// Maximum events to return (0 = all)
        #[arg(long, default_value = "20")]
        limit: usize,
    },
    /// Show the full provenance report for a memory (#1172)
    Provenance {
        /// Memory ID (UUID)
        id: String,
    },
    /// Resolve a conflict: mark old_id superseded by new_id (#1053)
    Supersede {
        /// Full UUID or unambiguous prefix of the STALE memory
        old: String,
        /// Full UUID or unambiguous prefix of the CURRENT memory
        new: String,
        /// Why it was superseded (stored on the deprecation)
        #[arg(long)]
        reason: Option<String>,
    },
    /// Inspect the contradiction resolution ledger (#1172)
    Contradictions {
        #[command(subcommand)]
        command: ContradictionCommands,
    },
    /// Document operations — wiki/knowledge base (#406, #411)
    Doc {
        #[command(subcommand)]
        command: DocCommands,
    },
    /// Personal skill library — index, search and approve local skills (#1731)
    ///
    /// A skill is a directory with a SKILL.md. The library indexes the skills
    /// of this machine (never modifying their files), finds the few that fit
    /// a task by meaning, spots near-duplicates, and records which exact
    /// version a human approved.
    Skill {
        #[command(subcommand)]
        command: SkillCommands,
    },
    /// Check for updates and upgrade to the latest version
    Upgrade {
        /// Skip confirmation prompt
        #[arg(long, short)]
        yes: bool,
    },
    /// Interactive onboarding — detect install, pick agent, toggle features, showcase
    Onboard {
        /// Skip interactive prompts and use defaults (non-TTY mode)
        #[arg(long)]
        yes: bool,
        /// Agent to configure (skip agent selection prompt)
        #[arg(long)]
        agent: Option<String>,
        /// Namespace to use (skip namespace prompt)
        #[arg(long)]
        namespace: Option<String>,
    },
}

/// Skill library subcommands (#1731).
#[derive(Subcommand)]
pub enum SkillCommands {
    /// Index the skills under a directory
    ///
    /// Reads every skill directory (one with a SKILL.md) under <dir>, up to
    /// 3 levels deep, without modifying a file; records its package hash and
    /// embeds its text files for search. New bytes make a new draft version
    /// (an earlier approval becomes stale). Reports skills close to ones
    /// already in the library. Needs the embedding model.
    Index {
        /// Directory with skills, or a single skill directory
        dir: String,
        /// Who owns the skills (recorded on new skills; at most 128 characters)
        #[arg(long)]
        owner: Option<String>,
        /// Who is indexing (recorded in the ledger; at most 128 characters)
        #[arg(long)]
        actor: Option<String>,
    },
    /// Search the library by meaning and keywords
    Search {
        /// What the task needs (at most 2000 characters)
        query: String,
        /// Maximum skills (1 to 50)
        #[arg(long, default_value = "5")]
        limit: usize,
        /// Search mode: semantic, fts, or hybrid (default)
        #[arg(long, default_value = "hybrid")]
        mode: String,
        /// Only skills whose current version is approved
        #[arg(long)]
        approved: bool,
    },
    /// List the skills of the library
    List {
        /// Only skills whose current version is draft or approved
        #[arg(long)]
        status: Option<String>,
        /// Maximum skills (1 to 200)
        #[arg(long, default_value = "50")]
        limit: usize,
    },
    /// Show a skill: current version, hash, files, usage, history
    Show {
        /// Skill slug
        slug: String,
    },
    /// Skills close to a skill, or to a draft text that is not stored
    ///
    /// Compares SKILL.md document vectors (the same as `doc similar`):
    /// `possible_duplicate` at 0.92 and above, `similar_to` at 0.80 and above.
    Similar {
        /// Skill slug (omit with --text or --file)
        slug: Option<String>,
        /// Draft text instead of a stored skill
        #[arg(long, conflicts_with_all = ["slug", "file"])]
        text: Option<String>,
        /// Read the draft text from a file (use - for stdin)
        #[arg(long, conflicts_with_all = ["slug", "text"])]
        file: Option<String>,
        /// Minimum cosine similarity, 0 to 1 (default: the configured similar_to threshold, 0.80)
        #[arg(long, allow_negative_numbers = true)]
        threshold: Option<f32>,
        /// Maximum results (1 to 100)
        #[arg(long, default_value = "10")]
        limit: usize,
    },
    /// Check SKILL.md frontmatter: a directory, or the indexed library
    ///
    /// With <dir>, reads the skills there (no store needed). Without, reports
    /// what the last index found for each skill in the library. Exits with an
    /// error when a skill is invalid.
    Lint {
        /// Directory with skills (omit to lint the indexed library)
        dir: Option<String>,
    },
    /// Approve version <slug>@<hash> of a skill
    ///
    /// Records the hash a client checks before loading the skill. The hash is
    /// the package hash shown by `skill show`, `sha256:<hex>` (the same hash
    /// tole computes; see docs/cli-reference.md), with or without the
    /// `sha256:` prefix, or a prefix of at least 12 hex digits. Only the
    /// current, valid version can be approved.
    Approve {
        /// <slug>@<hash>
        reference: String,
        /// Who approves (recorded in the ledger; at most 128 characters)
        #[arg(long)]
        actor: Option<String>,
    },
    /// Count that a skill was recalled, loaded, succeeded or failed
    Record {
        /// Skill slug
        slug: String,
        /// recalled, loaded, succeeded or failed
        event: String,
    },
    /// Upload the skills under a directory to Uteke Cloud as draft versions
    ///
    /// Reads every skill directory under <dir> (or <dir> itself), checks its
    /// SKILL.md with the local rules, and uploads the package. Cloud answers
    /// with the package hash it computed; it must equal the local one. A
    /// push always makes a draft: an admin approves it in Cloud. Talks to the
    /// remote in UTEKE_BASE_URL with the key in UTEKE_CLOUD_TOKEN; the local
    /// store is not opened. Files must be UTF-8 text.
    Push {
        /// Directory with skills, or a single skill directory
        dir: String,
        /// Check and report what would be uploaded, upload nothing
        #[arg(long)]
        dry_run: bool,
    },
    /// Download the approved version of a skill from Uteke Cloud
    ///
    /// Fetches the files of the approved version, checks that their package
    /// hash equals the approved hash, and only then writes <dir>/<slug>.
    /// Nothing is written when the hash differs or the skill has no approved
    /// version. Talks to the remote in UTEKE_BASE_URL with the key in
    /// UTEKE_CLOUD_TOKEN; the local store is not opened.
    Pull {
        /// Skill slug
        slug: String,
        /// Directory to put <slug> in (default: the current directory)
        #[arg(long, default_value = ".")]
        dir: String,
        /// Replace <dir>/<slug> when it already holds a skill (the old one is kept for
        /// `skill rollback`)
        #[arg(long)]
        force: bool,
    },
    /// Show which pulled skills have a newer approved version
    ///
    /// Compares every skill `skill pull` installed in <dir> with Uteke Cloud:
    /// current, outdated, replaced by another skill, or no longer approved.
    /// Also says which ones were edited here. Changes nothing. Talks to the
    /// remote in UTEKE_BASE_URL with the key in UTEKE_CLOUD_TOKEN.
    Outdated {
        /// Directory the skills were pulled into (default: the current directory)
        #[arg(long, default_value = ".")]
        dir: String,
    },
    /// Update pulled skills to their approved version
    ///
    /// Downloads and checks each outdated skill as `skill pull` does. A skill
    /// edited here is refused without --force. The version an update replaces
    /// is kept for `skill rollback`.
    Update {
        /// Skill slugs (or --all)
        #[arg(required_unless_present = "all", conflicts_with = "all")]
        slugs: Vec<String>,
        /// Every skill pulled into <dir>
        #[arg(long)]
        all: bool,
        /// Directory the skills were pulled into (default: the current directory)
        #[arg(long, default_value = ".")]
        dir: String,
        /// Also replace skills that were edited here
        #[arg(long)]
        force: bool,
        /// Report what would be updated, change nothing
        #[arg(long)]
        dry_run: bool,
    },
    /// Go back to the version of a skill that the last update replaced
    ///
    /// Swaps the installed files with the ones kept by `skill update` or
    /// `skill pull --force`; running it again swaps back. Works offline.
    Rollback {
        /// Skill slug
        slug: String,
        /// Directory the skill was pulled into (default: the current directory)
        #[arg(long, default_value = ".")]
        dir: String,
    },
}

/// Document subcommands (#411, #438).
#[derive(Subcommand)]
pub enum DocCommands {
    /// Create or update a document from a file or stdin
    Create {
        /// Document slug (URL-friendly identifier)
        slug: String,
        /// Document title
        #[arg(long)]
        title: Option<String>,
        /// Read content from file (use - for stdin)
        #[arg(long)]
        file: Option<String>,
        /// Inline content (alternative to --file)
        #[arg(long)]
        content: Option<String>,
        /// Tags (comma-separated)
        #[arg(long, value_delimiter = ',')]
        tags: Vec<String>,
        /// Parent document slug (for hierarchical documents, #438)
        #[arg(long)]
        parent: Option<String>,
    },
    /// Get a document by slug or ID
    Get {
        /// Document slug or ID
        id_or_slug: String,
    },
    /// List documents
    List {
        /// Maximum results
        #[arg(long, default_value = "20")]
        limit: usize,
        /// Show as tree hierarchy (#438)
        #[arg(long)]
        tree: bool,
        /// Only list documents in this namespace (#1268)
        #[arg(long)]
        namespace: Option<String>,
    },
    /// List children of a document (#438)
    Children {
        /// Parent document slug or ID
        parent: String,
        /// Maximum results
        #[arg(long, default_value = "20")]
        limit: usize,
    },
    /// Move a document to a new parent or root (#438)
    Move {
        /// Document slug or ID to move
        id_or_slug: String,
        /// New parent document slug (omit to move to root)
        #[arg(long)]
        parent: Option<String>,
    },
    /// Show breadcrumb path from root to a document (#438)
    Breadcrumbs {
        /// Document slug or ID
        id_or_slug: String,
    },
    /// List all descendants of a document (#438)
    Descendants {
        /// Document slug or ID
        id_or_slug: String,
        /// Maximum depth (0 = unlimited)
        #[arg(long, default_value = "0")]
        max_depth: u32,
        /// Maximum results
        #[arg(long, default_value = "50")]
        limit: usize,
    },
    /// Search documents by query (semantic + FTS5)
    Search {
        /// Search query
        query: String,
        /// Maximum results
        #[arg(long, default_value = "10")]
        limit: usize,
        /// Search mode: semantic, fts, or hybrid (default)
        #[arg(long, default_value = "hybrid")]
        mode: String,
    },
    /// Documents close to a document, or to a draft text that is not stored (#1730)
    ///
    /// Compares the document vector (the mean of the chunk vectors) with every
    /// other document: `possible_duplicate` at 0.92 and above, `similar_to` at
    /// 0.80 and above (`[doc_similarity]` in uteke.toml). Give a slug, or
    /// `--text` / `--file` for a draft: nothing is stored either way. Documents
    /// without vectors (`uteke repair --reembed` fills them) are skipped.
    Similar {
        /// Document slug or ID (omit with --text or --file)
        slug: Option<String>,
        /// Candidate text instead of a stored document
        #[arg(long, conflicts_with_all = ["slug", "file"])]
        text: Option<String>,
        /// Read the candidate text from a file (use - for stdin)
        #[arg(long, conflicts_with_all = ["slug", "text"])]
        file: Option<String>,
        /// Minimum cosine similarity, 0 to 1 (default: the configured similar_to threshold, 0.80)
        #[arg(long, allow_negative_numbers = true)]
        threshold: Option<f32>,
        /// Maximum results (1 to 100)
        #[arg(long, default_value = "10")]
        limit: usize,
        /// Only compare with documents in this namespace
        #[arg(long)]
        namespace: Option<String>,
    },
    /// Report near-duplicate documents of a namespace or a subtree (#1730)
    ///
    /// Lists the pairs at or above the duplicate threshold (default 0.92,
    /// `[doc_similarity] duplicate_threshold`) and the groups they form.
    Duplicates {
        /// Only documents under this document (itself included)
        #[arg(long)]
        subtree: Option<String>,
        /// Only documents in this namespace
        #[arg(long)]
        namespace: Option<String>,
        /// Minimum cosine similarity, 0 to 1 (default: the configured possible_duplicate threshold, 0.92)
        #[arg(long, allow_negative_numbers = true)]
        threshold: Option<f32>,
        /// Maximum pairs listed (1 to 500); the groups always cover every pair
        #[arg(long, default_value = "50")]
        limit: usize,
    },
    /// Partially update a document — only provided fields are changed (#589)
    Update {
        /// Document slug or ID
        id_or_slug: String,
        /// New title (optional — no chunk rebuild)
        #[arg(long)]
        title: Option<String>,
        /// New content (triggers chunk rebuild)
        #[arg(long)]
        content: Option<String>,
        /// Read new content from file (use - for stdin; triggers chunk rebuild)
        #[arg(long)]
        file: Option<String>,
        /// Replace tags (comma-separated)
        #[arg(long, value_delimiter = ',')]
        tags: Vec<String>,
        /// Replace metadata (JSON string)
        #[arg(long)]
        metadata: Option<String>,
    },
    /// Delete a document by ID (cascades to children, #438)
    Delete {
        /// Document ID
        id: String,
    },
    /// Export all documents as Markdown (or JSON with --json)
    Export {
        /// Output file (default: stdout)
        #[arg(long)]
        output: Option<String>,
        /// Prefix each Markdown document with YAML front-matter (slug, title,
        /// tags, parent slug) so the hierarchy survives; ignored with --json
        #[arg(long)]
        front_matter: bool,
    },
}

/// Subcommands for knowledge graph operations.
#[derive(Subcommand)]
pub enum GraphCommands {
    /// List all graph nodes
    Nodes {
        /// Filter by entity type
        #[arg(long)]
        entity_type: Option<String>,
    },
    /// List all graph edges
    Edges {
        /// Filter by relation type
        #[arg(long)]
        relation: Option<String>,
    },
    /// Find neighbors of a node (outgoing edges via BFS)
    Neighbors {
        /// Node label
        label: String,
        /// Max traversal depth
        #[arg(long, default_value = "1")]
        depth: usize,
    },
    /// Find shortest path between two nodes (BFS)
    Path {
        /// Source node label
        source: String,
        /// Target node label
        target: String,
        /// Max search depth
        #[arg(long, default_value = "5")]
        max_depth: usize,
    },
    /// Query edges by relation type
    Query {
        /// Relation type (e.g., "owns", "part_of")
        relation: String,
    },
    /// Show graph statistics
    Stats,
}

/// Subcommands for tag management.
#[derive(Subcommand)]
pub enum TagCommands {
    /// List all tags with usage counts
    List {
        /// Sort by count (descending) instead of alphabetical
        #[arg(long)]
        by_count: bool,
    },
    /// Rename a tag across all memories
    Rename {
        /// Current tag name
        old: String,
        /// New tag name
        new: String,
    },
    /// Delete a tag from all memories
    Delete {
        /// Tag name to delete
        tag: String,
        /// Skip confirmation prompt
        #[arg(long)]
        confirm: bool,
    },
}

/// Subcommands for the contradiction resolution ledger (#1172).
#[derive(Subcommand)]
pub enum ContradictionCommands {
    /// List superseded-but-not-restored memories (the resolution ledger)
    List {
        /// Filter by namespace
        #[arg(long)]
        namespace: Option<String>,
        /// Maximum entries to show
        #[arg(long, default_value = "50")]
        limit: usize,
    },
    /// Restore a superseded memory — undoes the supersession pair
    Undo {
        /// Memory ID (UUID) of the retired memory to restore
        id: String,
    },
}

/// Subcommands for namespace management.
#[derive(Subcommand)]
pub enum NamespaceCommands {
    /// List all namespaces with memory counts
    List,
    /// Show stats for a specific namespace
    Stats {
        /// Namespace name
        name: String,
    },
    /// Set default namespace in config
    Switch {
        /// Namespace name to set as default
        name: String,
    },
    /// Move a memory to another namespace (#1181)
    Move {
        /// Memory ID
        id: String,
        /// Target namespace
        namespace: String,
    },
    /// Rename a namespace — merges into the target when it already exists (#1181)
    Rename {
        /// Current namespace name
        from: String,
        /// New namespace name
        to: String,
    },
    /// Delete a namespace with an explicit strategy for its memories (#1181)
    Delete {
        /// Namespace to delete
        name: String,
        /// What happens to its memories: refuse (default), merge, deprecate
        #[arg(long, default_value = "refuse")]
        strategy: String,
        /// Target namespace when strategy = merge
        #[arg(long)]
        target: Option<String>,
        /// Confirm the deletion (required)
        #[arg(long)]
        confirm: bool,
    },
    /// Move namespaces into rooms, tags, author or source from a TOML map (#1427).
    /// Dry run by default; --apply writes a full export next to the store first.
    Migrate {
        /// TOML map file: one `[map."<namespace>"]` table per namespace with
        /// room, tag, author and/or source, or `drop = true`
        #[arg(long)]
        map: std::path::PathBuf,
        /// Apply the map (default: dry run, nothing is written)
        #[arg(long)]
        apply: bool,
        /// Allow `drop = true` entries to soft-delete their memories
        #[arg(long)]
        allow_drop: bool,
    },
}

/// Feedback actions for trust scoring (#718).
#[derive(Subcommand, Clone)]
pub enum FeedbackAction {
    /// Mark memory as helpful: importance += 0.05
    Helpful,
    /// Mark memory as unhelpful: importance -= 0.10
    Unhelpful,
}

/// Subcommands for room management.
#[derive(Subcommand)]
pub enum RoomCommands {
    /// Create a new room explicitly (#393)
    Create {
        /// Room ID (unique identifier)
        room_id: String,
        /// Optional title for the room
        #[arg(long)]
        title: Option<String>,
    },
    /// Rename a room — registry row and all member/document links move together (#1202)
    Rename {
        /// Current room ID
        old_id: String,
        /// New room ID
        new_id: String,
    },
    /// Update a room's title and/or description (#1202)
    Update {
        /// Room ID
        room_id: String,
        /// New title (omit to keep the current one)
        #[arg(long)]
        title: Option<String>,
        /// New description (omit to keep the current one)
        #[arg(long)]
        description: Option<String>,
    },
    /// Move a memory from one room to another, preserving link provenance (#1202)
    MoveMemory {
        /// Memory ID
        memory_id: String,
        /// Source room ID (the memory must be a member)
        #[arg(long = "from")]
        from_room: String,
        /// Target room ID (must exist)
        #[arg(long = "to")]
        to_room: String,
    },
    /// Add an existing memory to a room without copying it (#1589)
    Link {
        /// Memory ID (full UUID or unambiguous prefix)
        memory_id: String,
        /// Room ID (must exist)
        room: String,
        /// Who adds it (default: anonymous)
        #[arg(long)]
        author: Option<String>,
    },
    /// List all rooms
    List {
        /// Filter by namespace
        #[arg(long)]
        namespace: Option<String>,
    },
    /// Show room statistics and participants
    Stats {
        /// Room ID
        room_id: String,
    },
    /// Find rooms for a topic (#1704)
    ///
    /// Fuses a match on room id, title and description with the rooms of the
    /// memories a recall of the query finds, so an untitled room is still
    /// found by its content. Keep the query short (2-3 keywords).
    ///
    /// Examples:
    ///   uteke room search "tole gateway"
    ///   uteke room search budget --limit 5 --json
    Search {
        /// What the room is about
        query: String,
        /// Maximum rooms to return (default 10, max 100)
        #[arg(long, default_value_t = 10)]
        limit: usize,
        /// Only rooms of this namespace
        #[arg(long)]
        namespace: Option<String>,
    },
    /// Recall all memories in a room (cross-namespace)
    ///
    /// Examples:
    ///   uteke room recall engineering                    # all memories
    ///   uteke room recall engineering "caching strategy" # semantic search
    ///   uteke room recall engineering --author alice     # filter by author
    Recall {
        /// Room ID
        room_id: String,
        /// Semantic query (optional positional) — rank memories by relevance.
        /// Equivalent to --query. Use when you want natural `room recall <id> "<query>"` syntax.
        query: Option<String>,
        /// Semantic query (flag form) — same as positional query.
        /// If both are given, positional takes precedence.
        #[arg(long = "query", visible_alias = "query-flag")]
        query_flag: Option<String>,
        /// Filter by author
        #[arg(long)]
        author: Option<String>,
        /// Maximum results to return (0 = all, default for bounded room contexts)
        #[arg(long, default_value = "0")]
        limit: usize,
        /// Minimum similarity score (0.0-1.0). Only used with --query.
        #[arg(long, alias = "min-score")]
        min: Option<f32>,
    },
    /// Delete a room (memories are NOT deleted, only room links)
    Delete {
        /// Room ID
        room_id: String,
        /// Skip confirmation prompt
        #[arg(long)]
        confirm: bool,
    },
    /// Generate a summary of room discussion (topic clustering, no LLM needed)
    Summary {
        /// Room ID
        room_id: String,
    },
    /// Generate a structured document from room memories (API: POST /room/summary)
    Document {
        /// Room ID
        room_id: String,
    },
    /// Link a document to a room
    AddDocument {
        /// Room ID
        room_id: String,
        /// Document slug
        doc_slug: String,
    },
    /// Unlink a document from a room
    RemoveDocument {
        /// Room ID
        room_id: String,
        /// Document slug
        doc_slug: String,
    },
    /// List documents linked to a room
    ListDocuments {
        /// Room ID
        room_id: String,
    },
    /// List rooms that reference a document
    ListRooms {
        /// Document slug
        doc_slug: String,
    },
    /// Consolidate a room's memories into fewer, denser records (#1088).
    ///
    /// Dry-run by default: shows the batching plan and estimated LLM calls
    /// without contacting any API. Pass --apply to execute (requires
    /// extraction LLM config in uteke.toml or UTEKE_* env vars).
    Consolidate {
        /// Room ID
        room_id: String,
        /// Execute the plan (LLM calls + store writes). Omit for dry-run.
        #[arg(long)]
        apply: bool,
        /// Max LLM requests for this run (default 10, failed calls count too)
        #[arg(long, default_value_t = 10)]
        max_calls: usize,
    },
}

/// Subcommands for memory aging operations.
#[derive(Subcommand)]
pub enum AgingCommands {
    /// Show aging status: hot, warm, cold, never-accessed counts
    Status,
    /// Preview memories eligible for cleanup (dry-run)
    Preview {
        /// Minimum age in days for a memory to be considered aged
        #[arg(long, default_value = "180")]
        older_than_days: u32,
        /// Maximum access count threshold
        #[arg(long, default_value = "1")]
        max_access_count: u32,
    },
    /// Delete aged memories (use --yes to skip confirmation)
    Cleanup {
        /// Minimum age in days for a memory to be considered aged
        #[arg(long, default_value = "180")]
        older_than_days: u32,
        /// Maximum access count threshold
        #[arg(long, default_value = "1")]
        max_access_count: u32,
        /// Skip confirmation prompt
        #[arg(long)]
        yes: bool,
        /// Preview what would be deleted without actually deleting
        #[arg(long)]
        dry_run: bool,
    },
}

/// Subcommands for memory lifecycle management (#935).
#[derive(Subcommand)]
pub enum LifecycleCommands {
    /// Run one lifecycle cycle: soft-deprecate aged memories (cap-limited) + auto-prune
    Cycle {
        /// Namespace to target (default: all)
        #[arg(long)]
        namespace: Option<String>,
    },
    /// Promote a deprecated memory back to active
    Promote {
        /// Memory ID to promote
        id: String,
    },
    /// Show lifecycle status: active vs deprecated counts, config summary
    Status {
        /// Namespace to check (default: all)
        #[arg(long)]
        namespace: Option<String>,
    },
}

#[cfg(test)]
mod skill_coverage {
    use super::Cli;
    use clap::CommandFactory;

    /// Every CLI command (and nested subcommand) must appear in the bundled
    /// SKILL.md as `uteke <name>` / `uteke <parent> <name>`. Version parity
    /// alone let the skill drift from the real command surface.
    #[test]
    fn skill_documents_every_command() {
        let skill = include_str!("../assets/uteke-memory-skill.md");
        // Meta/plumbing commands that are not agent-facing workflow.
        const EXEMPT: &[&str] = &["help"];

        let root = Cli::command();
        let mut missing = Vec::new();
        for cmd in root.get_subcommands() {
            let name = cmd.get_name();
            // Hidden commands (e.g. the removed `hook`) are not offered to agents.
            if EXEMPT.contains(&name) || cmd.is_hide_set() {
                continue;
            }
            if !skill.contains(&format!("uteke {name}")) {
                missing.push(format!("uteke {name}"));
            }
            for sub in cmd.get_subcommands() {
                let sub_name = sub.get_name();
                if EXEMPT.contains(&sub_name) {
                    continue;
                }
                let needle = format!("uteke {name} {sub_name}");
                // Aliases such as `lifecycle <cycle|promote|status>` are
                // documented compactly; accept the sub name inside that form.
                let compact =
                    skill.contains(&format!("uteke {name} <")) && skill.contains(sub_name);
                if !skill.contains(&needle) && !compact {
                    missing.push(needle);
                }
            }
        }
        assert!(
            missing.is_empty(),
            "SKILL.md (assets/uteke-memory-skill.md + .agents copy) is missing: {missing:?}"
        );
    }
}

#[cfg(test)]
mod min_score_alias {
    use super::{Cli, Commands};
    use clap::Parser;

    /// `--min-score` is the long name scripts and the pi adapter used (#1593).
    #[test]
    fn recall_accepts_min_score_as_an_alias_of_min() {
        for flag in ["--min", "--min-score"] {
            let cli = Cli::try_parse_from(["uteke", "recall", "q", flag, "0.25"])
                .unwrap_or_else(|e| panic!("{flag}: {e}"));
            match cli.command {
                Commands::Recall { min, .. } => assert_eq!(min, Some(0.25), "{flag}"),
                _ => panic!("not a recall command"),
            }
        }
    }
}
