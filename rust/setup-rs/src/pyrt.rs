//! The bits of the CPython runtime setup.py leans on: `print` with Python's
//! stdout buffering, `input()`, `subprocess`, `str` whitespace and line rules,
//! `os.path` helpers, exceptions with their `str()` text.

use std::io::{IsTerminal, Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

// ---------------------------------------------------------------- exceptions

/// A Python exception on its way up. `frames` are traceback entries added by
/// the functions it passes through (innermost first), for the few crash paths a
/// command can reach; `Exit` is `SystemExit(code)`.
#[derive(Debug, Clone)]
pub enum PyExc {
    Exit(i32),
    Error {
        kind: &'static str,
        msg: String,
        frames: Vec<String>,
    },
}

impl PyExc {
    pub fn new(kind: &'static str, msg: impl Into<String>) -> Self {
        PyExc::Error {
            kind,
            msg: msg.into(),
            frames: Vec::new(),
        }
    }
    pub fn key_error(key: &str) -> Self {
        PyExc::new("KeyError", pycompat::str_repr(key))
    }
    pub fn value_error(msg: impl Into<String>) -> Self {
        PyExc::new("ValueError", msg)
    }
    /// `str(exc)`
    pub fn text(&self) -> String {
        match self {
            PyExc::Exit(c) => c.to_string(),
            PyExc::Error { msg, .. } => msg.clone(),
        }
    }
    pub fn kind(&self) -> &'static str {
        match self {
            PyExc::Exit(_) => "SystemExit",
            PyExc::Error { kind, .. } => kind,
        }
    }
    /// Is this one of the classes `except (OSError, RuntimeError)` catches?
    pub fn is_oserror(&self) -> bool {
        matches!(
            self.kind(),
            "OSError"
                | "FileNotFoundError"
                | "PermissionError"
                | "IsADirectoryError"
                | "NotADirectoryError"
                | "TimeoutError"
                | "ConnectionRefusedError"
                | "FileExistsError"
        )
    }
    pub fn is_exception(&self) -> bool {
        !matches!(self, PyExc::Exit(_))
    }
    /// Add the frame of a function the exception passes through.
    pub fn frame(mut self, f: impl Into<String>) -> Self {
        if let PyExc::Error { frames, .. } = &mut self {
            frames.push(f.into());
        }
        self
    }
    /// What the interpreter prints for an uncaught exception.
    pub fn traceback(&self) -> String {
        match self {
            PyExc::Exit(_) => String::new(),
            PyExc::Error { kind, msg, frames } => {
                let mut s = String::from("Traceback (most recent call last):\n");
                for f in frames.iter().rev() {
                    s.push_str(f);
                }
                if msg.is_empty() {
                    s.push_str(&format!("{kind}\n"));
                } else {
                    s.push_str(&format!("{kind}: {msg}\n"));
                }
                s
            }
        }
    }
}

pub type PyResult<T> = Result<T, PyExc>;

/// `OSError` from a failed system call on `filename`, as Python words it:
/// `[Errno 2] No such file or directory: 'x'`.
pub fn os_error(e: &std::io::Error, filename: Option<&str>) -> PyExc {
    let (code, text) = errno_text(e);
    let kind = match code {
        2 => "FileNotFoundError",
        13 | 1 => "PermissionError",
        21 => "IsADirectoryError",
        20 => "NotADirectoryError",
        17 => "FileExistsError",
        110 => "TimeoutError",
        111 => "ConnectionRefusedError",
        _ => "OSError",
    };
    let msg = match (code, filename) {
        (0, _) => text,
        (_, Some(f)) => format!("[Errno {code}] {text}: {}", pycompat::str_repr(f)),
        (_, None) => format!("[Errno {code}] {text}"),
    };
    PyExc::new(kind, msg)
}

