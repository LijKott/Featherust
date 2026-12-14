# Featherust

A Rust port of [weightless](https://github.com/msuiche/weightless)'s command-line
toolkit: one native `weightless` binary that behaves byte for byte like upstream's
`weightless.py` and the scripts it runs, built and checked with
[rust-anything](https://github.com/erkamyaman/rust-anything).

| Command | What it does |
| --- | --- |
| `setup`, `serve` | lane wizard (curses TUI and `--plain`), deploy a lane to the rig over ssh |
| `dash` | live vLLM metrics, `--once`, `--json`, `--bench`, baselines |
| `task` | token and time usage of an omp agent session |
| `lane` | deploy a third-party recipe with a GLP vector (`list`, `check`, `up`) |
| `validate`, `inspect`, `export`, `audit` | GLP control-vector GGUF tools |
| `bake` | parsed exactly; ends with upstream's no-torch error (ADR-005) |
| `test` | runs upstream's endpoint smoke suite (`tests/smoke/run.sh`) |

The vLLM and SGLang plugins, the model patches and the vector derivation in
`captain_vector.py` stay in upstream: they run inside Python engines or need torch
(rust/DECISIONS.md, ADR-001).

## Build and run

```sh
git clone --recursive https://github.com/LijKott/Featherust
cd Featherust/rust/app && cargo build --release
./target/release/weightless --help
```

The binary reads upstream's data (lanes, patches, smoke tests) from the `weightless/`
submodule: it finds the nearest checkout above the binary or the current directory, or
use `WEIGHTLESS_ROOT=/path/to/weightless`. Linux and macOS; `setup`'s TUI links the
system ncursesw.

## How it is checked

- **1269 recorded cases** (`rust/app-cases/`): 971 written by hand covering every
  command, flag and error path we could reach (crash tracebacks included), plus 298
  generated edge cases (Unicode, odd numbers, paths). Each was recorded from upstream under Python 3.14, twice, and
  the Rust binary must reproduce stdout, stderr, exit code, files written and HTTP
  requests sent. Network calls go to a recording sink with canned replies; ssh, git and
  docker are fake executables that log their arguments. Result: **1269/1269 pass** on
  Linux, 0% falling back to Python; on macOS the six cases whose recorded text is
  Linux-specific (errno wording, file names macOS cannot create) are allowed to differ.

  ```sh
  rust-anything app replay . --build rust/app/target/release/weightless
  ```
- **Unit recordings** for the bridged functions (GGUF reading, metrics parsing, session
  scans, lane config): 1416/1416 for the GLP tools; see "Status" for the rest.
- **rust/pycompat** reproduces the pieces of CPython 3.14 the scripts lean on (argparse
  help and errors, json.dumps, float repr and format specs, difflib, shlex, textwrap),
  checked against ~50,000 recorded Python outputs.
- **rust/pycompat::urllib** is a port of CPython's urllib.request/http.client (proxies,
  redirects, chunking, timeouts, TLS); 166 socket-level scenarios match recorded Python
  output, request bytes included.
- Two independent reviews compared each port with the original line by line; every
  confirmed difference was fixed and turned into a case.
- Checked by hand only: the curses TUI, the `--plain` wizard and dash's live view,
  compared screen by screen with upstream in a pty.

## Speed

| | Python | Rust |
| --- | --- | --- |
| `--help`, `lane list`, `serve` (list) | 25–136 ms | 1 ms |
| `inspect` / `audit` a small GGUF | 116–118 ms | 1 ms |
| `inspect` a 100 MB rank-12 GGUF | 11.6 s | 0.48 s |
| `audit` same file | 12.7 s | 1.77 s |
| `export` same file | 15.1 s | 0.10 s |
| `dash --once` (4 HTTP requests) | 146 ms | 10 ms |

## Status and known differences

- The Python fallback is still compiled in (`RUST_ANYTHING_MODE=old` uses it); no case
  reaches it. rust-anything's final lift step waits on decisions about upstream code
  that is out of scope (rust/MAP.md).
- Unit recordings (through rust-anything's generated Python bindings): GLP tools
  1416/1416, lane 1116/1128, task 522/564, dash 6696/6883. Every remaining mismatch is
  in the bindings, not the port: they cannot hand back a Python `datetime`,
  `CompletedProcess` or `urllib.error.URLError`, or an int default. The same values
  match in the app cases.
- Known gaps: deep wizard crash paths print shortened tracebacks; FTP stops after the
  greeting; non-ASCII hostnames use UTS 46 rather than Python's IDNA 2003; tracebacks
  through the standard library name `/usr/lib/python3.14`, where the recording was made;
  TLS uses OpenSSL on Linux (configured like Python's default context) and the system
  TLS on macOS, so a few handshake error texts depend on the OpenSSL build.
- Upstream bugs kept on purpose: the TUI crashes on terminals with fewer than 100
  colours; `serve dsv41-exl3` selects the blocked lane; help mentions cloud lanes that
  do not exist.

## License

MIT (LICENSE). weightless is by Matt Suiche and contributors; upstream has no top-level
license file and its plugins declare MIT. It is included as an unmodified submodule
(NOTICE).
