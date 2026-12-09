#!/bin/sh
# Usage: pr-body.sh <file> or pr-body.sh - (stdin). Exit 0 when the pull request description has
# the three required sections (What, Why, Testing) as level-2 headings, each with text under
# it; 1 otherwise. A template comment (`<!-- ... -->`, one line or several) does not count as
# text, so a description that still holds only the template hints is refused. Tested by
# selftest.sh.
set -eu
src="${1:--}"
if [ "$src" = "-" ]; then text=$(cat); else text=$(cat "$src"); fi
text=$(printf '%s\n' "$text" | tr -d '\r' | awk '
  {
    line = $0
    if (in_comment) {
      i = index(line, "-->")
      if (i == 0) next
      line = substr(line, i + 3); in_comment = 0
    }
    gsub(/<!--.*-->/, "", line)
    i = index(line, "<!--")
    if (i > 0) { line = substr(line, 1, i - 1); in_comment = 1 }
    print line
  }')
missing=""
for section in What Why Testing; do
  # The section body is the text between its heading and the next level-2 heading (or the end).
  body=$(printf '%s\n' "$text" | awk -v s="$section" '
    /^##[ \t]+/ {
      h = $0; sub(/^##[ \t]+/, "", h); sub(/[ \t]+$/, "", h)
      on = (tolower(h) == tolower(s)); next
    }
    on { print }
  ' | tr -d '[:space:]')
  if ! printf '%s\n' "$text" | grep -Eiq "^##[[:space:]]+$section[[:space:]]*\$"; then
    missing="$missing $section(heading)"
  elif [ -z "$body" ]; then
    missing="$missing $section(empty)"
  fi
done
if [ -n "$missing" ]; then
  echo "::error::The pull request description needs the sections ## What, ## Why and ## Testing, each with text (see .github/PULL_REQUEST_TEMPLATE.md). Problem:$missing"
  exit 1
fi
echo "ok: What, Why and Testing are present"
