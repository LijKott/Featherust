//! CPython 3.14's report of an uncaught exception (`traceback._print_exception_bltin`):
//! `Traceback (most recent call last):`, one block per frame (File line, the source lines
//! read at run time like `linecache`, the caret line under 3.14's anchor rules), then
//! `Type: message`; ANSI colors when `_colorize.can_colorize(file=sys.stderr)`.
//!
//! A port raises with a `String` error `"Type: message"`. Each Python frame the exception
//! passes through appends itself to that string with [`at`] (innermost first), so the
//! string keeps its prefix (callers that test `starts_with` keep working) and a caught
//! error simply drops its frames. [`report`] renders it.
//!
//! The position of the failing instruction is given as the source text of its expression
//! ([`Site::find`]); it is located in the line read from the file. The anchor kind (call,
//! subscript, binary operator, none) is what `ast` would find for that segment.

use std::io::IsTerminal;
use std::path::Path;

/// The directory of CPython's standard library modules (for frames inside them).
pub const STDLIB: &str = "/usr/lib/python3.14";

const SEP: char = '\u{1}';
const FIELD: char = '\u{2}';

/// What `_extract_caret_anchors_from_line_segment` finds in a segment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// No anchors (attribute load, name, statement, ...).
    Plain,
    /// `func(args)`: `~` under the callee, `^` from `(` to the end.
    Call,
    /// `value[slice]`: `~` under the value, `^` from `[` to the end.
    Sub,
    /// `left OP right` where `left` is the given number of characters of the segment.
    BinOp(usize),
}

/// Where in its frame's source the exception was raised.
#[derive(Clone, Debug, PartialEq)]
pub struct Site {
    pub line: usize,
    /// The last line of the instruction (`line` for a single-line one).
    pub end_line: usize,
    /// Start (in the first line) and end (in the last line) as character offsets; `None`
    /// means: find `seg` in the line.
    pub cols: Option<(usize, usize)>,
    /// The expression's text (single line), found in the source line.
    pub seg: String,
    /// Which occurrence of `seg` on the line (0 = first).
    pub nth: usize,
    pub kind: Kind,
}

impl Site {
    /// The single-line expression `seg` on `line`.
    pub fn find(line: usize, seg: &str, kind: Kind) -> Site {
        Site {
            line,
            end_line: line,
            cols: None,
            seg: seg.to_string(),
            nth: 0,
            kind,
        }
    }

    /// An instruction from `line`:`col` to `end_line`:`end_col` (character offsets, as
    /// `traceback.FrameSummary` positions converted to characters).
    pub fn span(line: usize, col: usize, end_line: usize, end_col: usize, kind: Kind) -> Site {
        Site {
            line,
            end_line,
            cols: Some((col, end_col)),
            seg: String::new(),
            nth: 0,
            kind,
        }
    }

    /// A frame without position information (`<frozen ...>` modules).
    pub fn line_only(line: usize) -> Site {
        Site::find(line, "", Kind::Plain)
    }

    pub fn nth(mut self, nth: usize) -> Site {
        self.nth = nth;
        self
    }
}

/// One frame of the stack: the file as `co_filename`, the function name, the site.
#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    pub file: String,
    pub name: String,
    pub site: Site,
}

/// Appends a frame (the next one out) to the error `e`.
pub fn at(e: String, file: &str, name: &str, site: Site) -> String {
    let kind = match site.kind {
        Kind::Plain => "p".to_string(),
        Kind::Call => "c".to_string(),
        Kind::Sub => "s".to_string(),
        Kind::BinOp(n) => format!("b{n}"),
    };
    let cols = match site.cols {
        Some((c, e)) => format!("{c},{e}"),
        None => String::new(),
    };
    format!(
        "{e}{SEP}{file}{FIELD}{name}{FIELD}{}{FIELD}{}{FIELD}{cols}{FIELD}{}{FIELD}{kind}{FIELD}{}",
        site.line, site.end_line, site.nth, site.seg
    )
}

