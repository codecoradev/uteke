#!/bin/sh
# Usage: pr-size.sh <base-ref> <head-ref> [cora.yaml]
# Counts what a pull request changes and prints one line, `pr-size: <files> files, <lines> changed lines (<ignored> files not
# counted)`. Information only: there is no limit on the size of a pull request (CONTRIBUTING.md), so this
# script never warns and never fails for a size; it exits 1 only when it cannot count.
# What does not count is ONE list: the `ignore:` > `files:` globs of .cora.yaml (lockfiles and the files the Cora review does not read either). There is no second list here. The
# glob handling is the Cora review's, with one more rule (a glob without a slash also matches in a subdirectory, as the
# Cora review reads it; there it only costs a cache hit, here it would inflate the count): a glob with a character outside letters, digits and _ . / * ? - is not used,
# so its files stay counted (the safe side: more counted, never less). The base copy of .cora.yaml is the one to pass, so a
# pull request cannot shorten its own count.
# Tested by selftest.sh.
set -eu
set -f
here="$(cd "$(dirname "$0")" && pwd)"
if [ "$#" -lt 2 ]; then echo "usage: pr-size.sh <base-ref> <head-ref> [cora.yaml]" >&2; exit 1; fi
base="$1"; head="$2"; cfg="${3:-}"

set --
if [ -n "$cfg" ] && [ -f "$cfg" ]; then
  globs=$(sh "$here/cora-ignore-globs.sh" "$cfg")
  oldifs=$IFS
  IFS='
'
  for g in $globs; do
    case "$g" in
      '' | /* | *[!A-Za-z0-9_./*?-]*) continue ;;
    esac
    case "$g" in
      '**/'*) set -- "$@" ":(exclude,glob)${g#'**/'}"; g="*/**/${g#'**/'}" ;;
      */*) ;;
      # A glob with no slash (`*.lock`) is meant for a file in any directory (Cora reads it so), and git's `*` does not cross a
      # slash: `**/` before it covers the root and every depth.
      *) set -- "$@" ":(exclude,glob)**/$g" ;;
    esac
    set -- "$@" ":(exclude,glob)$g"
  done
  IFS=$oldifs
fi

tmp=$(mktemp) || { echo "no temporary file" >&2; exit 1; }
all=$(mktemp) || { echo "no temporary file" >&2; exit 1; }
trap 'rm -f "$tmp" "$all"' EXIT
git -c core.quotePath=false diff --no-ext-diff --no-textconv --no-renames --numstat "$base...$head" -- . "$@" > "$tmp" \
  || { echo "git diff failed" >&2; exit 1; }
git -c core.quotePath=false diff --no-ext-diff --no-textconv --no-renames --name-only "$base...$head" > "$all" \
  || { echo "git diff failed" >&2; exit 1; }
# A binary file shows `-` for both numbers: it counts as a file and as no line.
files=$(wc -l < "$tmp" | tr -d ' ')
lines=$(awk '{ if ($1 != "-") n += $1; if ($2 != "-") n += $2 } END { print n + 0 }' "$tmp")
total=$(wc -l < "$all" | tr -d ' ')
ignored=$((total - files))
echo "pr-size: $files files, $lines changed lines ($ignored files not counted)"
exit 0
