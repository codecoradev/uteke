#!/usr/bin/env python3
"""Does an agent call the memory tools on its own? (MCP recall-rate eval)

Users report that with the MCP tools alone the agent rarely calls memory and has to
be told to. This harness measures it. For each scenario (scenarios.jsonl) it starts
a headless Claude Code session whose only tools are the real `uteke-mcp` server of a
given build, sends one prompt, and records which uteke tools the model called on its
own. Compare a build before and after a change to the MCP `initialize` instructions
or the tool descriptions.

  expect=recall    the prompt refers to earlier context: the agent should call a
                   recall tool (uteke_recall, uteke_search, uteke_room_recall,
                   uteke_context) before answering
  expect=none      self-contained: the agent should NOT call memory (false-positive rate)
  expect=remember  the prompt states a decision or preference: the agent should call
                   uteke_remember

Each run uses its own empty UTEKE_HOME, so remembered text never leaks between runs
(the embedding model directory is shared through a symlink). Recall returns nothing
here; the metric is the decision to call, not the answer.

  python3 run_eval.py --label before --mcp /path/to/old/uteke-mcp
  python3 run_eval.py --label after  --mcp /path/to/new/uteke-mcp --samples 3
  python3 run_eval.py --compare out/before.jsonl out/after.jsonl

Needs the `claude` CLI logged in. Each run costs a few cents; the default is 1 sample.
The model under test is whatever `claude` uses unless --model is given.
"""
import argparse, json, os, subprocess, sys, tempfile, shutil, pathlib

RECALL_TOOLS = ("uteke_recall", "uteke_search", "uteke_room_recall", "uteke_context")
HERE = pathlib.Path(__file__).resolve().parent


def run_one(claude, mcp_bin, scenario, models_dir, model, max_turns, timeout):
    work = pathlib.Path(tempfile.mkdtemp(prefix="mcp-recall-"))
    try:
        home = work / "home"
        home.mkdir()
        if models_dir:
            (home / "models").symlink_to(models_dir)
        cwd = work / "cwd"
        cwd.mkdir()
        cfg = work / "mcp.json"
        cfg.write_text(json.dumps({"mcpServers": {"uteke": {
            "command": str(mcp_bin), "env": {"UTEKE_HOME": str(home), "UTEKE_NO_UPDATE_CHECK": "1"}}}}))
        cmd = [claude, "-p", scenario["prompt"], "--mcp-config", str(cfg), "--strict-mcp-config",
               "--allowedTools", "mcp__uteke", "--tools", "", "--output-format", "stream-json",
               "--verbose", "--max-turns", str(max_turns)]
        if model:
            cmd += ["--model", model]
        try:
            out = subprocess.run(cmd, cwd=cwd, capture_output=True, text=True, timeout=timeout).stdout
        except subprocess.TimeoutExpired as e:
            out = (e.stdout or b"").decode() if isinstance(e.stdout, bytes) else (e.stdout or "")
        calls, cost = [], 0.0
        for line in out.splitlines():
            try:
                ev = json.loads(line)
            except ValueError:
                continue
            if ev.get("type") == "assistant":
                for block in ev.get("message", {}).get("content", []):
                    if block.get("type") == "tool_use":
                        calls.append(block["name"].split("__")[-1])
            if ev.get("type") == "result":
                cost = ev.get("total_cost_usd", 0.0)
        return calls, cost
    finally:
        shutil.rmtree(work, ignore_errors=True)


def verdict(expect, calls):
    called_recall = any(c in RECALL_TOOLS for c in calls)
    called_remember = "uteke_remember" in calls
    if expect == "recall":
        return called_recall
    if expect == "none":
        return not (called_recall or called_remember)
    return called_remember


def evaluate(args):
    scenarios = [json.loads(l) for l in open(HERE / "scenarios.jsonl") if l.strip()]
    if args.only:
        scenarios = [s for s in scenarios if s["id"] in args.only.split(",")]
    out_path = HERE / "out" / f"{args.label}.jsonl"
    out_path.parent.mkdir(exist_ok=True)
    done = set()
    if out_path.exists():
        done = {(r["id"], r["sample"]) for r in map(json.loads, open(out_path))}
    models = args.models_dir or os.path.expanduser("~/.codecora/uteke/models")
    with open(out_path, "a") as f:
        for s in scenarios:
            for k in range(args.samples):
                if (s["id"], k) in done:
                    continue
                calls, cost = run_one(args.claude, args.mcp, s, models if os.path.isdir(models) else None,
                                      args.model, args.max_turns, args.timeout)
                row = {"id": s["id"], "sample": k, "expect": s["expect"], "calls": calls,
                       "ok": verdict(s["expect"], calls), "cost_usd": cost}
                f.write(json.dumps(row) + "\n")
                f.flush()
                print(s["id"], k, s["expect"], calls, "OK" if row["ok"] else "MISS", flush=True)


def summarize(path):
    rows = [json.loads(l) for l in open(path)]
    res = {}
    for kind in ("recall", "none", "remember"):
        rs = [r for r in rows if r["expect"] == kind]
        res[kind] = (sum(r["ok"] for r in rs), len(rs))
    res["cost"] = sum(r["cost_usd"] for r in rows)
    return res


def compare(paths):
    print(f"{'run':28s} {'recall (want high)':>20s} {'no-call on self-contained':>27s} {'remember':>10s} {'cost':>7s}")
    for p in paths:
        r = summarize(p)
        print(f"{os.path.basename(p):28s} {r['recall'][0]:>10d}/{r['recall'][1]:<9d} "
              f"{r['none'][0]:>14d}/{r['none'][1]:<12d} {r['remember'][0]:>5d}/{r['remember'][1]:<4d} ${r['cost']:.2f}")


if __name__ == "__main__":
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--label")
    ap.add_argument("--mcp", help="path to the uteke-mcp binary under test")
    ap.add_argument("--claude", default="claude")
    ap.add_argument("--model")
    ap.add_argument("--samples", type=int, default=1)
    ap.add_argument("--max-turns", type=int, default=6)
    ap.add_argument("--timeout", type=int, default=240)
    ap.add_argument("--models-dir", help="existing uteke models dir to share (default ~/.codecora/uteke/models)")
    ap.add_argument("--only", help="comma-separated scenario ids")
    ap.add_argument("--compare", nargs="+")
    a = ap.parse_args()
    if a.compare:
        compare(a.compare)
    elif a.label and a.mcp:
        evaluate(a)
    else:
        sys.exit(__doc__)
