#!/usr/bin/env bash
# Re-record every app case from rust/app-inputs/*.jsonl (a record replaces all cases).
# Effects: each rust/app-inputs/*.effects line is one --effect-response spec.
# Serialized with flock so parallel sessions cannot interleave records.
set -euo pipefail
cd "$(dirname "$0")/.."
exec 9>rust/.record.lock
flock 9
all=$(mktemp)
cat rust/app-inputs/*.jsonl > "$all"
args=(--fresh rust/app-fixtures --effects http --timeout 60)
shopt -s nullglob
for f in rust/app-inputs/*.effects; do
  while IFS= read -r line; do
    [[ -z "$line" || "$line" == \#* ]] && continue
    args+=(--effect-response "$line")
  done < "$f"
done
RUST_ANYTHING_ALLOW_DROPPED=1 rust-anything app record . --name weightless --inputs "$all" "${args[@]}" "$@" -- python3 weightless/weightless.py
rm -f "$all"
rust/cases-git.sh pack
