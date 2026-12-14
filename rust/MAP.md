# Featherust port map

Goal: a pure Rust `weightless` binary equal to upstream weightless.py and the scripts it runs (ADR-001), proved by `rust-anything app replay`.
Decisions: DECISIONS.md (ADR-001 scope, -003 root, -004 bar, -005 bake, -006 effects).
Original: `weightless/` submodule @ d67df24. Reference venv: ~/.venvs/featherust-ref (pytest, numpy, gguf).
Inputs: rust/app-inputs/*.jsonl (one file per unit), fixtures in rust/app-fixtures/; record all at once (a record replaces every case).

| Unit | Commands | Crate | State |
| --- | --- | --- | --- |
| weightless.py | help, unknown, test | rust/weightless-rs | open |
| tools/captain-vector/ (file tools only) | validate, inspect, export, audit, bake | rust/captain-vector-rs | open |
| scripts/ (dash, task, lane) | dash, task, lane | rust/scripts-rs | open |
| setup.py | setup, serve | rust/setup-rs | open |

Out of scope (ADR-001): plugins/, patches/, lanes/*/files, glp.py, captain_vector derivation, scripts other than dash/task/lane.

## Status (2026-12-14)
All units ported and wired; 1269/1269 app cases pass, fallback 0%; CI green on Linux and macOS.
Independent reviews done; fixes landed. Remaining before `app lift`: the obligation registry
(rust/OBLIGATIONS-TODO.md) needs the user's waive/attest/bind decisions.