/// `|e| at(e, file, name, site)` for `map_err`.
pub fn frame(file: &str, name: &str, site: Site) -> impl FnOnce(String) -> String + use<> {
    let file = file.to_string();
    let name = name.to_string();
    move |e| at(e, &file, &name, site)
}

/// The exception text without its frames.
pub fn message(e: &str) -> &str {
    e.split(SEP).next().unwrap_or(e)
}

/// The frames recorded in `e`, innermost first.
pub fn frames(e: &str) -> Vec<Frame> {
    e.split(SEP)
        .skip(1)
        .filter_map(|f| {
            let mut it = f.splitn(8, FIELD);
            let file = it.next()?.to_string();
            let name = it.next()?.to_string();
            let line = it.next()?.parse().ok()?;
            let end_line = it.next()?.parse().ok()?;
            let cols = match it.next()? {
                "" => None,
                c => {
                    let (a, b) = c.split_once(',')?;
                    Some((a.parse().ok()?, b.parse().ok()?))
                }
            };
            let nth = it.next()?.parse().ok()?;
            let kind = match it.next()? {
                "c" => Kind::Call,
                "s" => Kind::Sub,
                k if k.starts_with('b') => Kind::BinOp(k[1..].parse().ok()?),
                _ => Kind::Plain,
            };
            let seg = it.next()?.to_string();
            Some(Frame {
                file,
                name,
                site: Site {
                    line,
                    end_line,
                    cols,
                    seg,
                    nth,
                    kind,
                },
            })
        })
        .collect()
}

/// `_colorize.can_colorize(file=sys.stderr)`.
pub fn can_colorize_stderr() -> bool {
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

/// What Python writes to stderr for the uncaught exception `e` (colored when stderr
/// would be).
pub fn report(e: &str) -> String {
    format_exception(e, can_colorize_stderr())
}

struct Theme {
    filename: &'static str,
    line_no: &'static str,
    frame: &'static str,
    typ: &'static str,
    message: &'static str,
    highlight: &'static str,
    range: &'static str,
    reset: &'static str,
}

const COLOR: Theme = Theme {
    filename: "\x1b[35m",
    line_no: "\x1b[35m",
    frame: "\x1b[35m",
    typ: "\x1b[1;35m",
    message: "\x1b[35m",
    highlight: "\x1b[1;31m",
    range: "\x1b[31m",
    reset: "\x1b[0m",
};

const PLAIN: Theme = Theme {
    filename: "",
    line_no: "",
    frame: "",
    typ: "",
    message: "",
    highlight: "",
    range: "",
    reset: "",
};

/// The full report of `e`: header, frames outermost first, the final line.
pub fn format_exception(e: &str, colorize: bool) -> String {
    let theme = if colorize { &COLOR } else { &PLAIN };
    let mut frames = frames(e);
    frames.reverse();
    let mut out = String::new();
    if !frames.is_empty() {
        out.push_str("Traceback (most recent call last):\n");
    }
    // StackSummary.format: more than 3 identical consecutive frames are summarized.
    let mut last: Option<(&str, usize, &str)> = None;
    let mut count = 0usize;
    let repeated = |count: usize, out: &mut String| {
        if count > 3 {
            let n = count - 3;
            out.push_str(&format!(
                "  [Previous line repeated {n} more time{}]\n",
                if n > 1 { "s" } else { "" }
            ));
        }
    };
    for f in &frames {
        let key = (f.file.as_str(), f.site.line, f.name.as_str());
        if last != Some(key) {
            repeated(count, &mut out);
            last = Some(key);
            count = 0;
        }
        count += 1;
        if count > 3 {
            continue;
        }
        out.push_str(&format_frame(f, theme, colorize));
    }
    repeated(count, &mut out);
    out.push_str(&final_line(message(e), theme));
    out
}

fn final_line(msg: &str, theme: &Theme) -> String {
    let (typ, value) = match msg.split_once(": ") {
        Some((t, v)) if !t.contains(' ') && !t.is_empty() => (t, Some(v)),
        _ => (msg, None),
    };
    match value {
        Some(v) if !v.is_empty() => format!(
            "{}{typ}{}: {}{v}{}\n",
            theme.typ, theme.reset, theme.message, theme.reset
        ),
        _ => format!("{}{typ}{}\n", theme.typ, theme.reset),
    }
}

/// The CPython 3.14 modules whose frames the ports print, compiled in (stdlib/README.md),
/// so their source lines do not depend on the Python installed where the binary runs.
fn embedded_stdlib(file: &str) -> Option<&'static str> {
    let rel = file.strip_prefix(STDLIB)?.strip_prefix('/')?;
    Some(match rel {
        "json/decoder.py" => include_str!("../stdlib/json/decoder.py"),
        "json/__init__.py" => include_str!("../stdlib/json/__init__.py"),
        "shlex.py" => include_str!("../stdlib/shlex.py"),
        "subprocess.py" => include_str!("../stdlib/subprocess.py"),
        "re/__init__.py" => include_str!("../stdlib/re/__init__.py"),
        _ => return None,
    })
}

