#!/usr/bin/env bash
# Git cannot track paths named .git, but some lane cases snapshot fake checkouts
# (a .git folder made by the fake git). `pack` stores those folders in
# rust/app-cases-git.tar.gz after a record; `unpack` restores them before replay.
set -euo pipefail
cd "$(dirname "$0")/.."
case "${1:-}" in
  pack)
    find rust/app-cases -type d -name .git -prune -print | sort > /tmp/cases-git.$$
    tar -czf rust/app-cases-git.tar.gz --owner=0 --group=0 --mtime='2026-01-01' -T /tmp/cases-git.$$
    rm -f /tmp/cases-git.$$ ;;
  unpack) tar -xzf rust/app-cases-git.tar.gz ;;
  *) echo "usage: $0 pack|unpack" >&2; exit 2 ;;
esac
