#!/bin/sh
# Usage: pr-title.sh <title>. Exit 0 when the pull request title is a Conventional Commit
# (`type(scope): description`, the title becomes the squash commit), 1 when it is not.
set -eu
title="${1:-}"
if printf '%s\n' "$title" | grep -Eq '^(feat|fix|docs|chore|perf|refactor|test|build|ci|security)(\(.+\))?!?: .+'; then
  echo "ok: $title"
else
  echo "::error::The pull request title must follow Conventional Commits: type(scope): short description (types: feat, fix, docs, chore, perf, refactor, test, build, ci, security). Current: $title"
  exit 1
fi