/// `linecache.getline(file, n)` (`""` when unreadable).
fn getline(file: &str, n: usize) -> String {
    let bytes = match embedded_stdlib(file) {
        Some(text) => text.as_bytes().to_vec(),
        None => match std::fs::read(Path::new(file)) {
            Ok(b) => b,
            Err(_) => return String::new(),
        },
    };
    let Ok(text) = String::from_utf8(bytes) else {
        return String::new();
    };
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    split_keep(text)
        .get(n.wrapping_sub(1))
        .cloned()
        .unwrap_or_default()
}

/// `str.splitlines(keepends=True)` for universal newlines as a text file reads them.
fn split_keep(text: &str) -> Vec<String> {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    text.split_inclusive('\n').map(str::to_string).collect()
}

/// `textwrap.dedent`.
pub fn dedent(text: &str) -> String {
    let lines: Vec<&str> = text.split('\n').collect();
    let is_space = |l: &str| !l.is_empty() && l.chars().all(char::is_whitespace);
    let non_blank: Vec<&str> = lines
        .iter()
        .copied()
        .filter(|l| !l.is_empty() && !is_space(l))
        .collect();
    let l1 = non_blank.iter().min().copied().unwrap_or("");
    let l2: Vec<char> = non_blank
        .iter()
        .max()
        .copied()
        .unwrap_or("")
        .chars()
        .collect();
    let mut margin = 0;
    for (i, c) in l1.chars().enumerate() {
        margin = i;
        if l2.get(i) != Some(&c) || !(c == ' ' || c == '\t') {
            break;
        }
    }
    lines
        .iter()
        .map(|l| {
            if is_space(l) {
                String::new()
            } else {
                l.chars().skip(margin).collect()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// East Asian Width W or F (what `_display_width` counts as two columns).
fn wide(c: char) -> bool {
    let c = u32::from(c);
    matches!(c,
        0x1100..=0x115F | 0x231A..=0x231B | 0x2329..=0x232A | 0x23E9..=0x23EC | 0x23F0
        | 0x23F3 | 0x25FD..=0x25FE | 0x2614..=0x2615 | 0x2648..=0x2653 | 0x267F | 0x2693
        | 0x26A1 | 0x26AA..=0x26AB | 0x26BD..=0x26BE | 0x26C4..=0x26C5 | 0x26CE | 0x26D4
        | 0x26EA | 0x26F2..=0x26F3 | 0x26F5 | 0x26FA | 0x26FD | 0x2705 | 0x270A..=0x270B
        | 0x2728 | 0x274C | 0x274E | 0x2753..=0x2755 | 0x2757 | 0x2795..=0x2797 | 0x27B0
        | 0x27BF | 0x2B1B..=0x2B1C | 0x2B50 | 0x2B55 | 0x2E80..=0x303E | 0x3041..=0x33FF
        | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xA000..=0xA4CF | 0xA960..=0xA97F
        | 0xAC00..=0xD7A3 | 0xF900..=0xFAFF | 0xFE10..=0xFE19 | 0xFE30..=0xFE6F
        | 0xFF00..=0xFF60 | 0xFFE0..=0xFFE6 | 0x16FE0..=0x16FE4 | 0x17000..=0x18CFF
        | 0x1B000..=0x1B2FF | 0x1F004 | 0x1F0CF | 0x1F18E | 0x1F191..=0x1F19A
        | 0x1F200..=0x1F251 | 0x1F300..=0x1F320 | 0x1F32D..=0x1F335 | 0x1F337..=0x1F37C
        | 0x1F37E..=0x1F393 | 0x1F3A0..=0x1F3CA | 0x1F3CF..=0x1F3D3 | 0x1F3E0..=0x1F3F0
        | 0x1F3F4 | 0x1F3F8..=0x1F43E | 0x1F440 | 0x1F442..=0x1F4FC | 0x1F4FF..=0x1F53D
        | 0x1F54B..=0x1F54E | 0x1F550..=0x1F567 | 0x1F57A | 0x1F595..=0x1F596 | 0x1F5A4
        | 0x1F5FB..=0x1F64F | 0x1F680..=0x1F6C5 | 0x1F6CC | 0x1F6D0..=0x1F6D2
        | 0x1F6D5..=0x1F6D7 | 0x1F6EB..=0x1F6EC | 0x1F6F4..=0x1F6FC | 0x1F7E0..=0x1F7EB
        | 0x1F90C..=0x1F93A | 0x1F93C..=0x1F945 | 0x1F947..=0x1F9FF | 0x1FA70..=0x1FAFF
        | 0x20000..=0x2FFFD | 0x30000..=0x3FFFD)
}

/// `_display_width(line, offset)`.
fn display_width(line: &[char], offset: usize) -> usize {
    line.iter()
        .take(offset)
        .map(|&c| if wide(c) { 2 } else { 1 })
        .sum()
}

fn is_ident(s: &str) -> bool {
    let mut cs = s.chars();
    cs.next().is_some_and(|c| c == '_' || c.is_alphabetic())
        && cs.all(|c| c == '_' || c.is_alphanumeric())
}

/// The index (in chars) of the bracket `open` matching the final `close` of `seg`.
fn matching_open(seg: &[char], open: char, close: char) -> Option<usize> {
    if seg.last() != Some(&close) {
        return None;
    }
    // Scan forwards tracking strings; record bracket stack positions.
    let mut stack: Vec<(char, usize)> = Vec::new();
    let mut i = 0;
    let mut last_match = None;
    while i < seg.len() {
        let c = seg[i];
        if c == '"' || c == '\'' {
            let q = c;
            i += 1;
            while i < seg.len() && seg[i] != q {
                if seg[i] == '\\' {
                    i += 1;
                }
                i += 1;
            }
        } else if c == '(' || c == '[' || c == '{' {
            stack.push((c, i));
        } else if c == ')' || c == ']' || c == '}' {
            let o = stack.pop();
            if i == seg.len() - 1 {
                last_match = o.filter(|(oc, _)| *oc == open).map(|(_, p)| p);
            }
        }
        i += 1;
    }
    last_match
}

struct Anchors {
    left_line: usize,
    left_end: usize,
    right_line: usize,
    right_start: usize,
    primary: char,
    secondary: char,
}

/// The anchors of a segment, as (line, char offset) within the segment's lines (line 0
/// offsets are relative to the segment start).
fn anchors(lines: &[Vec<char>], kind: Kind) -> Option<Anchors> {
    let flat: Vec<char> = lines.join(&'\n');
    let pos = |i: usize| -> (usize, usize) {
        let mut i = i;
        for (n, l) in lines.iter().enumerate() {
            if i <= l.len() {
                return (n, i);
            }
            i -= l.len() + 1;
        }
        (lines.len().saturating_sub(1), i)
    };
    let last = lines.len().saturating_sub(1);
    let end = (last, lines.last().map_or(0, Vec::len));
    let pair = |l: (usize, usize), r: (usize, usize)| Anchors {
        left_line: l.0,
        left_end: l.1,
        right_line: r.0,
        right_start: r.1,
        primary: '~',
        secondary: '^',
    };
    match kind {
        Kind::Plain => None,
        Kind::Call => matching_open(&flat, '(', ')').map(|p| pair(pos(p), end)),
        Kind::Sub => matching_open(&flat, '[', ']').map(|p| pair(pos(p), end)),
        Kind::BinOp(left) => {
            let seg = &flat;
            let mut col = left;
            while col < seg.len() && (seg[col].is_whitespace() || seg[col] == ')') {
                col += 1;
            }
            if col >= seg.len() {
                return None;
            }
            let mut right = col + 1;
            if right < seg.len()
                && !seg[right].is_whitespace()
                && !"\\#".contains(seg[right])
                && "*/<>=!@%&|^".contains(seg[right])
            {
                right += 1;
            }
            let (l, c) = pos(col);
            Some(pair((l, c), (l, c + (right - col))))
        }
    }
}

fn format_frame(f: &Frame, theme: &Theme, colorize: bool) -> String {
    let mut row = format!(
        "  File {}\"{}\"{}, line {}{}{}, in {}{}{}\n",
        theme.filename,
        f.file,
        theme.reset,
        theme.line_no,
        f.site.line,
        theme.reset,
        theme.frame,
        f.name,
        theme.reset
    );
    let n = f.site.end_line.max(f.site.line) - f.site.line + 1;
    let orig: Vec<String> = (0..n)
        .map(|k| getline(&f.file, f.site.line + k).trim_end().to_string())
        .collect();
    let joined = format!("{}\n", orig.join("\n"));
    if joined.trim().is_empty() {
        return row;
    }
    let first: Vec<char> = orig[0].chars().collect();
    let (start, end) = match f.site.cols {
        Some(c) => c,
        None => {
            let seg: Vec<char> = f.site.seg.chars().collect();
            let mut found = None;
            let mut k = 0;
            if !seg.is_empty() && seg.len() <= first.len() {
                for i in 0..=first.len() - seg.len() {
                    if first[i..i + seg.len()] == seg[..] {
                        if k == f.site.nth {
                            found = Some(i);
                            break;
                        }
                        k += 1;
                    }
                }
            }
            match found {
                Some(i) => (i, i + seg.len()),
                None => {
                    row.push_str(&format!("    {}\n", orig[0].trim()));
                    return row;
                }
            }
        }
    };
    let dedented = dedent(&joined);
    let all: Vec<Vec<char>> = dedented
        .split('\n')
        .take(n)
        .map(|l| l.chars().collect())
        .collect();
    let dedent_chars = first.len() - all[0].len();
    let start_offset = start.saturating_sub(dedent_chars);
    let end_offset = end.saturating_sub(dedent_chars);
    let last = all.len() - 1;
    let dp_start = display_width(&all[0], start_offset);
    let dp_end = display_width(&all[last], end_offset);
    // The segment's lines.
    let seg_lines: Vec<Vec<char>> = (0..all.len())
        .map(|i| {
            let lo = if i == 0 {
                start_offset.min(all[i].len())
            } else {
                0
            };
            let hi = if i == last {
                end_offset.min(all[i].len())
            } else {
                all[i].len()
            };
            all[i][lo..hi.max(lo)].to_vec()
        })
        .collect();
    let anchors = anchors(&seg_lines, f.site.kind);
    // _should_show_carets: a statement `x = f(...)` / `return name(...)` whose call is
    // the whole instruction shows none.
    let full_call = f.site.kind == Kind::Call && end_offset == all[last].len() && {
        let before: String = all[0][..start_offset.min(all[0].len())].iter().collect();
        let flat: Vec<char> = seg_lines.join(&'\n');
        let func: String = matching_open(&flat, '(', ')')
            .map(|p| flat[..p].iter().collect())
            .unwrap_or_default();
        (before == "return " && is_ident(&func))
            || before
                .strip_suffix(" = ")
                .is_some_and(|t| is_ident(t) && t == t.trim_end())
    };
    let text_of = |l: &[char]| l.iter().collect::<String>();
    let show = !full_call
        && (anchors.is_some()
            || !text_of(&all[0][..start_offset.min(all[0].len())])
                .trim_start()
                .is_empty()
            || !text_of(&all[last][end_offset.min(all[last].len())..])
                .trim_end()
                .is_empty());
    let (l_end, r_start) = match &anchors {
        Some(a) => {
            let le = a.left_end + if a.left_line == 0 { start_offset } else { 0 };
            let rs = a.right_start + if a.right_line == 0 { start_offset } else { 0 };
            (
                display_width(&all[a.left_line.min(last)], le),
                display_width(&all[a.right_line.min(last)], rs),
            )
        }
        None => (0, 0),
    };
    let mut significant = std::collections::BTreeSet::new();
    significant.insert(0usize);
    significant.insert(last);
    if let Some(a) = &anchors {
        for c in [a.left_line, a.right_line] {
            for l in c.saturating_sub(1)..=c + 1 {
                if l <= last {
                    significant.insert(l);
                }
            }
        }
    }
    let mut result: Vec<String> = Vec::new();
    let output_line = |lineno: usize, result: &mut Vec<String>| {
        let line = &all[lineno];
        result.push(format!("{}\n", text_of(line)));
        if !show {
            return;
        }
        let num_spaces = line.iter().take_while(|c| c.is_whitespace()).count();
        let num_carets = if lineno == last {
            dp_end
        } else {
            display_width(line, line.len())
        };
        let carets: Vec<char> = (0..num_carets)
            .map(|col| {
                if col < num_spaces || (lineno == 0 && col < dp_start) {
                    ' '
                } else if let Some(a) = &anchors {
                    let after_left =
                        lineno > a.left_line || (lineno == a.left_line && col >= l_end);
                    let before_right =
                        lineno < a.right_line || (lineno == a.right_line && col < r_start);
                    if after_left && before_right {
                        a.secondary
                    } else {
                        a.primary
                    }
                } else {
                    '^'
                }
            })
            .collect();
        if colorize {
            let line_chars: Vec<char> = result[result.len() - 1].chars().collect();
            let mut cl = String::new();
            let mut cc = String::new();
            let len = line_chars.len().max(carets.len());
            let mut i = 0;
            while i < len {
                let key = carets.get(i).copied();
                let mut j = i;
                while j < len && carets.get(j).copied() == key {
                    j += 1;
                }
                let chars: String = line_chars[i.min(line_chars.len())..j.min(line_chars.len())]
                    .iter()
                    .collect();
                let cs: String = carets[i.min(carets.len())..j.min(carets.len())]
                    .iter()
                    .collect();
                match key {
                    Some('^') => {
                        cl.push_str(&format!("{}{chars}{}", theme.highlight, theme.reset));
                        cc.push_str(&format!("{}{cs}{}", theme.highlight, theme.reset));
                    }
                    Some('~') => {
                        cl.push_str(&format!("{}{chars}{}", theme.range, theme.reset));
                        cc.push_str(&format!("{}{cs}{}", theme.range, theme.reset));
                    }
                    _ => {
                        cl.push_str(&chars);
                        cc.push_str(&cs);
                    }
                }
                i = j;
            }
            let k = result.len() - 1;
            result[k] = cl;
            result.push(format!("{cc}\n"));
        } else {
            result.push(format!("{}\n", carets.iter().collect::<String>()));
        }
    };
    let sig: Vec<usize> = significant.into_iter().collect();
    for (i, &lineno) in sig.iter().enumerate() {
        if i > 0 {
            let diff = lineno - sig[i - 1];
            if diff == 2 {
                output_line(lineno - 1, &mut result);
            } else if diff > 2 {
                result.push(format!("...<{} lines>...\n", diff - 1));
            }
        }
        output_line(lineno, &mut result);
    }
    let body = dedent(&result.concat());
    for l in body.split_inclusive('\n') {
        row.push_str("    ");
        row.push_str(l);
    }
    row
}

#[cfg(test)]
mod tests {
    use super::*;

    fn src(dir: &Path, text: &str) -> String {
        let p = dir.join("m.py");
        std::fs::write(&p, text).unwrap();
        p.to_string_lossy().into_owned()
    }

    #[test]
    fn frames_round_trip_and_render() {
        let dir = std::env::temp_dir().join(format!("pycompat-tb-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = src(
            &dir,
            "    sys.exit(main())\n    s = scan(path)\n    dur = (s[\"last\"] - s[\"first\"]) if x else None\n    ts = parse_ts(rec.get(\"timestamp\", \"\"))\n",
        );
        let e = "TypeError: boom".to_string();
        let e = at(
            e,
            &f,
            "fmt_row",
            Site::find(3, "s[\"last\"] - s[\"first\"]", Kind::BinOp(9)),
        );
        let e = at(e, &f, "scan", Site::find(4, "rec.get", Kind::Plain));
        let e = at(e, &f, "main", Site::find(2, "scan(path)", Kind::Call));
        let e = at(e, &f, "<module>", Site::find(1, "main()", Kind::Call));
        assert!(e.starts_with("TypeError: boom"));
        assert_eq!(message(&e), "TypeError: boom");
        let text = format_exception(&e, false);
        let want = format!(
            "Traceback (most recent call last):
  File \"{f}\", line 1, in <module>
    sys.exit(main())
             ~~~~^^
  File \"{f}\", line 2, in main
    s = scan(path)
  File \"{f}\", line 4, in scan
    ts = parse_ts(rec.get(\"timestamp\", \"\"))
                  ^^^^^^^
  File \"{f}\", line 3, in fmt_row
    dur = (s[\"last\"] - s[\"first\"]) if x else None
           ~~~~~~~~~~^~~~~~~~~~~~
TypeError: boom
"
        );
        assert_eq!(text, want);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn dedent_matches_textwrap() {
        assert_eq!(dedent("  a\n    b\n"), "a\n  b\n");
        assert_eq!(dedent("  a\n \n  b"), "a\n\nb");
    }

    #[test]
    fn multi_line_call_in_stdlib() {
        let f = format!("{STDLIB}/subprocess.py");
        if getline(&f, 1039).trim()
            != "self._execute_child(args, executable, preexec_fn, close_fds,"
        {
            return;
        }
        let e = at(
            "FileNotFoundError: x".into(),
            &f,
            "__init__",
            Site::span(1039, 12, 1047, 65, Kind::Call),
        );
        let want = format!(
            "Traceback (most recent call last):
  File \"{f}\", line 1039, in __init__
    self._execute_child(args, executable, preexec_fn, close_fds,
    ~~~~~~~~~~~~~~~~~~~^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
                        pass_fds, cwd, env,
                        ^^^^^^^^^^^^^^^^^^^
    ...<5 lines>...
                        gid, gids, uid, umask,
                        ^^^^^^^^^^^^^^^^^^^^^^
                        start_new_session, process_group)
                        ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
FileNotFoundError: x
"
        );
        assert_eq!(format_exception(&e, false), want);
    }
}