/// (errno, strerror) of an io::Error; errno 0 when it carries no OS code.
pub fn errno_text(e: &std::io::Error) -> (i32, String) {
    match e.raw_os_error() {
        Some(code) => {
            let full = e.to_string();
            let suffix = format!(" (os error {code})");
            (
                code,
                full.strip_suffix(&suffix).unwrap_or(&full).to_string(),
            )
        }
        None => (0, e.to_string()),
    }
}

// ---------------------------------------------------------------- stdout

struct Out {
    buf: Vec<u8>,
    tty: Option<bool>,
}

static OUT: Mutex<Out> = Mutex::new(Out {
    buf: Vec::new(),
    tty: None,
});

/// Python's sys.stdout: line buffered on a terminal, else an 8 KiB block buffer
/// that the interpreter flushes at exit (children write around it).
pub fn write_out(s: &str) {
    let mut o = OUT.lock().unwrap_or_else(|p| p.into_inner());
    let tty = *o.tty.get_or_insert_with(|| std::io::stdout().is_terminal());
    o.buf.extend_from_slice(s.as_bytes());
    if (tty && s.contains('\n')) || o.buf.len() >= 8192 {
        let data = std::mem::take(&mut o.buf);
        let mut so = std::io::stdout().lock();
        let _ = so.write_all(&data);
        let _ = so.flush();
    }
}

pub fn flush_out() {
    let mut o = OUT.lock().unwrap_or_else(|p| p.into_inner());
    let data = std::mem::take(&mut o.buf);
    let mut so = std::io::stdout().lock();
    let _ = so.write_all(&data);
    let _ = so.flush();
}

/// Drop what is buffered (os.exec* replaces the process without flushing).
pub fn discard_out() {
    let mut o = OUT.lock().unwrap_or_else(|p| p.into_inner());
    o.buf.clear();
}

/// `print(msg)`
pub fn print(msg: &str) {
    write_out(&format!("{msg}\n"));
}

/// `print(msg, file=sys.stderr)`
pub fn eprint(msg: &str) {
    let mut e = std::io::stderr().lock();
    let _ = e.write_all(format!("{msg}\n").as_bytes());
    let _ = e.flush();
}

pub fn stdout_isatty() -> bool {
    let mut o = OUT.lock().unwrap_or_else(|p| p.into_inner());
    *o.tty.get_or_insert_with(|| std::io::stdout().is_terminal())
}

pub fn stdin_isatty() -> bool {
    std::io::stdin().is_terminal()
}

