//! `python3 scripts/task.py [SESSION] [--all]` (task.py `main`).

use super::{fmt_row_value, getmtime, scan_journal};
use pycompat::argparse::{Arg, ArgumentParser, Nargs};
use std::io::Write;

fn parser() -> ArgumentParser {
    let mut ap = ArgumentParser::new("task.py")
        .description("Token/time usage of an omp agent session.")
        .allow_abbrev(false);
    ap.add(
        Arg::positional("session")
            .nargs(Nargs::Optional)
            .help("session .jsonl (default: most recently active)"),
    );
    ap.add(
        Arg::option(&["--all"])
            .store_true()
            .help("one block per session active today"),
    );
    ap
}

/// `os.path.expanduser("~/.omp/agent/sessions")`.
fn sessions_dir() -> String {
    let home = std::env::var("HOME").unwrap_or_default();
    let home = if home == "/" {
        String::new()
    } else {
        home.trim_end_matches('/').to_string()
    };
    format!("{home}/.omp/agent/sessions")
}

/// The names in `dir` in `os.scandir` order, without hidden ones (`glob`'s `*`).
fn listdir(dir: &str, dironly: bool) -> Vec<String> {
    let Ok(rd) = std::fs::read_dir(if dir.is_empty() { "." } else { dir }) else {
        return Vec::new();
    };
    rd.filter_map(Result::ok)
        .filter(|e| !dironly || std::fs::metadata(e.path()).is_ok_and(|m| m.is_dir()))
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| !n.starts_with('.'))
        .collect()
}

fn join(a: &str, b: &str) -> String {
    if b.starts_with('/') || a.is_empty() {
        b.to_string()
    } else if a.ends_with('/') {
        format!("{a}{b}")
    } else {
        format!("{a}/{b}")
    }
}

/// `glob.glob(os.path.join(SESSIONS, "*", "*.jsonl"))`.
fn glob_sessions(sessions: &str) -> Vec<String> {
    let mut out = Vec::new();
    for d in listdir(sessions, true) {
        let dir = join(sessions, &d);
        for n in listdir(&dir, false) {
            if n.ends_with(".jsonl") {
                out.push(join(&dir, &n));
            }
        }
    }
    out
}

fn dirname(p: &str) -> &str {
    let i = p.rfind('/').map_or(0, |i| i + 1);
    let head = &p[..i];
    if !head.is_empty() && head.chars().any(|c| c != '/') {
        head.trim_end_matches('/')
    } else {
        head
    }
}

fn basename(p: &str) -> &str {
    p.rfind('/').map_or(p, |i| &p[i + 1..])
}

fn mtime(p: &str) -> f64 {
    getmtime(p).unwrap_or(f64::NAN)
}

/// The UTC day number of a POSIX time (`datetime.fromtimestamp(t, timezone.utc).date()`).
fn utc_day(t: f64) -> i64 {
    // fromtimestamp rounds to the microsecond (half to even) before splitting.
    let us = (t * 1e6).round_ties_even() as i64;
    us.div_euclid(86_400_000_000)
}

/// task.py `main`; `argv[0]` is `"task"`.
pub fn main(argv: &[String]) -> i32 {
    let args = argv.get(1..).unwrap_or(&[]);
    let ns = match parser().parse_args(args) {
        Ok(ns) => ns,
        Err(exit) => return exit.emit(),
    };
    let session = ns.get_str("session").filter(|s| !s.is_empty());
    let all = ns.get_bool("all");
    let mut out = String::new();
    let mut err = String::new();
    let code = run(session.as_deref(), all, &mut out, &mut err);
    let _ = std::io::stdout().write_all(out.as_bytes());
    let _ = std::io::stdout().flush();
    let _ = std::io::stderr().write_all(err.as_bytes());
    code
}

fn run(session: Option<&str>, all: bool, out: &mut String, err: &mut String) -> i32 {
    let files: Vec<String> = if let Some(s) = session {
        vec![s.to_string()]
    } else {
        let sessions = sessions_dir();
        let mut files = glob_sessions(&sessions);
        if files.is_empty() {
            err.push_str(&format!("no omp sessions under {sessions}\n"));
            return 1;
        }
        if all {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0.0, |d| d.as_secs_f64());
            let today = utc_day(now);
            files.retain(|f| utc_day(mtime(f)) == today);
            files.sort_by(|a, b| {
                mtime(a)
                    .partial_cmp(&mtime(b))
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            files
        } else {
            // max() keeps the first of equal keys.
            let mut best = 0;
            for i in 1..files.len() {
                if mtime(&files[i]) > mtime(&files[best]) {
                    best = i;
                }
            }
            vec![files[best].clone()]
        }
    };
    let mut shown = 0;
    for path in &files {
        let s = match scan_journal(path) {
            Ok(s) => s,
            Err(e) => {
                err.push_str(&traceback(&e));
                return 1;
            }
        };
        let Some(s) = s else {
            if session.is_some() {
                err.push_str(&format!("no model usage recorded in {path}\n"));
                return 1;
            }
            continue;
        };
        shown += 1;
        let row = match fmt_row_value(&s.to_value()) {
            Ok(r) => r,
            Err(e) => {
                err.push_str(&traceback(&e));
                return 1;
            }
        };
        let slug = basename(dirname(path));
        out.push_str(&format!("{slug}  ·  {}\n", basename(path)));
        out.push_str(&format!("  {row}\n\n"));
    }
    if shown > 0 { 0 } else { 1 }
}

/// An uncaught exception: Python prints a traceback and exits 1. Only its last line is
/// reproduced.
fn traceback(e: &str) -> String {
    format!("Traceback (most recent call last):\n{e}\n")
}
