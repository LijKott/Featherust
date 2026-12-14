#!/usr/bin/env bash
# Git cannot track paths named .git, and macOS cannot create file names that are not
# valid UTF-8. `pack` stores both kinds (fake checkouts' .git folders in the cases, and
# the non-UTF-8 task fixture) in rust/app-cases-extra.tar.gz after a record; `unpack`
# restores them before replay. On macOS the non-UTF-8 names cannot be created, so the
# two cases that read them are allowed to fail there (rust/ci-replay.py).
set -euo pipefail
cd "$(dirname "$0")/.."
list=$(mktemp)
case "${1:-}" in
  pack)
    { find rust/app-cases -type d -name .git -prune -print
      find rust/app-fixtures rust/app-cases -path '*/task/homes/nonutf8' -prune -print
    } | sort > "$list"
    tar -czf rust/app-cases-extra.tar.gz --owner=0 --group=0 --mtime='2026-01-01' -T "$list" ;;
  unpack)
    if [ "$(uname)" = Darwin ]; then
      tar -xzf rust/app-cases-extra.tar.gz --exclude '*/task/homes/nonutf8/*' 2>/dev/null || true
    else
      tar -xzf rust/app-cases-extra.tar.gz
    fi ;;
  *) echo "usage: $0 pack|unpack" >&2; exit 2 ;;
esac
rm -f "$list"
