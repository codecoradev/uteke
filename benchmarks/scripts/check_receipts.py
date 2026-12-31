#!/usr/bin/env python3
"""Fail when a published benchmark number has no receipts (#1468).

    python3 benchmarks/scripts/check_receipts.py

Checks, from the repository root:

1. Every `benchmarks/*/receipts/<run>/manifest.json` (the TEMPLATE excluded) is
   complete: it names a raw-scores file that exists and matches its sha256, a
   summary and a scope file that exist, and a dataset sha256; and each of its
   `headline_claims` equals the value found in its summary.
2. The README benchmark section links to every receipts directory.
3. The README headline (`NN.N% LongMemEval-S recall@5` or
   `NN.N% recall@5 on LongMemEval-S`) equals the
   `recall_any@5_full500` claim of a receipt: changing the number without a
   receipt fails here.
4. The Uteke column of the README comparison table (470 answerable questions),
   the badge and the strict figure of all 500 questions equal the summary of the
   newest receipt, in README.md and README.id.md (#1889). So a new receipt fails
   here until both files carry its numbers.
5. Every section of the two READMEs that publishes a measured number carries a
   `true-at` stamp (#1889, see `benchmarks/RECEIPTS.md`): the release or commit
   the number is true at, and the file that proves it, which must exist. A stamp
   that names a LongMemEval receipt must name the newest one.

Standard library only. Exit status 1 with one line per problem.
"""
import hashlib
import json
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parents[2]
REQUIRED = ("benchmark", "release", "commit", "dataset", "raw_scores", "summary", "scope", "headline_claims")


