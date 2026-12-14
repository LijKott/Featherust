//! `python3 scripts/task.py [SESSION] [--all]` (task.py `main`).

use super::{at, fmt_row_items, getmtime, scan_journal};
use pycompat::argparse::{Arg, ArgumentParser, Nargs};
use pycompat::ospath;
use pycompat::traceback::{self as tb, Kind};
use std::ffi::OsString;
use std::io::Write;
use std::os::unix::ffi::OsStrExt;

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
    ospath::expanduser("~/.omp/agent/sessions").unwrap_or_else(|_| "~/.omp/agent/sessions".into())
}

/// The UTC day number of a POSIX time (`datetime.fromtimestamp(t, timezone.utc).date()`).
fn utc_day(t: f64) -> i64 {
    // fromtimestamp rounds to the microsecond (half to even) before splitting.
    let us = (t * 1e6).round_ties_even() as i64;
    us.div_euclid(86_400_000_000)
}

fn main_at(line: usize, seg: &str) -> impl FnOnce(String) -> String + use<> {
    at(line, "main", seg, Kind::Call)
}

/// What goes to stderr (`backslashreplace` for surrogates).
fn err_text(s: &str) -> String {
    pycompat::pystr::backslashreplace(s)
}

/// task.py `main`; `argv[0]` is `"task"`.
pub fn main(argv: &[String]) -> i32 {
    let os: Vec<OsString> = argv.iter().map(OsString::from).collect();
    main_os(&os)
}

/// task.py `main` on OS arguments (non-UTF-8 bytes kept, as Python's surrogateescape).
pub fn main_os(argv: &[OsString]) -> i32 {
    let strs: Vec<String> = argv
        .get(1..)
        .unwrap_or(&[])
        .iter()
        .map(|a| pycompat::pystr::from_os(a))
        .collect();
    let ns = match parser().parse_args(&strs) {
        Ok(ns) => ns,
        Err(exit) => return exit.emit(),
    };
    let session = ns.get_str("session").filter(|s| !s.is_empty());
    let all = ns.get_bool("all");
    let mut out = Vec::new();
    let mut err = String::new();
    let code = match run(session.as_deref(), all, &mut out, &mut err) {
        Ok(c) => c,
        Err(e) => {
            let e = at(139, "<module>", "main()", Kind::Call)(e);
            err.push_str(&tb::report(&e));
            1
        }
    };
    let _ = std::io::stdout().write_all(&out);
    let _ = std::io::stdout().flush();
    let _ = std::io::stderr().write_all(err.as_bytes());
    code
}

/// `print(text)` to stdout: the encoder's error handler decides what an undecodable byte
/// does (written back under surrogateescape, UnicodeEncodeError under strict).
fn print(out: &mut Vec<u8>, text: &str) -> Result<(), String> {
    let bytes = match pycompat::pystr::to_os(text) {
        Ok(b) if stdout_escapes() || !pycompat::pystr::has_surrogate(text) => b,
        _ => {
            let msg = pycompat::pystr::utf8_encode_error(text, "utf-8").unwrap_or_default();
            return Err(format!("UnicodeEncodeError: {msg}"));
        }
    };
    out.extend_from_slice(bytes.as_bytes());
    out.push(b'\n');
    Ok(())
}

/// Python's stdout error handler is `surrogateescape` under the C/POSIX locale or UTF-8
/// mode, else `strict`.
fn stdout_escapes() -> bool {
    if std::env::var_os("PYTHONUTF8").is_some_and(|v| v == "1") {
        return true;
    }
    let locale = ["LC_ALL", "LC_CTYPE", "LANG"]
        .iter()
        .filter_map(std::env::var_os)
        .find(|v| !v.is_empty());
    locale.is_none_or(|l| l == "C" || l == "POSIX")
}

fn run(
    session: Option<&str>,
    all: bool,
    out: &mut Vec<u8>,
    err: &mut String,
) -> Result<i32, String> {
    let files: Vec<String> = if let Some(s) = session {
        vec![s.to_string()]
    } else {
        let sessions = sessions_dir();
        let pattern = ospath::join(&ospath::join(&sessions, "*"), "*.jsonl");
        let files = ospath::glob(&pattern);
        if files.is_empty() {
            err.push_str(&format!("no omp sessions under {}\n", err_text(&sessions)));
            return Ok(1);
        }
        if all {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0.0, |d| d.as_secs_f64());
            let today = utc_day(now);
            let mut kept = Vec::new();
            for f in files {
                let t = getmtime(&f).map_err(main_at(117, "os.path.getmtime(f)"))?;
                if utc_day(t) == today {
                    kept.push(f);
                }
            }
            let mut keyed = Vec::new();
            for f in kept {
                let t = getmtime(&f).map_err(main_at(118, "files.sort(key=os.path.getmtime)"))?;
                keyed.push((t, f));
            }
            // list.sort is stable.
            keyed.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
            keyed.into_iter().map(|(_, f)| f).collect()
        } else {
            // max() keeps the first of equal keys.
            let mut best: Option<(f64, usize)> = None;
            for (i, f) in files.iter().enumerate() {
                let t = getmtime(f).map_err(main_at(120, "max(files, key=os.path.getmtime)"))?;
                if best.is_none_or(|(b, _)| t > b) {
                    best = Some((t, i));
                }
            }
            let i = best.map_or(0, |(_, i)| i);
            vec![files[i].clone()]
        }
    };
    let mut shown = 0;
    for path in &files {
        let s = scan_journal(path).map_err(main_at(124, "scan(path)"))?;
        let Some(s) = s else {
            if session.is_some() {
                err.push_str(&format!("no model usage recorded in {}\n", err_text(path)));
                return Ok(1);
            }
            continue;
        };
        shown += 1;
        let dir = ospath::dirname(path);
        let line = format!("{}  ·  {}", ospath::basename(&dir), ospath::basename(path));
        print(out, &line).map_err(main_at(
            132,
            "print(f\"{slug}  ·  {os.path.basename(path)}\")",
        ))?;
        let row = fmt_row_items(&|k| s.item(k)).map_err(main_at(133, "fmt_row(s)"))?;
        print(out, &format!("  {row}"))?;
        print(out, "")?;
    }
    Ok(if shown > 0 { 0 } else { 1 })
}
