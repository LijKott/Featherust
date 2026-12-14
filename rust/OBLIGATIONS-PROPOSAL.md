# Proposal for the 321 remaining lift blockers

Evidence comes from line coverage of the original Python while every recorded case replays: a case is named only if it really runs that line or passes that flag.

- **bind**: link the item to the named cases (rust/obligations-bindings.toml); needs your yes.
- **waive**: no case can or should reach it; needs your yes.
- **case**: I add a recorded case; no decision needed.

## dash.py (81)

| # | item | kind | action | why / evidence |
|---|---|---|---|---|
| 1 | `ACC_TOK` | export | **bind** | runs a line that reads ACC_TOK: dash-bad-flag, dash-baseline-big-ints-json, dash-baseline-big-ints-save (+226 more) |
| 2 | `ANSI` | export | **waive** | needs a terminal or a live lane: colour constants used only by the live view; checked by hand only |
| 3 | `BENCH_SENTENCES` | export | **waive** | needs a terminal or a live lane: a completed --bench trial; the recording sink cannot move counters; checked by hand only |
| 4 | `CACHE_CFG` | export | **bind** | runs a line that reads CACHE_CFG: dash-baseline-big-ints-json, dash-baseline-big-ints-save, dash-baseline-deep-nesting (+56 more) |
| 5 | `CACHE_H` | export | **bind** | runs a line that reads CACHE_H: dash-bad-flag, dash-baseline-big-ints-json, dash-baseline-big-ints-save (+226 more) |
| 6 | `CACHE_Q` | export | **bind** | runs a line that reads CACHE_Q: dash-bad-flag, dash-baseline-big-ints-json, dash-baseline-big-ints-save (+226 more) |
| 7 | `DEC_T` | export | **bind** | runs a line that reads DEC_T: dash-bad-flag, dash-baseline-big-ints-json, dash-baseline-big-ints-save (+226 more) |
| 8 | `DRAFTS` | export | **bind** | runs a line that reads DRAFTS: dash-bad-flag, dash-baseline-big-ints-json, dash-baseline-big-ints-save (+226 more) |
| 9 | `DRAFT_TOK` | export | **bind** | runs a line that reads DRAFT_TOK: dash-bad-flag, dash-baseline-big-ints-json, dash-baseline-big-ints-save (+226 more) |
| 10 | `E2E` | export | **bind** | runs a line that reads E2E: dash-bad-flag, dash-baseline-big-ints-json, dash-baseline-big-ints-save (+226 more) |
| 11 | `GEN_TOK` | export | **bind** | runs a line that reads GEN_TOK: dash-bad-flag, dash-baseline-big-ints-json, dash-baseline-big-ints-save (+226 more) |
| 12 | `HIST` | export | **bind** | runs a line that reads HIST: dash-bad-flag, dash-baseline-big-ints-json, dash-baseline-big-ints-save (+226 more) |
| 13 | `HistWindow.add` | export | **bind** | runs the body of HistWindow.add: dash-baseline-big-ints-json, dash-baseline-big-ints-save, dash-baseline-deep-nesting (+58 more) |
| 14 | `HistWindow.quantile` | export | **bind** | runs the body of HistWindow.quantile: dash-baseline-big-ints-json, dash-baseline-big-ints-save, dash-baseline-deep-nesting (+49 more) |
| 15 | `ISO_COUNTERS` | export | **bind** | runs a line that reads ISO_COUNTERS: dash-bench-chat-503, dash-bench-counters-flat, dash-bench-counters-flat-save-baseline (+1 more) |
| 16 | `ITER_CNT` | export | **bind** | runs a line that reads ITER_CNT: dash-bad-flag, dash-baseline-big-ints-json, dash-baseline-big-ints-save (+226 more) |
| 17 | `ITER_SUM` | export | **bind** | runs a line that reads ITER_SUM: dash-bad-flag, dash-baseline-big-ints-json, dash-baseline-big-ints-save (+226 more) |
| 18 | `ITL_NAMES` | export | **bind** | runs a line that reads ITL_NAMES: dash-bad-flag, dash-baseline-big-ints-json, dash-baseline-big-ints-save (+226 more) |
| 19 | `KV_NAMES` | export | **bind** | runs a line that reads KV_NAMES: dash-baseline-big-ints-json, dash-baseline-big-ints-save, dash-baseline-deep-nesting (+58 more) |
| 20 | `LONG` | export | **bind** | runs a line that reads LONG: dash-baseline-big-ints-json, dash-baseline-big-ints-save, dash-baseline-deep-nesting (+74 more) |
| 21 | `LONG_WINDOW` | export | **bind** | runs a line that reads LONG_WINDOW: dash-bad-flag, dash-baseline-big-ints-json, dash-baseline-big-ints-save (+226 more) |
| 22 | `Lane.observe` | export | **bind** | runs the body of Lane.observe: dash-baseline-big-ints-json, dash-baseline-big-ints-save, dash-baseline-deep-nesting (+58 more) |
| 23 | `Lane.reset_session` | export | **bind** | runs the body of Lane.reset_session: dash-baseline-big-ints-json, dash-baseline-big-ints-save, dash-baseline-deep-nesting (+58 more) |
| 24 | `Lane.set_span` | export | **waive** | needs a terminal or a live lane: live-view window change (w key); checked by hand only |
| 25 | `Lane.snapshot` | export | **bind** | runs the body of Lane.snapshot: dash-baseline-big-ints-json, dash-baseline-big-ints-save, dash-baseline-deep-nesting (+58 more) |
| 26 | `NA` | export | **bind** | runs a line that reads NA: dash-baseline-big-ints-save, dash-done-big-ints, dash-kv-blocks-nan (+22 more) |
| 27 | `PER_POS` | export | **bind** | runs a line that reads PER_POS: dash-baseline-big-ints-json, dash-baseline-big-ints-save, dash-baseline-deep-nesting (+58 more) |
| 28 | `PREEMPT` | export | **bind** | runs a line that reads PREEMPT: dash-bad-flag, dash-baseline-big-ints-json, dash-baseline-big-ints-save (+226 more) |
| 29 | `PREF_T` | export | **bind** | runs a line that reads PREF_T: dash-bad-flag, dash-baseline-big-ints-json, dash-baseline-big-ints-save (+226 more) |
| 30 | `PROMPT_TOK` | export | **bind** | runs a line that reads PROMPT_TOK: dash-bad-flag, dash-baseline-big-ints-json, dash-baseline-big-ints-save (+226 more) |
| 31 | `QUEUE_T` | export | **bind** | runs a line that reads QUEUE_T: dash-bad-flag, dash-baseline-big-ints-json, dash-baseline-big-ints-save (+226 more) |
| 32 | `REQ_GEN` | export | **bind** | runs a line that reads REQ_GEN: dash-bad-flag, dash-baseline-big-ints-json, dash-baseline-big-ints-save (+226 more) |
| 33 | `REQ_PROMPT` | export | **bind** | runs a line that reads REQ_PROMPT: dash-bad-flag, dash-baseline-big-ints-json, dash-baseline-big-ints-save (+226 more) |
| 34 | `RUNNING` | export | **bind** | runs a line that reads RUNNING: dash-baseline-big-ints-json, dash-baseline-big-ints-save, dash-baseline-deep-nesting (+64 more) |
| 35 | `RateWindow.add` | export | **bind** | runs the body of RateWindow.add: dash-baseline-big-ints-json, dash-baseline-big-ints-save, dash-baseline-deep-nesting (+58 more) |
| 36 | `RateWindow.delta` | export | **waive** | needs a terminal or a live lane: live view only; checked by hand only |
| 37 | `RateWindow.rate` | export | **bind** | runs the body of RateWindow.rate: dash-baseline-big-ints-json, dash-baseline-big-ints-save, dash-baseline-deep-nesting (+58 more) |
| 38 | `RateWindow.set_span` | export | **waive** | needs a terminal or a live lane: live-view window change; checked by hand only |
| 39 | `SHORT` | export | **bind** | runs a line that reads SHORT: dash-baseline-big-ints-json, dash-baseline-big-ints-save, dash-baseline-deep-nesting (+74 more) |
| 40 | `SPARK` | export | **bind** | runs a line that reads SPARK: dash-baseline-big-ints-save, dash-done-big-ints, dash-kv-blocks-nan (+20 more) |
| 41 | `SUCCESS` | export | **bind** | runs a line that reads SUCCESS: dash-bad-flag, dash-baseline-big-ints-json, dash-baseline-big-ints-save (+226 more) |
| 42 | `Screen.draw` | export | **bind** | runs the body of Screen.draw: dash-models-lone-surrogate-live |
| 43 | `Screen.wait` | export | **waive** | needs a terminal or a live lane: live view key wait; checked by hand only |
| 44 | `TTFT` | export | **bind** | runs a line that reads TTFT: dash-bad-flag, dash-baseline-big-ints-json, dash-baseline-big-ints-save (+226 more) |
| 45 | `WAITING` | export | **bind** | runs a line that reads WAITING: dash-baseline-big-ints-json, dash-baseline-big-ints-save, dash-baseline-deep-nesting (+64 more) |
| 46 | `WINDOW` | export | **bind** | runs a line that reads WINDOW: dash-bad-flag, dash-baseline-big-ints-json, dash-baseline-big-ints-save (+226 more) |
| 47 | `WINDOWS` | export | **waive** | needs a terminal or a live lane: live-view window list (w key); checked by hand only |
| 48 | `baseline_file` | export | **bind** | runs the body of baseline_file: dash-baseline-big-ints-json, dash-baseline-big-ints-save, dash-baseline-deep-nesting (+37 more) |
| 49 | `bench` | export | **bind** | runs the body of bench: dash-bench-busy, dash-bench-busy-out, dash-bench-chat-503 (+11 more) |
| 50 | `main` | export | **bind** | runs the body of main: dash-bad-flag, dash-baseline-big-ints-json, dash-baseline-big-ints-save (+226 more) |
| 51 | `pick` | export | **bind** | runs the body of pick: dash-baseline-big-ints-json, dash-baseline-big-ints-save, dash-baseline-deep-nesting (+58 more) |
| 52 | `require_isolation_metrics` | export | **bind** | runs the body of require_isolation_metrics: dash-bench-busy, dash-bench-busy-out, dash-bench-chat-503 (+5 more) |
| 53 | `--bench` | flag | **bind** | passes it to dash.py: dash-bench-busy, dash-bench-busy-out, dash-bench-chat-503 (+27 more) |
| 54 | `--idle-timeout` | flag | **bind** | passes it to dash.py: dash-bench-busy, dash-bench-busy-out, dash-idle-timeout-negative (+3 more) |
| 55 | `--interval` | flag | **bind** | passes it to dash.py: dash-baseline-big-ints-json, dash-baseline-big-ints-save, dash-baseline-deep-nesting (+161 more) |
| 56 | `--json` | flag | **bind** | passes it to dash.py: dash-baseline-big-ints-json, dash-baseline-deep-nesting, dash-done-big-ints-json (+53 more) |
| 57 | `--no-color` | flag | **bind** | passes it to dash.py: dash-once-no-color, trap-171-dash |
| 58 | `--once` | flag | **bind** | passes it to dash.py: dash-baseline-big-ints-save, dash-done-big-ints, dash-env-http-proxy-empty (+89 more) |
| 59 | `--out` | flag | **bind** | passes it to dash.py: dash-bench-busy-out, dash-bench-counters-flat, dash-bench-no-isolation (+13 more) |
| 60 | `--request-timeout` | flag | **bind** | passes it to dash.py: dash-request-timeout-zero, trap-137-dash |
| 61 | `--save-baseline` | flag | **bind** | passes it to dash.py: dash-baseline-big-ints-save, dash-bench-counters-flat-save-baseline, dash-json-save-baseline-existing (+13 more) |
| 62 | `--temperature` | flag | **bind** | passes it to dash.py: dash-bench-no-usage, dash-temperature-negative, dash-temperature-text (+2 more) |
| 63 | `--timeout` | flag | **bind** | passes it to dash.py: dash-timeout-zero, trap-134-dash |
| 64 | `--wave` | flag | **bind** | passes it to dash.py: dash-bench-counters-flat, dash-wave-text, dash-wave-zero (+3 more) |
| 65 | `--window` | flag | **bind** | passes it to dash.py: dash-once-busy, dash-window-infinite, trap-135-dash (+1 more) |
| 66 | `[url]` | flag | **bind** | passes it to dash.py: dash-baseline-big-ints-json, dash-baseline-big-ints-save, dash-baseline-deep-nesting (+213 more) |
| 67 | `sys.exit(130)` | error-path | **waive** | needs a terminal or a live lane: Ctrl-C in the live view; checked by hand only |
| 68 | `sys.exit(main())` | error-path | **bind** | runs weightless/scripts/dash.py:1222: dash-bad-flag, dash-baseline-big-ints-json, dash-baseline-big-ints-save (+226 more) |
| 69 | `raise RuntimeError(f"metrics did not record {n} finished req` | error-path | **bind** | runs weightless/scripts/dash.py:817: dash-bench-counters-flat, dash-bench-counters-flat-save-baseline |
| 70 | `raise RuntimeError("chat response carried no usage block — c` | error-path | **bind** | runs weightless/scripts/dash.py:847: dash-bench-no-usage |
| 71 | `raise RuntimeError(f"generation counter does not isolate the` | error-path | **waive** | needs a terminal or a live lane: a completed --bench trial; checked by hand only |
| 72 | `raise RuntimeError(f"request counters do not isolate the tri` | error-path | **waive** | needs a terminal or a live lane: a completed --bench trial; checked by hand only |
| 73 | `ap.error("--out only makes sense with --bench")` | error-path | **bind** | runs weightless/scripts/dash.py:1132: dash-out-without-bench |
| 74 | `ap.error("--save-baseline needs --once (bless current rates)` | error-path | **bind** | runs weightless/scripts/dash.py:1134: dash-save-baseline-alone |
| 75 | `ap.error("--temperature must be non-negative")` | error-path | **bind** | runs weightless/scripts/dash.py:1136: dash-temperature-negative |
| 76 | `ap.error("--wave must be at least 1")` | error-path | **bind** | runs weightless/scripts/dash.py:1130: dash-wave-zero, trap-138-dash |
| 77 | `raise ValueError` | error-path | **bind** | runs weightless/scripts/dash.py:1078: dash-url-fragment, dash-url-ftp, dash-url-no-host (+50 more) |
| 78 | `raise argparse.ArgumentTypeError("must be a positive, finite` | error-path | **bind** | runs weightless/scripts/dash.py:1068: dash-interval-text, trap-131-dash, trap-132-dash (+2 more) |
| 79 | `raise argparse.ArgumentTypeError("must be a positive, finite~2` | error-path | **bind** | runs weightless/scripts/dash.py:1070: dash-idle-timeout-negative, dash-interval-inf, dash-interval-nan (+60 more) |
| 80 | `raise RuntimeError("lane exposes no finished-request counter` | error-path | **bind** | runs weightless/scripts/dash.py:791: dash-bench-no-isolation, dash-bench-save-fails-after-no-counters |
| 81 | `raise RuntimeError(f"lane busy: {int(running)} running / {in` | error-path | **bind** | runs weightless/scripts/dash.py:803: dash-bench-busy, dash-bench-busy-out |