/// `input(prompt)` on non-readline streams: write the prompt, flush stdout, read
/// one line. `None` is EOFError.
pub fn input(prompt: &str) -> Option<String> {
    write_out(prompt);
    flush_out();
    let mut line = Vec::new();
    let stdin = std::io::stdin();
    let mut lock = stdin.lock();
    let mut byte = [0u8; 1];
    loop {
        match lock.read(&mut byte) {
            Ok(0) => break,
            Ok(_) => {
                if byte[0] == b'\n' {
                    return Some(String::from_utf8_lossy(&line).into_owned());
                }
                line.push(byte[0]);
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
    if line.is_empty() {
        None
    } else {
        Some(String::from_utf8_lossy(&line).into_owned())
    }
}

// ---------------------------------------------------------------- str rules

/// `str.isspace()` for one character.
pub fn is_space(c: char) -> bool {
    c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
}

/// `str.strip()`
pub fn strip(s: &str) -> &str {
    s.trim_matches(is_space)
}

/// `str.lstrip()`
pub fn lstrip(s: &str) -> &str {
    s.trim_start_matches(is_space)
}

/// `str.split()` (no separator)
pub fn split_ws(s: &str) -> Vec<&str> {
    s.split(is_space).filter(|w| !w.is_empty()).collect()
}

fn is_line_break(c: char) -> bool {
    matches!(
        c,
        '\n' | '\r'
            | '\u{0b}'
            | '\u{0c}'
            | '\u{1c}'
            | '\u{1d}'
            | '\u{1e}'
            | '\u{85}'
            | '\u{2028}'
            | '\u{2029}'
    )
}

/// `str.splitlines(keepends)`
pub fn splitlines(s: &str, keepends: bool) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut it = s.char_indices().peekable();
    while let Some((i, c)) = it.next() {
        if is_line_break(c) {
            let mut end = i + c.len_utf8();
            if c == '\r'
                && let Some(&(j, '\n')) = it.peek()
            {
                end = j + 1;
                it.next();
            }
            out.push(if keepends {
                &s[start..end]
            } else {
                &s[start..i]
            });
            start = end;
        }
    }
    if start < s.len() {
        out.push(&s[start..]);
    }
    out
}

/// `len(s)` in code points.
pub fn clen(s: &str) -> usize {
    s.chars().count()
}

/// `s[:n]` in code points.
pub fn cprefix(s: &str, n: usize) -> &str {
    match s.char_indices().nth(n) {
        Some((i, _)) => &s[..i],
        None => s,
    }
}

/// `s[-n:]` in code points.
pub fn csuffix(s: &str, n: usize) -> &str {
    let len = clen(s);
    if n >= len {
        return s;
    }
    match s.char_indices().nth(len - n) {
        Some((i, _)) => &s[i..],
        None => "",
    }
}

/// `s.ljust(width)`
pub fn ljust(s: &str, width: usize) -> String {
    let n = clen(s);
    if n >= width {
        s.to_string()
    } else {
        format!("{s}{}", " ".repeat(width - n))
    }
}

/// `str.isdigit()` for the ASCII digits the prompts take.
pub fn isdigit(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_digit())
}

/// Universal newlines, as `text=True` pipes decode child output.
pub fn universal_newlines(b: &[u8]) -> String {
    String::from_utf8_lossy(b)
        .replace("\r\n", "\n")
        .replace('\r', "\n")
}

// ---------------------------------------------------------------- os.path

/// `os.path.join(a, b)`
pub fn join(a: &str, b: &str) -> String {
    if b.starts_with('/') || a.is_empty() {
        b.to_string()
    } else if a.ends_with('/') {
        format!("{a}{b}")
    } else {
        format!("{a}/{b}")
    }
}

/// `os.path.dirname(p)`
pub fn dirname(p: &str) -> String {
    let i = p.rfind('/').map(|i| i + 1).unwrap_or(0);
    let head = &p[..i];
    if !head.is_empty() && head.chars().any(|c| c != '/') {
        head.trim_end_matches('/').to_string()
    } else {
        head.to_string()
    }
}

/// `os.path.basename(p)`
pub fn basename(p: &str) -> String {
    let i = p.rfind('/').map(|i| i + 1).unwrap_or(0);
    p[i..].to_string()
}

/// `os.path.normpath(p)` (posix)
pub fn normpath(p: &str) -> String {
    if p.is_empty() {
        return ".".into();
    }
    let initial = if p.starts_with("//") && !p.starts_with("///") {
        2
    } else if p.starts_with('/') {
        1
    } else {
        0
    };
    let mut comps: Vec<&str> = Vec::new();
    for c in p.split('/') {
        if c.is_empty() || c == "." {
            continue;
        }
        if c != ".." || (initial == 0 && comps.is_empty()) || comps.last() == Some(&"..") {
            comps.push(c);
        } else if !comps.is_empty() {
            comps.pop();
        }
    }
    let s = format!("{}{}", "/".repeat(initial), comps.join("/"));
    if s.is_empty() { ".".into() } else { s }
}

/// `os.path.abspath(p)`
pub fn abspath(p: &str) -> String {
    if p.starts_with('/') {
        return normpath(p);
    }
    let cwd = std::env::current_dir()
        .map(|c| c.to_string_lossy().into_owned())
        .unwrap_or_default();
    normpath(&join(&cwd, p))
}

pub fn isabs(p: &str) -> bool {
    p.starts_with('/')
}

/// `os.path.exists(p)` (follows links; errors count as missing)
pub fn exists(p: &str) -> bool {
    std::fs::metadata(p).is_ok()
}

/// `os.path.expanduser("~/...")`
pub fn expanduser(path: &str) -> String {
    let Some(rest) = path.strip_prefix('~') else {
        return path.to_string();
    };
    if !(rest.is_empty() || rest.starts_with('/')) {
        return path.to_string();
    }
    let home = match std::env::var_os("HOME") {
        Some(h) => h.to_string_lossy().into_owned(),
        None => match std::env::home_dir() {
            Some(h) => h.to_string_lossy().into_owned(),
            None => return path.to_string(),
        },
    };
    let s = format!("{}{rest}", home.trim_end_matches('/'));
    if s.is_empty() { "/".into() } else { s }
}

/// `open(p).read()` in text mode (universal newlines).
pub fn read_text(p: &str) -> PyResult<String> {
    match std::fs::read(p) {
        Ok(b) => match String::from_utf8(b) {
            Ok(s) => Ok(s.replace("\r\n", "\n").replace('\r', "\n")),
            Err(_) => Err(PyExc::new(
                "UnicodeDecodeError",
                "'utf-8' codec can't decode bytes",
            )),
        },
        Err(e) => Err(os_error(&e, Some(p))),
    }
}

/// `open(p, "w").write(text)`
pub fn write_text(p: &str, text: &str) -> PyResult<()> {
    std::fs::write(p, text).map_err(|e| os_error(&e, Some(p)))
}

/// `os.makedirs(p, exist_ok=True)`
pub fn makedirs(p: &str) -> PyResult<()> {
    if p.is_empty() {
        return Err(os_error(&std::io::Error::from_raw_os_error(2), Some(p)));
    }
    std::fs::create_dir_all(p).map_err(|e| os_error(&e, Some(p)))
}

/// `shutil.copy(src, dst)`
pub fn copy(src: &str, dst: &str) -> PyResult<()> {
    std::fs::copy(src, dst)
        .map(|_| ())
        .map_err(|e| os_error(&e, Some(src)))
}

/// `shutil.which(name)`
pub fn which(name: &str) -> Option<String> {
    let path = std::env::var("PATH").unwrap_or_else(|_| "/bin:/usr/bin".into());
    for dir in path.split(':') {
        let cand = join(dir, name);
        if let Ok(m) = std::fs::metadata(&cand)
            && m.is_file()
            && rustix::fs::access(Path::new(&cand), rustix::fs::Access::EXEC_OK).is_ok()
        {
            return Some(cand);
        }
    }
    None
}

pub fn env(name: &str) -> Option<String> {
    std::env::var_os(name).map(|v| v.to_string_lossy().into_owned())
}

pub fn env_or(name: &str, default: &str) -> String {
    env(name).unwrap_or_else(|| default.to_string())
}

// ---------------------------------------------------------------- subprocess

fn command(argv: &[String]) -> Command {
    let mut c = Command::new(&argv[0]);
    c.args(&argv[1..]);
    c
}

fn spawn_error(e: &std::io::Error, argv: &[String]) -> PyExc {
    os_error(e, Some(&argv[0]))
}

fn returncode(st: std::process::ExitStatus) -> i32 {
    use std::os::unix::process::ExitStatusExt;
    match st.code() {
        Some(c) => c,
        None => -st.signal().unwrap_or(0),
    }
}

/// `subprocess.call(argv)`
pub fn call(argv: &[String]) -> PyResult<i32> {
    let st = command(argv).status().map_err(|e| spawn_error(&e, argv))?;
    Ok(returncode(st))
}

/// `subprocess.run(argv, input=..., text=True).returncode`
pub fn run_input(argv: &[String], input: Option<&str>) -> PyResult<i32> {
    let mut c = command(argv);
    if input.is_some() {
        c.stdin(Stdio::piped());
    }
    let mut child = c.spawn().map_err(|e| spawn_error(&e, argv))?;
    if let Some(data) = input
        && let Some(mut si) = child.stdin.take()
    {
        let _ = si.write_all(data.as_bytes());
        drop(si);
    }
    let st = child.wait().map_err(|e| spawn_error(&e, argv))?;
    Ok(returncode(st))
}

pub struct Completed {
    pub returncode: i32,
    pub stdout: String,
    pub stderr: String,
}

/// `subprocess.run(argv, capture_output=True, text=True[, env=..., timeout=...])`.
/// `Ok(None)` is TimeoutExpired (the child is killed).
pub fn run_capture(
    argv: &[String],
    envs: Option<&[(String, String)]>,
    timeout: Option<Duration>,
) -> PyResult<Option<Completed>> {
    let mut c = command(argv);
    c.stdin(Stdio::inherit())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(vars) = envs {
        for (k, v) in vars {
            c.env(k, v);
        }
    }
    let mut child = c.spawn().map_err(|e| spawn_error(&e, argv))?;
    let mut so = child.stdout.take();
    let mut se = child.stderr.take();
    let t_out = std::thread::spawn(move || {
        let mut b = Vec::new();
        if let Some(s) = so.as_mut() {
            let _ = s.read_to_end(&mut b);
        }
        b
    });
    let t_err = std::thread::spawn(move || {
        let mut b = Vec::new();
        if let Some(s) = se.as_mut() {
            let _ = s.read_to_end(&mut b);
        }
        b
    });
    let status = match timeout {
        None => child.wait().map_err(|e| spawn_error(&e, argv))?,
        Some(t) => {
            let start = Instant::now();
            loop {
                if let Some(st) = child.try_wait().map_err(|e| spawn_error(&e, argv))? {
                    break st;
                }
                if start.elapsed() >= t {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = t_out.join();
                    let _ = t_err.join();
                    return Ok(None);
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    };
    let out = t_out.join().unwrap_or_default();
    let err = t_err.join().unwrap_or_default();
    Ok(Some(Completed {
        returncode: returncode(status),
        stdout: universal_newlines(&out),
        stderr: universal_newlines(&err),
    }))
}

/// `subprocess.run(argv, capture_output=True, text=True)`
pub fn run(argv: &[String]) -> PyResult<Completed> {
    match run_capture(argv, None, None)? {
        Some(c) => Ok(c),
        None => Err(PyExc::new("TimeoutExpired", "")),
    }
}

/// `s(...)` builds an argv from string slices.
pub fn sv(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| s.to_string()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splitlines_like_python() {
        assert_eq!(splitlines("a\r\nb\rc\n", false), vec!["a", "b", "c"]);
        assert_eq!(splitlines("a\nb", true), vec!["a\n", "b"]);
        assert_eq!(splitlines("", false), Vec::<&str>::new());
        assert_eq!(splitlines("x\x1cy", false), vec!["x", "y"]);
    }

    #[test]
    fn paths_like_posixpath() {
        assert_eq!(dirname("lanes/qwen/.env.qwen"), "lanes/qwen");
        assert_eq!(dirname("files/x.py"), "files");
        assert_eq!(dirname("x.py"), "");
        assert_eq!(dirname("/x"), "/");
        assert_eq!(basename("/a/b.gguf"), "b.gguf");
        assert_eq!(normpath("/a/./b/../c/"), "/a/c");
        assert_eq!(normpath("a/../../b"), "../b");
        assert_eq!(join("/r", "/abs"), "/abs");
    }

    #[test]
    fn strip_uses_python_whitespace() {
        assert_eq!(strip("\u{1c} x \u{85}"), "x");
        assert_eq!(split_ws(" a\tb  c\n"), vec!["a", "b", "c"]);
        assert_eq!(csuffix("abcdef", 3), "def");
        assert_eq!(cprefix("ab…cd", 3), "ab…");
    }
}
