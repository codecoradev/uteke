#!/bin/sh
# Usage: cora-ignore-globs.sh <.cora.yaml>. Prints the globs of `ignore:` > `files:` of a Cora configuration, one per
# line (the globs of `ignore:` > `rules:` > `files:` belong to one rule and are not listed). It reads only the block
# form that .cora.yaml uses (a `files:` key at two spaces under `ignore:`, one `- item` per line, quotes and trailing
# comments allowed); any other form (a flow list, another indent) lists nothing, and a missing or unreadable file lists
# nothing. Less listed is the safe side: a glob that is not read leaves its files counted. Used by pr-size.sh;
# tested by selftest.sh.
f="${1:-}"
[ -n "$f" ] && [ -r "$f" ] || exit 0
awk '
  /^ignore:[ \t]*(#.*)?$/ { in_ignore = 1; in_files = 0; next }
  in_ignore && /^[^ \t#]/ { in_ignore = 0; in_files = 0 }
  in_ignore && /^  files:[ \t]*(#.*)?$/ { in_files = 1; next }
  in_ignore && /^  [^ \t#-]/ { in_files = 0 }
  in_files && /^[ \t]*-[ \t]+/ {
    s = $0
    sub(/^[ \t]*-[ \t]+/, "", s)
    if (substr(s, 1, 1) == "\"") { s = substr(s, 2); i = index(s, "\""); s = (i > 0) ? substr(s, 1, i - 1) : "" }
    else if (substr(s, 1, 1) == "\047") { s = substr(s, 2); i = index(s, "\047"); s = (i > 0) ? substr(s, 1, i - 1) : "" }
    else { sub(/[ \t]+#.*$/, "", s); sub(/[ \t]+$/, "", s) }
    if (s != "") print s
  }
' "$f"
