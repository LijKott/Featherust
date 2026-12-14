//! `weightless.py`: the front door. Prints the command list, answers `help <cmd>`,
//! `validate --help` and `test`'s own argparse, suggests a close command for an unknown one,
//! and hands every command to `dispatch` (in-process ports) or execs the original script.

use pycompat::argparse::{Arg, ArgumentParser};
use std::io::{IsTerminal, Write};

const DOC: &str = "weightless — one front door for the toolkit.

    python3 weightless.py                 interactive setup wizard (default)
    python3 weightless.py setup           same wizard: lane → env → deploy → clients
    python3 weightless.py serve <lane>    switch the rig to a lane, non-interactive
    python3 weightless.py dash [url]      live lane metrics (scripts/dash.py)
    python3 weightless.py task            token/time usage of the active omp session
    python3 weightless.py test            endpoint smoke suite (tests/smoke/run.sh)
    python3 weightless.py validate f.gguf GLP spec check on a control-vector GGUF
    python3 weightless.py inspect f.gguf  metadata + per-layer stats of a GLP GGUF
    python3 weightless.py export f.gguf --out v.safetensors
                                          direction tensors as .safetensors
    python3 weightless.py audit f.gguf    supply-chain audit: prove the file is
                                          the complete delta, nothing hidden
    python3 weightless.py bake f.gguf --base <model> --out <dir>
                                          fold the vector into a PEFT LoRA adapter

Stdlib only. Each subcommand execs the real script with the remaining
arguments, so the scripts keep working standalone and there is exactly one
implementation of each feature.";

/// `COMMANDS`: name, the script it execs (relative to the root, `None` = run.sh via bash),
/// extra leading arguments, and its description.
const COMMANDS: &[(&str, &str, &[&str], &str)] = &[
    (
        "setup",
        "setup.py",
        &[],
        "interactive setup wizard: lane pick → env → deploy → omp/hermes + tests",
    ),
    (
        "serve",
        "setup.py",
        &["serve"],
        "switch the rig to a lane, non-interactive: serve <name|#> [--skip-assets] [--skip-wait] (cloud lanes: Modal deploy)",
    ),
    (
        "dash",
        "scripts/dash.py",
        &[],
        "live metrics for a serving lane (prefill/decode, queue, KV, spec decode); --bench runs an active, counter-isolated benchmark",
    ),
    (
        "task",
        "scripts/task.py",
        &[],
        "token/time usage of an omp agent session (active task, or --all)",
    ),
    (
        "test",
        "tests/smoke/run.sh",
        &[],
        "endpoint smoke suite against the configured base URL",
    ),
    (
        "validate",
        "tools/captain-vector/captain_vector.py",
        &["--validate"],
        "GLP spec check on a control-vector GGUF (exit 1 on FAIL)",
    ),
    (
        "inspect",
        "tools/captain-vector/captain_vector.py",
        &["inspect"],
        "metadata and per-layer stats of a control-vector GGUF [--json] [--topk N]",
    ),
    (
        "export",
        "tools/captain-vector/captain_vector.py",
        &["export"],
        "export direction tensors as .safetensors (--out required)",
    ),
    (
        "audit",
        "tools/captain-vector/captain_vector.py",
        &["audit"],
        "supply-chain audit of a control-vector GGUF [--json] [--expect-sha256 HEX]",
    ),
    (
        "bake",
        "tools/captain-vector/captain_vector.py",
        &["bake"],
        "bake a GGUF vector into a rank-1 PEFT LoRA adapter (--base/--out required)",
    ),
    (
        "lane",
        "scripts/lane.py",
        &[],
        "deploy a third-party recipe with GLP: lane list | up <name> [--vector F] [--dry-run] | check <name>",
    ),
];

fn out(s: &str) {
    let mut o = std::io::stdout().lock();
    let _ = o.write_all(s.as_bytes());
    let _ = o.flush();
}

fn err(s: &str) {
    let _ = std::io::stderr().lock().write_all(s.as_bytes());
}

