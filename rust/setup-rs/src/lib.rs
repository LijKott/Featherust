//! Rust port of weightless/setup.py: the setup wizard (`setup`) and the
//! non-interactive lane switch (`serve`).

pub mod cli;
pub mod pyrt;
pub mod setup;
pub mod tui;

/// `weightless setup ...` / `weightless serve ...`: argv starts with the command
/// word ("setup" runs setup.py with the rest, "serve" runs `setup.py serve ...`).
/// Returns the process exit code.
pub fn main(argv: &[String]) -> i32 {
    let args: Vec<String> = match argv.first().map(String::as_str) {
        Some("setup") => argv[1..].to_vec(),
        Some("serve") => argv.to_vec(),
        _ => argv.to_vec(),
    };
    // KeyboardInterrupt: restore the terminal, "Cancelled.", exit 130.
    let _ = ctrlc::set_handler(|| {
        if tui::ACTIVE.load(std::sync::atomic::Ordering::SeqCst) {
            tui::restore_terminal();
        }
        pyrt::flush_out();
        pyrt::eprint("\nCancelled.");
        std::process::exit(130);
    });
    let r = setup::main(&args);
    let code = match r {
        Ok(rc) => setup::exit_code(rc),
        Err(pyrt::PyExc::Exit(c)) => c,
        Err(e) => {
            pyrt::flush_out();
            let tb = e.traceback();
            let tb = if tb.starts_with("Traceback (most recent call last):\n  File") {
                // the module frame of `sys.exit(main())`
                tb.replacen(
                    "Traceback (most recent call last):\n",
                    &format!(
                        "Traceback (most recent call last):\n  File \"{}\", line 2803, in <module>\n    sys.exit(main())\n             ~~~~^^\n",
                        pyrt::join(&setup::g().here, "setup.py")
                    ),
                    1,
                )
            } else {
                tb
            };
            let tb = if stderr_can_colorize() {
                colorize_traceback(&tb)
            } else {
                tb
            };
            use std::io::Write;
            let _ = std::io::stderr().write_all(tb.as_bytes());
            1
        }
    };
    pyrt::flush_out();
    code
}

/// `_colorize.can_colorize(file=sys.stderr)` (what 3.14's traceback printer asks).
fn stderr_can_colorize() -> bool {
    use std::io::IsTerminal;
    let get = |k: &str| std::env::var_os(k).map(|v| v.to_string_lossy().into_owned());
    match get("PYTHON_COLORS").as_deref() {
        Some("0") => return false,
        Some("1") => return true,
        _ => {}
    }
    if get("NO_COLOR").is_some_and(|v| !v.is_empty()) {
        return false;
    }
    if get("FORCE_COLOR").is_some_and(|v| !v.is_empty()) {
        return true;
    }
    if get("TERM").as_deref() == Some("dumb") {
        return false;
    }
    std::io::stderr().is_terminal()
}

const MAGENTA: &str = "\x1b[35m";
const RESET: &str = "\x1b[0m";

fn is_caret_line(line: &str) -> bool {
    let t = line.trim_start_matches(' ');
    !t.is_empty() && t.chars().all(|c| c == '~' || c == '^')
}

/// Paint a source line by the `~`/`^` marks under it.
fn paint_source(src: &str, marks: &str) -> (String, String) {
    let mut out_src = String::new();
    let mut out_marks = String::new();
    let mk: Vec<char> = marks.chars().collect();
    let mut cur: Option<char> = None;
    let style = |c: char| if c == '^' { "\x1b[1;31m" } else { "\x1b[31m" };
    for (i, ch) in src.chars().enumerate() {
        let m = mk.get(i).copied().filter(|c| *c == '~' || *c == '^');
        if m != cur {
            if cur.is_some() {
                out_src.push_str(RESET);
                out_marks.push_str(RESET);
            }
            if let Some(c) = m {
                out_src.push_str(style(c));
                out_marks.push_str(style(c));
            }
            cur = m;
        }
        out_src.push(ch);
        out_marks.push(mk.get(i).copied().unwrap_or(' '));
    }
    if cur.is_some() {
        out_src.push_str(RESET);
        out_marks.push_str(RESET);
    }
    (out_src, out_marks.trim_end_matches(' ').to_string())
}

/// Python 3.14's colored traceback from the plain text.
fn colorize_traceback(tb: &str) -> String {
    let lines: Vec<&str> = tb.split_inclusive('\n').collect();
    let mut out = String::new();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i].strip_suffix('\n').unwrap_or(lines[i]);
        if i == 0 {
            out.push_str(lines[i]);
        } else if let Some(rest) = line.strip_prefix("  File \"") {
            // `  File "path", line N, in func`
            let (path, tail) = rest.rsplit_once("\", line ").unwrap_or((rest, ""));
            let (num, func) = tail.split_once(", in ").unwrap_or((tail, ""));
            out.push_str(&format!(
                "  File {MAGENTA}\"{path}\"{RESET}, line {MAGENTA}{num}{RESET}, in {MAGENTA}{func}{RESET}\n"
            ));
        } else if line.starts_with("    ") {
            if let Some(next) = lines.get(i + 1).map(|l| l.trim_end_matches('\n'))
                && is_caret_line(next)
            {
                let (a, b) = paint_source(line, next);
                out.push_str(&format!("{a}\n{b}\n"));
                i += 2;
                continue;
            }
            out.push_str(lines[i]);
        } else {
            // The exception: `Type: message` (the rest of the text).
            let rest: String = lines[i..].concat();
            let body = rest.strip_suffix('\n').unwrap_or(&rest);
            match body.split_once(": ") {
                Some((kind, msg)) => {
                    out.push_str(&format!("\x1b[1;35m{kind}{RESET}: {MAGENTA}{msg}{RESET}\n"))
                }
                None => out.push_str(&format!("\x1b[1;35m{body}{RESET}\n")),
            }
            break;
        }
        i += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Recorded from CPython 3.14 on a pty (`setup --plain`, menu answer '²'),
    /// once with colors and once with PYTHON_COLORS=0.
    #[test]
    fn traceback_colors_match_python() {
        let plain = include_str!("../tests/fixtures/menu-traceback-plain.txt");
        let color = include_str!("../tests/fixtures/menu-traceback-color.txt");
        assert_eq!(colorize_traceback(plain), color);
    }
}
