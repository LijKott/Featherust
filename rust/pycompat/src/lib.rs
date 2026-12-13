//! Python-compatible helpers shared by the Featherust units.
//!
//! Every function here reproduces what CPython 3.14 prints, byte for byte, for the
//! subset of the standard library the weightless scripts use. See each module.

pub mod argparse;
pub mod difflib;
pub mod fmt;
pub mod json;
pub mod oserr;
pub mod shlex;
pub mod textwrap;

use std::io::IsTerminal;
use std::path::PathBuf;
use unicode_properties::{GeneralCategory, UnicodeGeneralCategory};

/// The weightless toolkit root: `$WEIGHTLESS_ROOT` if set (and non-empty), else the
/// nearest `weightless/` checkout (or toolkit folder itself) above the running binary,
/// then above the current directory, canonicalized; else `weightless` relative to the
/// current directory.
pub fn root() -> PathBuf {
    if let Some(r) = std::env::var_os("WEIGHTLESS_ROOT")
        && !r.is_empty()
    {
        return PathBuf::from(r);
    }
    let starts = [
        std::env::current_exe()
            .ok()
            .and_then(|e| e.canonicalize().ok()),
        std::env::current_dir().ok(),
    ];
    for start in starts.into_iter().flatten() {
        for dir in start.ancestors() {
            for cand in [dir.join("weightless"), dir.to_path_buf()] {
                if cand.join("weightless.py").is_file() && cand.join("lanes").is_dir() {
                    return cand.canonicalize().unwrap_or(cand);
                }
            }
        }
    }
    PathBuf::from("weightless")
}

/// `shutil.get_terminal_size().columns`: `$COLUMNS` if it is a positive int, else
/// the size of the terminal on stdout (fd 1), else 80.
pub fn terminal_columns() -> usize {
    if let Ok(c) = std::env::var("COLUMNS")
        && let Ok(n) = c.trim().parse::<i64>()
        && n > 0
    {
        return n as usize;
    }
    match rustix::termios::tcgetwinsize(std::io::stdout()) {
        Ok(ws) if ws.ws_col > 0 => ws.ws_col as usize,
        _ => 80,
    }
}

/// `shutil.get_terminal_size().lines` (same rules, `$LINES`, fallback 24).
pub fn terminal_lines() -> usize {
    if let Ok(c) = std::env::var("LINES")
        && let Ok(n) = c.trim().parse::<i64>()
        && n > 0
    {
        return n as usize;
    }
    match rustix::termios::tcgetwinsize(std::io::stdout()) {
        Ok(ws) if ws.ws_row > 0 => ws.ws_row as usize,
        _ => 24,
    }
}

/// `_colorize.can_colorize()` for sys.stdout (what argparse 3.14 consults, even for
/// usage written to stderr): PYTHON_COLORS=0/1, NO_COLOR, FORCE_COLOR, TERM=dumb,
/// then isatty(stdout).
pub fn can_colorize() -> bool {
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
    std::io::stdout().is_terminal()
}

/// Python `str.isprintable()` for one character.
pub fn is_printable(c: char) -> bool {
    if c.is_ascii() {
        return (' '..='~').contains(&c);
    }
    use GeneralCategory::*;
    !matches!(
        c.general_category(),
        Control
            | Format
            | Surrogate
            | PrivateUse
            | Unassigned
            | LineSeparator
            | ParagraphSeparator
            | SpaceSeparator
    )
}

/// Python `repr(str)`.
pub fn str_repr(s: &str) -> String {
    let q = if s.contains('\'') && !s.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut out = String::new();
    out.push(q);
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            c if c == q => {
                out.push('\\');
                out.push(c);
            }
            c if is_printable(c) => out.push(c),
            c if (c as u32) < 0x100 => out.push_str(&format!("\\x{:02x}", c as u32)),
            c if (c as u32) < 0x10000 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push_str(&format!("\\U{:08x}", c as u32)),
        }
    }
    out.push(q);
    out
}