/// weightless.py `main`. `argv` is what follows the program name (Python strs: undecodable
/// bytes as `pycompat::pystr` surrogates); `dispatch(cmd, rest)`
/// runs a ported command in process and returns its exit code, or `None` to exec the
/// original script as weightless.py does.
pub fn main(argv: &[String], dispatch: &dyn Fn(&str, &[String]) -> Option<i32>) -> i32 {
    let mut argv: Vec<String> = argv.to_vec();
    if argv.is_empty() {
        argv = vec![
            if std::io::stdin().is_terminal() {
                "setup"
            } else {
                "--help"
            }
            .to_string(),
        ];
    }
    let mut cmd = argv[0].clone();
    let mut rest: Vec<String> = argv[1..].to_vec();
    if cmd == "help" && !rest.is_empty() {
        cmd = rest[0].clone();
        rest = rest[1..].to_vec();
        rest.push("--help".into());
    }
    if matches!(cmd.as_str(), "-h" | "--help" | "help") {
        let mut s = format!("{DOC}\n\ncommands:\n");
        for (name, _, _, desc) in COMMANDS {
            s.push_str(&format!(
                "  {} {desc}\n",
                pycompat::fmt::format_str("6s", name)
            ));
        }
        out(&s);
        return 0;
    }
    if let Some(&(name, script, extra, desc)) = COMMANDS.iter().find(|c| c.0 == cmd) {
        if name == "validate" && rest.iter().any(|a| a == "-h" || a == "--help") {
            let mut p = ArgumentParser::new("weightless validate").description(desc);
            p.add(
                Arg::positional("file")
                    .metavar("FILE.gguf")
                    .help("control-vector GGUF to validate"),
            );
            out(&p.format_help());
            return 0;
        }
        if name == "test" {
            let p = ArgumentParser::new("weightless test")
                .description("Run endpoint smoke tests.")
                .epilog("Configure the endpoint with WEIGHTLESS_BASE_URL and WEIGHTLESS_MODEL.");
            if let Err(exit) = p.parse_args(&rest) {
                return exit.emit();
            }
        }
        if let Some(code) = dispatch(name, &rest) {
            return code;
        }
        let root = pycompat::root();
        let path = root.join(script).to_string_lossy().into_owned();
        let mut target: Vec<String> = if name == "test" {
            vec!["bash".into(), path]
        } else {
            vec!["python3".into(), path]
        };
        target.extend(extra.iter().map(|s| s.to_string()));
        target.extend(rest);
        let e = execvp(&target);
        let errno = e.raw_os_error().unwrap_or(0);
        err(&pycompat::pystr::backslashreplace(&format!(
            "weightless: cannot start {cmd}: [Errno {errno}] {}\n",
            strerror(errno)
        )));
        return if errno == 2 { 127 } else { 126 };
    }
    let names: Vec<&str> = COMMANDS.iter().map(|c| c.0).collect();
    let suggestion = pycompat::difflib::get_close_matches(&cmd, &names, 1, 0.6);
    let hint = suggestion
        .first()
        .map(|s| format!(" Did you mean '{s}'?"))
        .unwrap_or_default();
    err(&format!(
        "weightless: unknown command {}.{hint} Try --help.\n",
        pycompat::str_repr(&cmd)
    ));
    2
}

fn strerror(errno: i32) -> String {
    let s = std::io::Error::from_raw_os_error(errno).to_string();
    match s.rfind(" (os error ") {
        Some(i) => s[..i].to_string(),
        None => s,
    }
}

/// `os.execvp(args[0], args)`: returns only on failure, with the error Python raises
/// (the first error that is not ENOENT/ENOTDIR, else the last one).
fn execvp(args: &[String]) -> std::io::Error {
    use std::os::unix::process::CommandExt;
    let file = &args[0];
    let os = |s: &str| pycompat::pystr::to_os(s).unwrap_or_else(|_| s.into());
    let exec = |full: &str| {
        // SPAWNS: weightless.py execs the script with os.execvp.
        std::process::Command::new(os(full))
            .arg0(os(file))
            .args(args[1..].iter().map(|a| os(a)))
            .exec()
    };
    if file.contains('/') {
        return exec(file);
    }
    let path = std::env::var("PATH").unwrap_or_else(|_| "/bin:/usr/bin".into());
    let mut saved: Option<std::io::Error> = None;
    let mut last = std::io::Error::from_raw_os_error(2);
    for dir in path.split(':') {
        let full = if dir.is_empty() {
            file.clone()
        } else if dir.ends_with('/') {
            format!("{dir}{file}")
        } else {
            format!("{dir}/{file}")
        };
        // A bare name would make Command search PATH again: anchor it to the cwd.
        let full = if full.contains('/') {
            full
        } else {
            format!("./{full}")
        };
        let e = exec(&full);
        let errno = e.raw_os_error().unwrap_or(0);
        if errno != 2 && errno != 20 && saved.is_none() {
            saved = Some(std::io::Error::from_raw_os_error(errno));
        }
        last = e;
    }
    saved.unwrap_or(last)
}
