# Featherust decisions

## ADR-001: Port the CLI and the GLP file tools; the engine plugins stay Python
Status: accepted (2026-12-12)
Context: weightless is ~50k lines; most of it (plugins/vllm, plugins/sglang, plugins/runtime, patches/, lanes/*/files) runs inside vLLM or SGLang, which are Python engines, so a Rust copy could not be loaded there. The user chose "CLI + file tools".
Decision: Featherust is one Rust binary, `weightless`, covering every command of `weightless.py`: setup, serve, dash, task, test, validate, inspect, export, audit, bake, lane, help. The derivation and model work in captain_vector.py (capture, derive, recover, steer-lens, probe, token-lens, firing-profile), glp.py's torch hooks, and every plugin and patch are out of scope and stay in upstream.
Consequences: obligations from out-of-scope files are presented to the user for a waiver before the lift; Featherust never edits upstream files.

## ADR-002: MIT, upstream credited
Status: accepted (2026-12-12)
Context: upstream has no top-level LICENSE; its two plugins declare MIT. The user chose MIT with credit.
Decision: Featherust is MIT; NOTICE credits msuiche/weightless and its contributors; the README states that upstream has no top-level license file.

## ADR-003: Upstream is a pinned git submodule, read at run time
Status: accepted (2026-12-12)
Context: the commands read upstream's data (lanes/, patches/, tests/smoke/, docs/) and deploy it to nodes. Those files change upstream and are not code we port.
Decision: `weightless/` is a submodule pinned to d67df24. The binary finds the toolkit root from `WEIGHTLESS_ROOT`, else the root compiled in (`<repo>/weightless`). Everything the original computes from its own location (`HERE`, `ROOT`) uses that root.
Consequences: byte-identical paths in output when run from the same checkout; an installed binary needs `WEIGHTLESS_ROOT`.

## ADR-004: Equivalence bar is byte-for-byte
Status: accepted (2026-12-12)
Decision: stdout, stderr, exit code and written files match the original byte for byte, help and argparse error text included (the usage lines keep the original's `python3 weightless.py` and script `prog` names). Run-to-run noise (times, rates) is normalized in the cases only. The TUI (curses) is a screen, not a byte stream: it is ported by reading, and the `--plain` and non-tty paths carry the recorded proof.

## ADR-005: Out-of-scope `bake` behaves as the original does without torch
Status: accepted (2026-12-12)
Decision: `bake` parses its arguments exactly, then prints the original's no-torch error and exits 1, which is what the original does on a machine without torch.

## ADR-006: Effects are recorded through fakes
Status: accepted (2026-12-12)
Decision: commands that reach the network or the rig are recorded with rust-anything's HTTP sink and canned responses (dash, test, setup probes), and with fake `ssh`, `docker`, `git` and `curl` executables on PATH that log their argv (setup, serve, lane). What only real hardware can show is listed as untested in the README.

## ADR-007: Targets and checkpoints
Status: accepted (2026-12-12)
Decision: Linux and macOS, stable Rust, edition 2024. No stop between units: the user asked for the port to run to the end; the report comes after the lift.

## ADR-008: Accept two dropped trap inputs
Status: accepted by the user (2026-12-12)
Context: two generated trap inputs (trap-121-dash and trap-131-dash, renumbered trap-130-dash and trap-140-dash after the 2026-12-14 re-record) start dash's live view without a terminal; the original never exits there, so neither run can be recorded.
Decision: record with RUST_ANYTHING_ALLOW_DROPPED=1 (rust/record-all.sh sets it). Every other case is kept.
Consequences: the non-tty live view is checked by hand only (pty comparison, see the dash report in MAP.md).