## lane.py (32)

| # | item | kind | action | why / evidence |
|---|---|---|---|---|
| 1 | `HERE` | export | **bind** | runs a line that reads HERE: lane-bad-subcommand, lane-check-help, lane-check-missing-name (+179 more) |
| 2 | `LANES_DIR` | export | **bind** | runs a line that reads LANES_DIR: lane-check-not-cloned, lane-check-ringside, lane-check-unknown (+104 more) |
| 3 | `ROOT` | export | **bind** | runs a line that reads ROOT: lane-bad-subcommand, lane-check-help, lane-check-missing-name (+179 more) |
| 4 | `SCHEMA` | export | **bind** | runs a line that reads SCHEMA: lane-check-not-cloned, lane-check-ringside, lane-check-x00byte (+90 more) |
| 5 | `WORK` | export | **bind** | runs a line that reads WORK: lane-check-not-cloned, lane-check-ringside, lane-check-x00byte (+85 more) |
| 6 | `clone_at_pin` | export | **bind** | runs the body of clone_at_pin: lane-tb-alpha-float-0, lane-tb-alpha-float-1, lane-tb-alpha-float-2 (+81 more) |
| 7 | `cmd_up` | export | **bind** | runs the body of cmd_up: lane-tb-alpha-float-0, lane-tb-alpha-float-1, lane-tb-alpha-float-2 (+96 more) |
| 8 | `main` | export | **bind** | runs the body of main: lane-bad-subcommand, lane-check-help, lane-check-missing-name (+179 more) |
| 9 | `shutil_which` | export | **case** | reached when a fake hf fetches a lane vector: I will add a case |
| 10 | `check` | command | **bind** | passes it to lane.py: lane-check-help, lane-check-missing-name, lane-check-not-cloned (+6 more) |
| 11 | `list` | command | **bind** | passes it to lane.py: lane-list, lane-list-extra-arg, lane-list-help |
| 12 | `up` | command | **bind** | passes it to lane.py: lane-tb-alpha-float-0, lane-tb-alpha-float-1, lane-tb-alpha-float-10 (+106 more) |
| 13 | `check/<name>` | flag | **bind** | passes it to lane.py: lane-check-not-cloned, lane-check-ringside, lane-check-unknown (+4 more) |
| 14 | `up/--alpha` | flag | **bind** | passes it to lane.py: lane-tb-alpha-float-0, lane-tb-alpha-float-1, lane-tb-alpha-float-10 (+15 more) |
| 15 | `up/--dry-run` | flag | **bind** | passes it to lane.py: lane-tb-bigint-ref, lane-tb-bom, lane-tb-check-int (+60 more) |
| 16 | `up/--ref` | flag | **bind** | passes it to lane.py: lane-up-dry-spark-existing, lane-up-dry-spark-ref, lane-up-existing-checkout (+1 more) |
| 17 | `up/--vector` | flag | **bind** | passes it to lane.py: lane-tb-run-config-bigint-surrogate, lane-tb-run-config-block-list, lane-tb-run-vector-dir (+3 more) |
| 18 | `up/<name>` | flag | **bind** | passes it to lane.py: lane-tb-alpha-float-0, lane-tb-alpha-float-1, lane-tb-alpha-float-10 (+104 more) |
| 19 | `sys.exit(main())` | error-path | **bind** | runs weightless/scripts/lane.py:312: lane-bad-subcommand, lane-check-help, lane-check-missing-name (+179 more) |
| 20 | `raise SystemExit(f"lane {name}: not cloned yet (run `lane up` | error-path | **bind** | runs weightless/scripts/lane.py:279: lane-check-not-cloned, lane-tb-check-run-intitem |
| 21 | `raise SystemExit(f"lane {name}: no commands.up declared")` | error-path | **bind** | runs weightless/scripts/lane.py:261: lane-tb-marker-commands |
| 22 | `raise SystemExit(f"lane {name}: unknown placement {place!r}"` | error-path | **case** | reachable with a custom lane fixture: I will add a case |
| 23 | `raise SystemExit(f"vector missing at {dest} and no `hf` CLI ` | error-path | **case** | reachable with a custom lane fixture: I will add a case |
| 24 | `raise SystemExit(f"vector sha256 mismatch: file {got[:16]}… ` | error-path | **case** | reachable with a custom lane fixture: I will add a case |
| 25 | `raise SystemExit(f"lane {name!r}: no {path}")` | error-path | **bind** | runs weightless/scripts/lane.py:43: lane-check-unknown, lane-up-dir-without-json, lane-up-unknown (+1 more) |
| 26 | `raise SystemExit(f"lane {name!r}: schema {lane.get('schema')` | error-path | **case** | reachable with a custom lane fixture: I will add a case |
| 27 | `raise SystemExit("--alpha without --vector is refused: a new` | error-path | **case** | reachable with a custom lane fixture: I will add a case |
| 28 | `raise SystemExit(f"lane config missing: {path}")` | error-path | **case** | reachable with a custom lane fixture: I will add a case |
| 29 | `raise SystemExit(f"{path} has no {key!r} block (refusing)")` | error-path | **case** | reachable with a custom lane fixture: I will add a case |
| 30 | `raise SystemExit(f"{path}: glp block incomplete (need repo/r` | error-path | **case** | reachable with a custom lane fixture: I will add a case |
| 31 | `raise SystemExit(f"FAILED ({r.returncode}): {shlex.join(argv` | error-path | **bind** | runs weightless/scripts/lane.py:87: lane-check-x00byte-fails, lane-up-clone-fails, lane-up-existing-fetch-fails (+1 more) |
| 32 | `raise SystemExit(f"vector sha256 mismatch: {got[:16]}… != {e` | error-path | **case** | reachable with a custom lane fixture: I will add a case |

## task.py (6)

| # | item | kind | action | why / evidence |
|---|---|---|---|---|
| 1 | `CTX_WINDOW` | export | **bind** | runs a line that reads CTX_WINDOW: task-all-mixed, task-all-multi, task-all-one (+36 more) |
| 2 | `SESSIONS` | export | **bind** | runs a line that reads SESSIONS: task-all-absent, task-all-mixed, task-all-multi (+18 more) |
| 3 | `main` | export | **bind** | runs the body of main: task-abbrev-refused, task-all-absent, task-all-explicit-value (+69 more) |
| 4 | `--all` | flag | **bind** | passes it to task.py: task-all-absent, task-all-explicit-value, task-all-mixed (+6 more) |
| 5 | `[session]` | flag | **bind** | passes it to task.py: task-bigint-sum-1e38-twice, task-bigint-sum-60-digits, task-float-sum-overflows-to-inf (+43 more) |
| 6 | `sys.exit(main())` | error-path | **bind** | runs weightless/scripts/task.py:139: task-abbrev-refused, task-all-absent, task-all-explicit-value (+69 more) |

## weightless.py (2)

| # | item | kind | action | why / evidence |
|---|---|---|---|---|
| 1 | `<file>` | flag | **bind** | passes it to weightless.py: cv-audit-alpha-bad, cv-audit-alpha-high, cv-audit-alpha-i64 (+1262 more) |
| 2 | `sys.exit(main())` | error-path | **bind** | runs weightless/weightless.py:95: cv-audit-alpha-bad, cv-audit-alpha-high, cv-audit-alpha-i64 (+1145 more) |

## captain_vector.py (160)

| # | item | kind | action | why / evidence |
|---|---|---|---|---|
| 1 | `Adapter.LAYER_PATHS` | export | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 2 | `Adapter.submodule` | export | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 3 | `BAKE_SUFFIXES` | export | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 4 | `DRAFT_PATHS` | export | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 5 | `ESTIMATORS` | export | **bind** | runs a line that reads ESTIMATORS: cv-tb-big-index-r2-validate, cv-tb-big-index-validate, cv-tb-color-name-4301-validate (+158 more) |
| 6 | `GLP_HOOKS` | export | **bind** | runs a line that reads GLP_HOOKS: cv-audit-alpha-bad, cv-audit-alpha-high, cv-audit-alpha-i64 (+224 more) |
| 7 | `GLP_HOOKS_V3` | export | **bind** | runs a line that reads GLP_HOOKS_V3: cv-audit-alpha-bad, cv-audit-alpha-high, cv-audit-alpha-i64 (+223 more) |
| 8 | `alarm_line` | export | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 9 | `apply_mask` | export | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 10 | `bake_lora` | export | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 11 | `capture` | export | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 12 | `capture_positions` | export | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 13 | `cohen_d` | export | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 14 | `controls_verdict` | export | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 15 | `dose` | export | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 16 | `est_dom` | export | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 17 | `est_lda` | export | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 18 | `est_logreg` | export | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 19 | `find_draft_stack` | export | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 20 | `firing_profile` | export | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 21 | `generate` | export | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 22 | `interpolate_dropped` | export | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 23 | `load_prompts` | export | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 24 | `main` | export | **bind** | runs the body of main: cv-audit-alpha-bad, cv-audit-alpha-high, cv-audit-alpha-i64 (+626 more) |
| 25 | `massive_ratio` | export | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 26 | `parse_span` | export | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 27 | `pick_device` | export | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 28 | `recover_direction` | export | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 29 | `render` | export | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 30 | `score` | export | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 31 | `score_captures` | export | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 32 | `steer_hooks` | export | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 33 | `steer_lens` | export | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 34 | `token_lens` | export | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 35 | `torch` | export | **bind** | runs a line that reads torch: cv-audit-alpha-bad, cv-audit-alpha-high, cv-audit-alpha-i64 (+626 more) |
| 36 | `validate_gguf` | export | **bind** | runs the body of validate_gguf: cv-tb-big-index-r2-validate, cv-tb-big-index-validate, cv-tb-color-name-4301-validate (+143 more) |
| 37 | `validate_layer` | export | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 38 | `verify` | export | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 39 | `winsorize_rows` | export | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 40 | `write_gguf` | export | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 41 | `--alpha` | flag | **bind** | passes it to captain_vector.py: cv-bake-all-flags, cv-bake-bad-alpha, cv-validate-extra-flags (+3 more) |
| 42 | `--apply-layers` | flag | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 43 | `--author` | flag | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 44 | `--base` | flag | **bind** | passes it to captain_vector.py: cv-bake-all-flags, cv-bake-bad-alpha, cv-bake-missing-file-ok (+9 more) |
| 45 | `--base-repo` | flag | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 46 | `--baseline` | flag | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 47 | `--batch` | flag | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 48 | `--contrast` | flag | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 49 | `--description` | flag | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 50 | `--device` | flag | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 51 | `--dtype` | flag | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 52 | `--estimator` | flag | **bind** | passes it to captain_vector.py: cv-validate-bad-choice, trap-107-validate |
| 53 | `--expect-sha256` | flag | **bind** | passes it to captain_vector.py: cv-audit-expect-wrong, cv-audit-sha-empty, cv-audit-sha-missing-arg (+11 more) |
| 54 | `--force` | flag | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 55 | `--fpr` | flag | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 56 | `--harmful` | flag | **bind** | passes it to captain_vector.py: cv-validate-derive-missing-out, cv-validate-derive-no-torch, cv-validate-derive-winsorize (+3 more) |
| 57 | `--harmless` | flag | **bind** | passes it to captain_vector.py: cv-validate-derive-missing-out, cv-validate-derive-no-torch, cv-validate-derive-winsorize (+3 more) |
| 58 | `--hook` | flag | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 59 | `--interpolate-dropped` | flag | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 60 | `--json` | flag | **bind** | passes it to captain_vector.py: cv-audit-json-alpha-nan, cv-audit-json-audit-empty-width, cv-audit-json-audit-gap (+80 more) |
| 61 | `--k` | flag | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 62 | `--mask` | flag | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 63 | `--max-mem-per-gpu` | flag | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 64 | `--max-new` | flag | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 65 | `--min-null-ratio` | flag | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 66 | `--min-top1-energy` | flag | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 67 | `--model` | flag | **bind** | passes it to captain_vector.py: cv-validate-derive-missing-out, cv-validate-derive-no-torch, cv-validate-derive-winsorize (+6 more) |
| 68 | `--modules` | flag | **bind** | passes it to captain_vector.py: cv-bake-all-flags, trap-116-bake |
| 69 | `--out` | flag | **bind** | passes it to captain_vector.py: cv-bake-all-flags, cv-bake-bad-alpha, cv-bake-missing-file-ok (+65 more) |
| 70 | `--probes` | flag | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 71 | `--prompts` | flag | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 72 | `--reps` | flag | **bind** | passes it to captain_vector.py: cv-validate-bad-int, trap-106-validate |
| 73 | `--revision` | flag | **bind** | passes it to captain_vector.py: cv-bake-all-flags, trap-116-bake |
| 74 | `--save-directions` | flag | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 75 | `--structure` | flag | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 76 | `--text-only` | flag | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 77 | `--tokens` | flag | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 78 | `--topk` | flag | **bind** | passes it to captain_vector.py: cv-audit-topk-flag, cv-inspect-rank2-uneven-json, cv-inspect-top0-good-r3-hc (+21 more) |
| 79 | `--validate` | flag | **bind** | passes it to captain_vector.py: cv-tb-big-index-r2-validate, cv-tb-big-index-validate, cv-tb-color-name-4301-validate (+158 more) |
| 80 | `--verify` | flag | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 81 | `--verify-batch` | flag | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 82 | `--verify-controls` | flag | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 83 | `--verify-max-new` | flag | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 84 | `--verify-topk` | flag | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 85 | `--winsorize` | flag | **bind** | passes it to captain_vector.py: cv-validate-derive-winsorize, trap-111-validate |
| 86 | `<base>` | flag | **bind** | passes it to captain_vector.py: cv-audit-alpha-bad, cv-audit-alpha-high, cv-audit-alpha-i64 (+623 more) |
| 87 | `<edited>` | flag | **bind** | passes it to captain_vector.py: cv-audit-alpha-bad, cv-audit-alpha-high, cv-audit-alpha-i64 (+623 more) |
| 88 | `<file>` | flag | **bind** | passes it to captain_vector.py: cv-audit-alpha-bad, cv-audit-alpha-high, cv-audit-alpha-i64 (+623 more) |
| 89 | `<gguf>` | flag | **bind** | passes it to captain_vector.py: cv-audit-alpha-bad, cv-audit-alpha-high, cv-audit-alpha-i64 (+623 more) |
| 90 | `raise RuntimeError( "could not locate the decoder layer list` | error-path | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 91 | `raise RuntimeError("no MLP output projection found on this l` | error-path | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 92 | `raise RuntimeError("no attention output projection found on ` | error-path | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 93 | `raise ValueError(f"unknown hook point {hook!r}")` | error-path | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 94 | `raise ValueError( f"base snapshot is at revision {name[:12]}` | error-path | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 95 | `raise ValueError( f"{base}: pinned snapshot {pin[:12]}… not ` | error-path | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 96 | `raise ValueError( f"{snap}: base contains {len(fp8)} float8 ` | error-path | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 97 | `raise ValueError(f"{base}: hub repo dir without refs/main; p` | error-path | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 98 | `raise ValueError(f"{base}: pass the snapshot directory itsel` | error-path | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 99 | `raise ValueError(f"{base}: refs/main points at {sha[:12]}… b` | error-path | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 100 | `raise ValueError(f"{snap}: no model.safetensors[.index.json]` | error-path | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 101 | `raise ValueError(f"{snap}: no embed_tokens or lm_head tensor` | error-path | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 102 | `p.error("firing-profile requires torch")` | error-path | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 103 | `raise SystemExit("steer-lens: F32 tensors only")` | error-path | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 104 | `raise SystemExit("steer-lens: glp.mode must be 'project'")` | error-path | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 105 | `raise SystemExit("steer-lens: no direction tensors in the fi` | error-path | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 106 | `raise SystemExit("steer-lens: rank-k files are not supported` | error-path | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 107 | `raise SystemExit(f"steer-lens: hook {hook_glp!r} has no runt` | error-path | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 108 | `raise SystemExit(f"steer-lens: hook {hook_glp!r} is a spec-3` | error-path | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 109 | `raise ValueError("directions are linearly dependent; the " "` | error-path | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 110 | `p.error("steer-lens requires torch")` | error-path | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 111 | `p.error("pass at least one of --harmful/--harmless/--prompts` | error-path | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 112 | `p.error("probe requires torch")` | error-path | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 113 | `raise ValueError("not a GGUF file")` | error-path | **bind** | runs weightless/tools/captain-vector/captain_vector.py:932: cv-audit-empty, cv-audit-json-not-gguf, cv-audit-not-gguf (+7 more) |
| 114 | `raise ValueError(f"GGUF v{version}, spec covers v3")` | error-path | **bind** | runs weightless/tools/captain-vector/captain_vector.py:942: cv-audit-gguf-v2, cv-inspect-gguf-v2, cv-validate-gguf-v2 |
| 115 | `raise ValueError(f"unsupported array element type {et} for {` | error-path | **bind** | runs weightless/tools/captain-vector/captain_vector.py:966: cv-audit-kv-arr-str, cv-inspect-kv-arr-str, cv-validate-kv-arr-str |
| 116 | `raise ValueError(f"unsupported kv type {vt} for {k!r}")` | error-path | **bind** | runs weightless/tools/captain-vector/captain_vector.py:981: cv-audit-count-lies, cv-audit-kv-type-bad, cv-audit-kv-type-u8 (+6 more) |
| 117 | `p.error("file carries no base revision pin; pass --base expl` | error-path | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 118 | `p.error("no base repo in metadata; pass --base explicitly")` | error-path | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 119 | `p.error("token-lens requires torch")` | error-path | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 120 | `raise ValueError("alarm_line needs scores from both classes"` | error-path | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 121 | `raise ValueError( f"layer {L}: no weight ending in {suffixes` | error-path | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 122 | `raise ValueError( f"{gguf_path}: general.base_model.0.versio` | error-path | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 123 | `raise ValueError("bake implements the projective edit h -= a` | error-path | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 124 | `raise ValueError("no direction.N tensors in this file")` | error-path | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 125 | `raise ValueError(f"layer {L}: direction indices {sorted(js)}` | error-path | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 126 | `raise ValueError(f"{k}: out dim {W.shape[0]} != direction " ` | error-path | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 127 | `raise ValueError(f"{name}: unreadable payload (dtype {dtype}` | error-path | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 128 | `raise ValueError(f"{name}: dtype is not F32 -- refusing to c` | error-path | **bind** | runs weightless/tools/captain-vector/captain_vector.py:1404: cv-export-err-f16, cv-export-err-q4-dtype, trap-089-export |
| 129 | `raise ValueError(f"{name}: shape {dims} is not 1-D -- refusi` | error-path | **bind** | runs weightless/tools/captain-vector/captain_vector.py:1406: cv-export-err-shape-2d, trap-084-export |
| 130 | `raise ValueError(f"glp.dir_scales has {len(scales)} entries ` | error-path | **bind** | runs weightless/tools/captain-vector/captain_vector.py:895: cv-audit-dir-scales-count, cv-audit-rank-neg, cv-inspect-dir-scales-count (+3 more) |
| 131 | `raise ValueError( f"direction width {d.shape[-1]} != stream ` | error-path | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 132 | `raise ValueError("not a GLP control vector: no direction.N t` | error-path | **bind** | runs weightless/tools/captain-vector/captain_vector.py:1252: cv-inspect-no-tensors, cv-inspect-only-foreign-tensors |
| 133 | `raise ValueError(f"direction.{L} missing (found direction " ` | error-path | **bind** | runs weightless/tools/captain-vector/captain_vector.py:1256: cv-inspect-rank2-missing-d0, cv-tb-audit-first-no-d0-inspect |
| 134 | `raise ValueError(f"{name}: unreadable tensor payload " f"(dt` | error-path | **bind** | runs weightless/tools/captain-vector/captain_vector.py:1248: cv-inspect-dtype-unknown-only, cv-inspect-q4-dtype |
| 135 | `raise ValueError( f"{path}: expected a non-empty list of str` | error-path | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 136 | `raise ValueError(f"{path}: records without a 'prompt' key at` | error-path | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 137 | `p.error("--winsorize Q must satisfy 0 < Q < 1")` | error-path | **bind** | runs weightless/tools/captain-vector/captain_vector.py:3075: cv-validate-derive-winsorize |
| 138 | `p.error("derivation requires torch; only --validate works wi` | error-path | **bind** | runs weightless/tools/captain-vector/captain_vector.py:3077: cv-validate-derive-no-torch |
| 139 | `p.error(f"--{req} is required (unless --validate is given)")` | error-path | **bind** | runs weightless/tools/captain-vector/captain_vector.py:3073: cv-validate-derive-missing-out, cv-validate-empty-arg |
| 140 | `sys.exit(" --apply-layers excluded every validated layer")` | error-path | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 141 | `sys.exit(" no layer cleared the null. The contrast is not se` | error-path | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 142 | `sys.exit(_bake_cmd(sys.argv[2:]))` | error-path | **bind** | runs weightless/tools/captain-vector/captain_vector.py:2970: cv-bake-all-flags, cv-bake-bad-alpha, cv-bake-help (+13 more) |
| 143 | `sys.exit(_file_cmd(sys.argv[1], sys.argv[2:]))` | error-path | **bind** | runs weightless/tools/captain-vector/captain_vector.py:2968: cv-audit-alpha-bad, cv-audit-alpha-high, cv-audit-alpha-i64 (+449 more) |
| 144 | `sys.exit(_firing_profile_cmd(sys.argv[2:]))` | error-path | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 145 | `sys.exit(_lens_cmd(sys.argv[2:]))` | error-path | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 146 | `sys.exit(_probe_cmd(sys.argv[2:]))` | error-path | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 147 | `sys.exit(_recover_cmd(sys.argv[2:]))` | error-path | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 148 | `sys.exit(_token_lens_cmd(sys.argv[2:]))` | error-path | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 149 | `sys.exit(f" --verify {k} would leave under 8 prompts per sid` | error-path | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 150 | `sys.exit(validate_gguf(a.validate))` | error-path | **bind** | runs weightless/tools/captain-vector/captain_vector.py:3070: cv-tb-big-index-r2-validate, cv-tb-big-index-validate, cv-tb-color-name-4301-validate (+143 more) |
| 151 | `raise ValueError(f"invalid UTF-8 in string at offset {o}: {e` | error-path | **bind** | runs weightless/tools/captain-vector/captain_vector.py:949: cv-audit-bad-utf8-key, cv-audit-bad-utf8-name, cv-audit-bad-utf8-value (+6 more) |
| 152 | `raise SystemExit( f"no weight tensors ending in {modules} di` | error-path | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 153 | `raise SystemExit( f"refusing to write a projective GLP: medi` | error-path | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 154 | `raise SystemExit(f"edited snapshot is not a local directory:` | error-path | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 155 | `raise ValueError("probe: no layer in common between capture ` | error-path | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 156 | `raise ValueError(f"truncated GGUF: {what} needs {n} byte(s) ` | error-path | **bind** | runs weightless/tools/captain-vector/captain_vector.py:936: cv-audit-huge-dims, cv-audit-huge-rank, cv-audit-huge-string (+32 more) |
| 157 | `raise ValueError("direction.0 is rejected by llama.cpp; excl` | error-path | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 158 | `raise ValueError(f"dir_scales has {len(dir_scales)} entries,` | error-path | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 159 | `raise ValueError(f"direction count differs across layers: {s` | error-path | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |
| 160 | `raise ValueError(f"unknown hook {meta['hook']!r}")` | error-path | **waive** | derivation/torch part of captain_vector.py, out of scope (ADR-001); bake stops at the no-torch error (ADR-005) |

## env (40)

| # | item | kind | action | why / evidence |
|---|---|---|---|---|
| 1 | `COLUMNS` | env | **case** | read by dash (terminal size): I will add a case that sets it |
| 2 | `DSPARK_K3_MLA_PY` | env | **waive** | read only by out-of-scope plugins/patches/derivation (ADR-001) |
| 3 | `DSPARK_K3_MODEL_PY` | env | **waive** | read only by out-of-scope plugins/patches/derivation (ADR-001) |
| 4 | `DSPARK_K3_RUNNER_PY` | env | **waive** | read only by out-of-scope plugins/patches/derivation (ADR-001) |
| 5 | `DSPARK_PROBE_DUMP_DIR` | env | **waive** | read only by out-of-scope plugins/patches/derivation (ADR-001) |
| 6 | `DSPARK_PROBE_LAYERS` | env | **waive** | read only by out-of-scope plugins/patches/derivation (ADR-001) |
| 7 | `DSPARK_PROBE_MAX_TOKENS` | env | **waive** | read only by out-of-scope plugins/patches/derivation (ADR-001) |
| 8 | `DSPARK_PROBE_MIN_TOKENS` | env | **waive** | read only by out-of-scope plugins/patches/derivation (ADR-001) |
| 9 | `HF_HOME` | env | **waive** | read only by bake_lora, which stops at the no-torch error (ADR-005) |
| 10 | `HF_HUB_CACHE` | env | **waive** | read only by bake_lora, which stops at the no-torch error (ADR-005) |
| 11 | `HOME` | env | **bind** | sets it in the case env: task-nonutf8-slug-c-locale, task-tb-nonutf8-slug-strict-stdout, task-tb-broken-symlink-all (+313 more) |
| 12 | `INKLING_GB10_LOAD_RECLAIM` | env | **waive** | read only by out-of-scope plugins/patches/derivation (ADR-001) |
| 13 | `INKLING_LOAD_RECLAIM_MIN_MIB` | env | **waive** | read only by out-of-scope plugins/patches/derivation (ADR-001) |
| 14 | `INKLING_LOAD_RECLAIM_SLEEP_MS` | env | **waive** | read only by out-of-scope plugins/patches/derivation (ADR-001) |
| 15 | `INKLING_REL_ATTN_BACKEND` | env | **waive** | read only by out-of-scope plugins/patches/derivation (ADR-001) |
| 16 | `INKLING_REL_ATTN_TRITON_DECODE` | env | **waive** | read only by out-of-scope plugins/patches/derivation (ADR-001) |
| 17 | `LINES` | env | **case** | read by dash (terminal size): I will add a case that sets it |
| 18 | `NO_COLOR` | env | **bind** | sets it in the case env: task-tb-no-color-wins |
| 19 | `PATH` | env | **bind** | sets it in the case env: serve-ps-not-utf8, serve-external-ssh-missing, serve-ssh-missing (+249 more) |
| 20 | `PYTORCH_ENABLE_MPS_FALLBACK` | env | **waive** | read only by out-of-scope plugins/patches/derivation (ADR-001) |
| 21 | `USERPROFILE` | env | **waive** | read only by expanduser on Windows, which Featherust does not target (ADR-007) |
| 22 | `VLLM_KPOOL_SKIP_DECODE_WRITE` | env | **waive** | read only by out-of-scope plugins/patches/derivation (ADR-001) |
| 23 | `VLLM_KPOOL_SKIP_TAIL_CACHE` | env | **waive** | read only by out-of-scope plugins/patches/derivation (ADR-001) |
| 24 | `WEIGHTLESS_DASH_BASELINES` | env | **bind** | sets it in the case env: dash-baseline-deep-nesting, dash-baseline-big-ints-save, dash-baseline-big-ints-json (+9 more) |
| 25 | `WEIGHTLESS_INKLING_MODEL_PY` | env | **waive** | read only by out-of-scope plugins/patches/derivation (ADR-001) |
| 26 | `WEIGHTLESS_PLE_LAYER_PY` | env | **waive** | read only by out-of-scope plugins/patches/derivation (ADR-001) |
| 27 | `WEIGHTLESS_RELATTN_FA4_PY` | env | **waive** | read only by out-of-scope plugins/patches/derivation (ADR-001) |
| 28 | `WEIGHTLESS_STATE_DIR` | env | **waive** | read only by out-of-scope plugins/patches/derivation (ADR-001) |
| 29 | `WEIGHTLESS_STEERING_MODEL_PY` | env | **waive** | read only by out-of-scope plugins/patches/derivation (ADR-001) |
| 30 | `WEIGHTLESS_STEERING_MODEL_PY_35` | env | **waive** | read only by out-of-scope plugins/patches/derivation (ADR-001) |
| 31 | `WEIGHTLESS_STEER_ALPHA` | env | **waive** | read only by out-of-scope plugins/patches/derivation (ADR-001) |
| 32 | `WEIGHTLESS_STEER_DIAG` | env | **waive** | read only by out-of-scope plugins/patches/derivation (ADR-001) |
| 33 | `WEIGHTLESS_STEER_DIAG_DIR` | env | **waive** | read only by out-of-scope plugins/patches/derivation (ADR-001) |
| 34 | `WEIGHTLESS_STEER_HOOK` | env | **waive** | read only by out-of-scope plugins/patches/derivation (ADR-001) |
| 35 | `WEIGHTLESS_STEER_KERNEL` | env | **waive** | read only by out-of-scope plugins/patches/derivation (ADR-001) |
| 36 | `WEIGHTLESS_STEER_LAYERS` | env | **waive** | read only by out-of-scope plugins/patches/derivation (ADR-001) |
| 37 | `WEIGHTLESS_STEER_MANIFEST_DIR` | env | **waive** | read only by out-of-scope plugins/patches/derivation (ADR-001) |
| 38 | `WEIGHTLESS_STEER_PATH` | env | **waive** | read only by out-of-scope plugins/patches/derivation (ADR-001) |
| 39 | `WEIGHTLESS_TRACE_DIR` | env | **waive** | read only by out-of-scope plugins/patches/derivation (ADR-001) |
| 40 | `WEIGHTLESS_WATCHDOG_VERBOSE` | env | **waive** | read only by out-of-scope plugins/patches/derivation (ADR-001) |