def sha256(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for block in iter(lambda: f.read(1 << 20), b""):
            h.update(block)
    return h.hexdigest()


def dig(doc, pointer):
    """`file.json#/a/b` style lookup inside an already loaded summary."""
    node = doc
    for part in pointer.split("/"):
        node = node[part]
    return node


def check_receipt(manifest_path, problems):
    base = manifest_path.parent
    name = str(base.relative_to(ROOT))
    manifest = json.loads(manifest_path.read_text())
    for key in REQUIRED:
        if key not in manifest:
            problems.append(f"{name}: manifest.json has no '{key}'")
    if problems and any(p.startswith(name) for p in problems):
        return None
    if not re.fullmatch(r"[0-9a-f]{64}", manifest["dataset"].get("sha256", "")):
        problems.append(f"{name}: dataset.sha256 is not a sha256")
    raw = (base / manifest["raw_scores"]["file"]).resolve()
    if not raw.is_file():
        problems.append(f"{name}: raw scores file {manifest['raw_scores']['file']} is missing")
    elif sha256(raw) != manifest["raw_scores"]["sha256"]:
        problems.append(f"{name}: raw scores file does not match its sha256")
    for key in ("summary", "scope"):
        if not (base / manifest[key]).is_file():
            problems.append(f"{name}: {key} file {manifest[key]} is missing")
    claims = {}
    summary_file = base / manifest["summary"]
    if summary_file.is_file():
        summary = json.loads(summary_file.read_text())
        for claim in manifest["headline_claims"]:
            pointer = claim["path"].split("#/", 1)[1]
            try:
                found = dig(summary, pointer)
            except (KeyError, TypeError):
                problems.append(f"{name}: claim {claim['id']} points at {claim['path']}, which is not in the summary")
                continue
            if abs(found - claim["value"]) > 1e-9:
                problems.append(f"{name}: claim {claim['id']} says {claim['value']} but the summary has {found}")
            claims[claim["id"]] = claim["value"]
    return name, claims


def benchmark_section(readme):
    # The heading may carry an emoji or not (`## 📊 Benchmarks`, `## Benchmarks`).
    heading = re.search(r"^## (?:📊 )?Benchmarks$", readme, re.M)
    start = heading.start() if heading else -1
    if start < 0:
        return None
    end = readme.find("\n## ", start + 1)
    return readme[start : end if end > 0 else len(readme)]


def published_numbers(text):
    """What a README publishes about the newest run, as `label -> "98.3"`.

    The Indonesian README writes a decimal comma. `None` = not found.
    """
    number = r"(\d+[.,]\d)%"
    patterns = {
        "badge, any@5 of all 500": r"recall@5-(\d+\.\d)%25",
        "table, any@5 of 470": r"^\| \*\*recall_any@5\*\*[^|]*\| \*\*" + number,
        "table, strict@5 of 470": r"^\| \*\*strict recall_all@5\*\*[^|]*\| \*\*" + number,
        "sentence below the table, strict@5 of all 500": r"\(strict: " + number + r"\)",
    }
    found = {}
    for label, pattern in patterns.items():
        m = re.search(pattern, text, re.M)
        found[label] = m.group(1).replace(",", ".") if m else None
    return found


def check_published(name, text, summary, run, problems):
    """Compare one README with the summary of the newest receipt."""
    def percent(part, metric):
        # The summary is rounded to 4 decimals: back to the count first, so the
        # percentage is not rounded twice.
        n = summary[part]["n"]
        return f"{round(summary[part][metric] * n) / n * 100:.1f}"

    want = {
        "badge, any@5 of all 500": percent("full500", "recall_any@5"),
        "table, any@5 of 470": percent("answerable", "recall_any@5"),
        "table, strict@5 of 470": percent("answerable", "recall_all@5"),
        "sentence below the table, strict@5 of all 500": percent("full500", "recall_all@5"),
    }
    for label, shown in published_numbers(text).items():
        expected = want[label]
        if shown is None:
            problems.append(f"{name}: benchmark number not found ({label}); update it or this check")
        elif shown != expected:
            problems.append(f"{name}: {label} says {shown}%, {run}/summary.json says {expected}%: update {name}")


STAMP = re.compile(r"<!-- true-at: (\S+) (\S+) -->")
# What we measure and quote: percentages, times, sizes, "N times" and "N x".
MEASURED = re.compile(r"\d%|~\d+ ?(?:ms|MB|GB)\b|~\d+(?:x|×)")


def check_stamps(name, text, run, problems):
    """Every section with a measured number says where and when it is true."""
    # Links and image addresses are not copy (`98.2%25` in a badge).
    parts = re.split(r"^(?=## )", text, flags=re.M)
    for part in parts:
        title = part.split("\n", 1)[0].lstrip("# ") if part.startswith("## ") else "the header"
        copy = re.sub(r"https?://\S+", "", part)
        if MEASURED.search(copy) and not STAMP.search(part):
            problems.append(
                f"{name}: '{title}' publishes a measured number without a "
                f"`<!-- true-at: <release or commit> <file> -->` stamp (benchmarks/RECEIPTS.md)"
            )
    if text.count("true-at:") != len(STAMP.findall(text)):
        problems.append(f"{name}: a true-at stamp is not of the form `<!-- true-at: <release or commit> <file> -->`")
    for ref, path in STAMP.findall(text):
        if not re.fullmatch(r"v\d+\.\d+\.\d+|[0-9a-f]{7,40}", ref):
            problems.append(f"{name}: stamp '{ref} {path}': '{ref}' is not a release (v1.2.3) or a commit")
        if not (ROOT / path).exists():
            problems.append(f"{name}: stamp '{ref} {path}': the file does not exist")
        receipt = re.match(r"(benchmarks/longmemeval/receipts/(v[\d.]+)-[^/]+)", path)
        if receipt and run and (receipt.group(1) != run or receipt.group(2) != ref):
            problems.append(f"{name}: stamp '{ref} {path}': the newest run is {run}")


def newest_run(names):
    """The LongMemEval receipt of the highest release (`vX.Y.Z-...`)."""
    versions = {}
    for name in names:
        m = re.search(r"longmemeval/receipts/v(\d+)\.(\d+)\.(\d+)-default-500q$", name)
        if m:
            versions[tuple(map(int, m.groups()))] = name
    return versions[max(versions)] if versions else None


def main():
    problems = []
    receipts = {}
    for manifest in sorted(ROOT.glob("benchmarks/*/receipts/*/manifest.json")):
        if manifest.parent.name == "TEMPLATE":
            continue
        got = check_receipt(manifest, problems)
        if got:
            receipts[got[0]] = got[1]
    if not receipts:
        problems.append("no receipts found under benchmarks/*/receipts/")

    readme = (ROOT / "README.md").read_text()
    section = benchmark_section(readme)
    if section is None:
        problems.append("README.md has no '## Benchmarks' section")
    else:
        for name in receipts:
            if name not in section:
                problems.append(f"README.md benchmark section does not link {name}/")
    headline = re.search(r"(\d+\.\d)% (?:LongMemEval-S recall@5|recall@5 on LongMemEval-S)", readme)
    if headline is None:
        problems.append("README.md has no 'NN.N% (LongMemEval-S recall@5|recall@5 on LongMemEval-S)' headline to check")
    else:
        shown = headline.group(1)
        backed = {f"{c['recall_any@5_full500'] * 100:.1f}" for c in receipts.values() if "recall_any@5_full500" in c}
        if shown not in backed:
            problems.append(
                f"README.md headline {shown}% LongMemEval-S recall@5 has no receipt "
                f"(receipts say: {', '.join(sorted(backed)) or 'none'})"
            )

    run = newest_run(receipts)
    if run is None:
        problems.append("no v*-default-500q LongMemEval receipt to compare the READMEs with")
    else:
        summary = json.loads((ROOT / run / "summary.json").read_text())
        for name in ("README.md", "README.id.md"):
            check_published(name, (ROOT / name).read_text(), summary, run, problems)
    for name in ("README.md", "README.id.md"):
        check_stamps(name, (ROOT / name).read_text(), run, problems)

    for p in problems:
        print(f"::error::{p}" if len(sys.argv) > 1 and sys.argv[1] == "--github" else f"error: {p}")
    if problems:
        sys.exit(1)
    print(f"ok: {len(receipts)} receipt(s) verified; README numbers match")


if __name__ == "__main__":
    main()
