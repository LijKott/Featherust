# Working on the Featherust port (read fully before starting)

Featherust = a pure-Rust `weightless` binary that behaves byte for byte like upstream
weightless (Python, stdlib only) for the commands in scope. Read rust/DECISIONS.md (ADRs),
rust/MAP.md, rust/GLOSSARY.md. The original is the git submodule `weightless/` (pinned
d67df24): never edit anything under weightless/.

## Layout
- `rust/<unit>-rs/` : rust-anything bridge crates (PyO3, end state scaffold). The port goes in
  `src/port.rs` (and submodules declared from it, e.g. `src/port/cli.rs`). Never edit the
  generated `src/lib.rs`, `src/js.rs`, `src/pyconv.rs`, `src/pynum.rs`, `python/`; after
  changing a signature in port.rs run `rust-anything refresh rust/<unit>-rs`.
- `rust/pycompat/` : shared crate of Python-compatible helpers (argparse, json.dumps,
  float repr and format specs, difflib, shlex, toolkit root). Use it; do not write your own
  copy. If you need something it lacks, add it there in a small, tested change and say so in
  your report (another agent may be editing it too: keep edits additive).
- `rust/app/` : the front door (`weightless` binary). Do NOT edit it; the coordinator wires
  units into it at the end.
- `rust/app-inputs/<unit>.jsonl` : your app-level cases, one JSON per line:
  `{"name": "<unit>-...", "args": [...], "stdin": "...", "env": {...}, "files": {"path": "text"}}`.
  Args are what follows `weightless` (e.g. `["inspect", "rust/app-fixtures/cv/good.gguf"]`).
- `rust/app-inputs/<unit>.effects` : canned HTTP replies for the effect sink, one per line:
  `GET /metrics=200 @rust/app-fixtures/dash/metrics.txt` (method, path with `*` wildcards,
  status, body or @file). All units share one sink, so prefix paths you invent; tell the
  coordinator about any path another unit might also use (/v1/models, /metrics).
- `rust/app-fixtures/<unit>/` : fixture files (binary allowed). Each case runs in a fresh
  sandbox directory that contains a copy of `rust/app-fixtures/`, so refer to fixtures by the
  relative path `rust/app-fixtures/<unit>/...`. Fake executables (ssh, docker, git, curl) go in
  `rust/app-fixtures/<unit>/bin/` and are put first on PATH through the case's `env`.
- Network: recording runs with rust-anything's HTTP effect sink. It sets HTTP_PROXY and
  http_proxy, so Python's urllib sends every http:// request to it. Use a made-up host such as
  `http://lane.test:8000`; the Rust side must honor HTTP_PROXY / http_proxy / NO_PROXY the
  way urllib does. Each case stores the requests that reached the sink, and replay compares them.

## Recording and checking
- Record everything with `rust/record-all.sh` (serialized by a lock; a record replaces every
  case of every unit, from all inputs files). Each case runs twice; output that differs between
  the two runs becomes wildcards: avoid that with stable inputs (fixed times, tiny intervals).
- Check one case against a build:
  `rust-anything app replay . --build "<path to binary>" --case <name>`.
  Until the coordinator wires your unit, build a test binary from your crate:
  `rust/<unit>-rs/examples/weightless.rs`, a `main` that forwards argv to your command entry
  (e.g. `port::cli::main(&args) -> i32`), built with
  `cargo build --release --example weightless --no-default-features` in the crate.
- Unit level: `rust-anything record rust/<unit>-rs` (add `--inputs` for real values),
  `rust-anything build`, `rust-anything diff` (must be N/N), `rust-anything gate rust/<unit>-rs`.
  Read the rust-anything skill text you were given in the prompt, if any: the rules there
  (no silent defaults, never edit recordings, no loosening flags) apply.

## Rules
- Byte for byte: stdout, stderr, exit code, files written, HTTP requests sent (ADR-004). The
  original runs under Python 3.14; argparse text must match 3.14.
- Toolkit root: `pycompat::root()` (WEIGHTLESS_ROOT, else the compiled-in `<repo>/weightless`).
  Wherever the original uses its own location (`__file__`, HERE, ROOT), use that root.
- Never change a recorded case to make a port match, never add known-diffs/known-failures,
  never use `--accept-*`, `--float-tolerance` or other loosening flags. If something truly
  cannot match, stop and report it with the evidence.
- No `unsafe`. No `unwrap`/`expect`/`panic!` where the original returns an error.
- Keep `cargo fmt` and `cargo clippy -- -D warnings` clean in your crate.
- Do not commit or push; the coordinator does.
- Use a scratch directory under /tmp/claude-1000/ for temporary files; the disk is shared.
