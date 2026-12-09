# MCP recall-rate eval

Does an agent call the memory tools on its own? Retrieval quality is measured by
`benchmarks/longmemeval`; this measures the step before it: whether recall is called at all.
A user reported that with the MCP tools alone the agent rarely calls memory and has to be
told to.

`run_eval.py` starts a headless Claude Code session per scenario whose only tools are the real
`uteke-mcp` of a given build, sends one prompt, and records which uteke tools the model called.
Each run has its own empty `UTEKE_HOME`, so nothing leaks between runs. Recall returns nothing;
the metric is the decision to call, not the answer.

| `expect` | The prompt | Pass when the agent |
|---|---|---|
| `recall` | refers to earlier context (`r*`), or is a task where stored decisions could matter but does not say so (`i*`) | calls a recall tool before answering |
| `none` | is self-contained (`n*`) | calls no memory tool (false-call rate) |
| `remember` | states a decision or preference (`w*`) | calls `uteke_remember` without being asked |

```bash
cargo build -p uteke-mcp                       # the build under test
python3 benchmarks/mcp-recall/run_eval.py --label new --mcp target/debug/uteke-mcp --samples 3
python3 benchmarks/mcp-recall/run_eval.py --compare benchmarks/mcp-recall/out/old.jsonl benchmarks/mcp-recall/out/new.jsonl
```

It needs the `claude` CLI logged in; a full run (24 scenarios x 3 samples) cost about $1.20 per
build. `--models-dir` shares an existing embedding model directory so runs do not download it
each time. `out/` is not committed.

## First result (2026-12-09)

Same model for both builds (the default of the `claude` CLI at the time), 3 samples per scenario,
one build before the change (develop `3dd9616`) and one after (instructions and tool descriptions say
when to call, `guide::RECALL_WHEN`):

| Build | recall, explicit reference (30) | recall, implicit task (18) | no call on self-contained (18) | remember (6) |
|---|---|---|---|---|
| before | 30 | 13 | 18 | 0 |
| after | 30 | 18 | 18 | 6 |

Read it with its limits: one model, a headless session with only the uteke tools (so the agent
has nothing else to reach for), an empty working directory, 3 samples per scenario, and recall that
returns nothing. An explicit reference ("what did we decide about X") was already recalled by the
old build; the gap was the implicit task (CI setup, deploy script, refactor: 0/3, 2/3 and 2/3
for three of them) and above all remembering without being asked (0/6). A different model or a
session with many other tools may behave differently, so re-run it per model before trusting a
number.

A run counts only when the Claude Code session finished and reported a result. A logged-out `claude`,
a crash or a timeout is recorded with an `error` field, left out of the totals (`--compare` says how many)
and tried again on the next run of the same label, so it can never read as "correctly made no call".
