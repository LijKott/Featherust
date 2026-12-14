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
                | "shutil.SameFileError"
                | "shutil.SpecialFileError"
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
    let kind = pycompat::oserr::exception_class(code);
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
/// `str.isdigit()`: every char has Numeric_Type Decimal or Digit (Unicode 16, as
/// CPython 3.14), e.g. '١' and '²' are digits.
pub fn isdigit(s: &str) -> bool {
    !s.is_empty()
        && s.chars().all(|c| {
            decimal_value(c).is_some()
                || DIGIT_ONLY
                    .iter()
                    .any(|&(a, b)| (a..=b).contains(&(c as u32)))
        })
}

/// The value of a decimal digit (Numeric_Type=Decimal), as `int()` reads it.
pub fn decimal_value(c: char) -> Option<u32> {
    let u = c as u32;
    let i = DECIMAL_ZEROS.partition_point(|&z| z <= u);
    let zero = *DECIMAL_ZEROS.get(i.checked_sub(1)?)?;
    (u - zero < 10).then_some(u - zero)
}

/// `int(s)` for a string that `str.isdigit()` accepted: `Ok(None)` when the value
/// is beyond `u128` (only compared against small bounds), `Err` with Python's
/// ValueError text otherwise.
pub fn int_of_digits(s: &str) -> PyResult<Option<u128>> {
    let t = strip(s);
    let mut v: Option<u128> = Some(0);
    let mut n = 0usize;
    for c in t.chars() {
        let Some(d) = decimal_value(c) else {
            return Err(PyExc::value_error(format!(
                "invalid literal for int() with base 10: {}",
                pycompat::str_repr(s)
            )));
        };
        n += 1;
        v = v
            .and_then(|x| x.checked_mul(10))
            .and_then(|x| x.checked_add(u128::from(d)));
    }
    if n == 0 {
        return Err(PyExc::value_error(format!(
            "invalid literal for int() with base 10: {}",
            pycompat::str_repr(s)
        )));
    }
    if n > 4300 {
        return Err(PyExc::value_error(format!(
            "Exceeds the limit (4300 digits) for integer string conversion: value has {n} digits; use sys.set_int_max_str_digits() to increase the limit"
        )));
    }
    Ok(v)
}

/// First code point of every run of ten decimal digits (Unicode 16).
const DECIMAL_ZEROS: [u32; 76] = [
    0x30, 0x660, 0x6F0, 0x7C0, 0x966, 0x9E6, 0xA66, 0xAE6, 0xB66, 0xBE6, 0xC66, 0xCE6, 0xD66,
    0xDE6, 0xE50, 0xED0, 0xF20, 0x1040, 0x1090, 0x17E0, 0x1810, 0x1946, 0x19D0, 0x1A80, 0x1A90,
    0x1B50, 0x1BB0, 0x1C40, 0x1C50, 0xA620, 0xA8D0, 0xA900, 0xA9D0, 0xA9F0, 0xAA50, 0xABF0, 0xFF10,
    0x104A0, 0x10D30, 0x10D40, 0x11066, 0x110F0, 0x11136, 0x111D0, 0x112F0, 0x11450, 0x114D0,
    0x11650, 0x116C0, 0x116D0, 0x116DA, 0x11730, 0x118E0, 0x11950, 0x11BF0, 0x11C50, 0x11D50,
    0x11DA0, 0x11F50, 0x16130, 0x16A60, 0x16AC0, 0x16B50, 0x16D70, 0x1CCF0, 0x1D7CE, 0x1D7D8,
    0x1D7E2, 0x1D7EC, 0x1D7F6, 0x1E140, 0x1E2F0, 0x1E4F0, 0x1E5F1, 0x1E950, 0x1FBF0,
];

/// Ranges of Numeric_Type=Digit code points (isdigit but not isdecimal).
const DIGIT_ONLY: [(u32, u32); 20] = [
    (0xB2, 0xB3),
    (0xB9, 0xB9),
    (0x1369, 0x1371),
    (0x19DA, 0x19DA),
    (0x2070, 0x2070),
    (0x2074, 0x2079),
    (0x2080, 0x2089),
    (0x2460, 0x2468),
    (0x2474, 0x247C),
    (0x2488, 0x2490),
    (0x24EA, 0x24EA),
    (0x24F5, 0x24FD),
    (0x24FF, 0x24FF),
    (0x2776, 0x277E),
    (0x2780, 0x2788),
    (0x278A, 0x2792),
    (0x10A40, 0x10A43),
    (0x10E60, 0x10E68),
    (0x11052, 0x1105A),
    (0x1F100, 0x1F10A),
];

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

/// `bytes.decode("utf-8")` (strict) with the exact `UnicodeDecodeError` text.
pub fn decode_utf8(bytes: Vec<u8>) -> PyResult<String> {
    String::from_utf8(bytes).map_err(|e| {
        let err = e.utf8_error();
        PyExc::new("UnicodeDecodeError", utf8_error_text(e.as_bytes(), &err))
    })
}

/// `str(UnicodeDecodeError)` of the UTF-8 codec for `err` in `bytes`.
pub fn utf8_error_text(bytes: &[u8], err: &std::str::Utf8Error) -> String {
    let pos = err.valid_up_to();
    let b = bytes[pos];
    let (end, reason) = match err.error_len() {
        Some(n) if matches!(b, 0xC2..=0xF4) => (pos + n, "invalid continuation byte"),
        Some(n) => (pos + n, "invalid start byte"),
        None => (bytes.len(), "unexpected end of data"),
    };
    if end - pos == 1 {
        format!("'utf-8' codec can't decode byte 0x{b:02x} in position {pos}: {reason}")
    } else {
        format!(
            "'utf-8' codec can't decode bytes in position {pos}-{}: {reason}",
            end - 1
        )
    }
}

/// The frame `f.read()` adds when the text decoder fails.
pub const CODECS_FRAME: &str = "  File \"<frozen codecs>\", line 325, in decode\n";

/// `open(p).read()` in text mode (universal newlines). A decode failure carries
/// the `<frozen codecs>` frame Python prints for it.
pub fn read_text(p: &str) -> PyResult<String> {
    match std::fs::read(p) {
        Ok(b) => match decode_utf8(b) {
            Ok(s) => Ok(s.replace("\r\n", "\n").replace('\r', "\n")),
            Err(e) => Err(e.frame(CODECS_FRAME)),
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

/// `shutil.copy(src, dst)`: a directory destination receives `basename(src)`;
/// `SameFileError`, named-pipe refusal, and errors that name the file that
/// failed (source on open, destination on create/write/chmod).
pub fn copy(src: &str, dst: &str) -> PyResult<()> {
    use std::os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt};
    let mut dst = dst.to_string();
    if std::fs::metadata(&dst).is_ok_and(|m| m.is_dir()) {
        dst = join(&dst, &basename(src));
    }
    // _samefile: os.path.samefile, OSError counts as "not the same".
    if let (Ok(a), Ok(b)) = (std::fs::metadata(src), std::fs::metadata(&dst))
        && a.dev() == b.dev()
        && a.ino() == b.ino()
    {
        return Err(PyExc::new(
            "shutil.SameFileError",
            format!(
                "{} and {} are the same file",
                pycompat::str_repr(src),
                pycompat::str_repr(&dst)
            ),
        ));
    }
    for f in [src, dst.as_str()] {
        if std::fs::metadata(f).is_ok_and(|m| m.file_type().is_fifo()) {
            return Err(PyExc::new(
                "shutil.SpecialFileError",
                format!("`{f}` is a named pipe"),
            ));
        }
    }
    let mut fsrc = std::fs::File::open(src).map_err(|e| os_error(&e, Some(src)))?;
    let mut fdst = match std::fs::File::create(&dst) {
        Ok(f) => f,
        Err(e) if e.raw_os_error() == Some(21) && !exists(&dst) => {
            return Err(PyExc::new(
                "FileNotFoundError",
                format!("Directory does not exist: {dst}"),
            ));
        }
        Err(e) => return Err(os_error(&e, Some(&dst))),
    };
    let mut buf = Vec::new();
    fsrc.read_to_end(&mut buf)
        .map_err(|e| os_error(&e, Some(src)))?;
    fdst.write_all(&buf).map_err(|e| os_error(&e, Some(&dst)))?;
    drop(fdst);
    let mode = std::fs::metadata(src)
        .map_err(|e| os_error(&e, Some(src)))?
        .permissions()
        .mode()
        & 0o7777;
    std::fs::set_permissions(&dst, std::fs::Permissions::from_mode(mode))
        .map_err(|e| os_error(&e, Some(&dst)))
}

/// `shutil.which(name)`: a name with a directory is checked as given; PATH unset
/// falls back to `confstr("CS_PATH")`, an empty PATH finds nothing, an empty
/// entry means the current directory; a hit exists, is executable and is not a
/// directory.
pub fn which(name: &str) -> Option<String> {
    let check = |cand: &str| {
        std::fs::metadata(cand).is_ok_and(|m| !m.is_dir())
            && rustix::fs::access(Path::new(cand), rustix::fs::Access::EXEC_OK).is_ok()
    };
    let dir = dirname(name);
    let base = basename(name);
    let dirs: Vec<String> = if !dir.is_empty() {
        vec![dir]
    } else {
        let path = match std::env::var_os("PATH") {
            Some(p) => p.to_string_lossy().into_owned(),
            None => CS_PATH.to_string(),
        };
        if path.is_empty() {
            return None;
        }
        path.split(':').map(str::to_string).collect()
    };
    let mut seen: Vec<&str> = Vec::new();
    for d in &dirs {
        if seen.contains(&d.as_str()) {
            continue;
        }
        seen.push(d);
        let cand = join(d, &base);
        if check(&cand) {
            return Some(cand);
        }
    }
    None
}

/// `os.confstr("CS_PATH")`.
#[cfg(target_os = "macos")]
const CS_PATH: &str = "/usr/bin:/bin:/usr/sbin:/sbin";
#[cfg(not(target_os = "macos"))]
const CS_PATH: &str = "/bin:/usr/bin";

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

/// The stdlib file the frames below name (CPython 3.14 as the cases were
/// recorded; the original's traceback prints its interpreter's own path).
pub const SUBPROCESS_PY: &str = "/usr/lib/python3.14/subprocess.py";

/// A failed exec raised from `Popen(...)` inside `subprocess.<api>` (`call` or
/// `run`), with the frames CPython 3.14 prints for it.
fn popen_error(e: &std::io::Error, argv: &[String], api: &str) -> PyExc {
    let (line, var) = if api == "call" {
        (396, "p")
    } else {
        (555, "process")
    };
    spawn_error(e, argv)
        .frame(format!(
            "  File \"{SUBPROCESS_PY}\", line 1990, in _execute_child\n    raise child_exception_type(errno_num, err_msg, err_filename)\n"
        ))
        .frame(format!(
            "  File \"{SUBPROCESS_PY}\", line 1039, in __init__\n    self._execute_child(args, executable, preexec_fn, close_fds,\n    ~~~~~~~~~~~~~~~~~~~^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^\n                        pass_fds, cwd, env,\n                        ^^^^^^^^^^^^^^^^^^^\n    ...<5 lines>...\n                        gid, gids, uid, umask,\n                        ^^^^^^^^^^^^^^^^^^^^^^\n                        start_new_session, process_group)\n                        ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^\n"
        ))
        .frame(format!(
            "  File \"{SUBPROCESS_PY}\", line {line}, in {api}\n    with Popen(*popenargs, **kwargs) as {var}:\n         ~~~~~^^^^^^^^^^^^^^^^^^^^^^\n"
        ))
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
    let st = command(argv)
        .status()
        .map_err(|e| popen_error(&e, argv, "call"))?;
    Ok(returncode(st))
}

/// `subprocess.run(argv, input=..., text=True).returncode`
pub fn run_input(argv: &[String], input: Option<&str>) -> PyResult<i32> {
    let mut c = command(argv);
    if input.is_some() {
        c.stdin(Stdio::piped());
    }
    let mut child = c.spawn().map_err(|e| popen_error(&e, argv, "run"))?;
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
    let mut child = c.spawn().map_err(|e| popen_error(&e, argv, "run"))?;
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
    // text=True: communicate() decodes strictly, stdout before stderr.
    let stdout = text_mode(out, "stdout", 2194)?;
    let stderr = text_mode(err, "stderr", 2198)?;
    Ok(Some(Completed {
        returncode: returncode(status),
        stdout,
        stderr,
    }))
}

/// `Popen._translate_newlines` of one captured stream, raising like
/// `subprocess.run(..., text=True)` does on bytes that are not UTF-8.
fn text_mode(b: Vec<u8>, stream: &str, line: u32) -> PyResult<String> {
    match decode_utf8(b) {
        Ok(s) => Ok(s.replace("\r\n", "\n").replace('\r', "\n")),
        Err(e) => Err(e
            .frame(format!(
                "  File \"{SUBPROCESS_PY}\", line 1099, in _translate_newlines\n    data = data.decode(encoding, errors)\n"
            ))
            .frame(format!(
                "  File \"{SUBPROCESS_PY}\", line {line}, in _communicate\n    {stream} = self._translate_newlines({stream},\n                                      self.{stream}.encoding,\n                                      self.{stream}.errors)\n"
            ))
            .frame(format!(
                "  File \"{SUBPROCESS_PY}\", line 1221, in communicate\n    stdout, stderr = self._communicate(input, endtime, timeout)\n                     ~~~~~~~~~~~~~~~~~^^^^^^^^^^^^^^^^^^^^^^^^^\n"
            ))
            .frame(format!(
                "  File \"{SUBPROCESS_PY}\", line 557, in run\n    stdout, stderr = process.communicate(input, timeout=timeout)\n                     ~~~~~~~~~~~~~~~~~~~^^^^^^^^^^^^^^^^^^^^^^^^\n"
            ))),
    }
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
    fn utf8_errors_read_like_python() {
        // Expected texts: str(UnicodeDecodeError) from CPython 3.14.
        let cases: [(&[u8], &str); 8] = [
            (
                b"a\xff",
                "can't decode byte 0xff in position 1: invalid start byte",
            ),
            (
                b"\xe2\x82",
                "can't decode bytes in position 0-1: unexpected end of data",
            ),
            (
                b"\xe2\x82(",
                "can't decode bytes in position 0-1: invalid continuation byte",
            ),
            (
                b"\xed\xa0\x80",
                "can't decode byte 0xed in position 0: invalid continuation byte",
            ),
            (
                b"ab\xc0\xaf",
                "can't decode byte 0xc0 in position 2: invalid start byte",
            ),
            (
                b"\xf4\x90\x80\x80",
                "can't decode byte 0xf4 in position 0: invalid continuation byte",
            ),
            (
                b"\xf0\x9f\x98",
                "can't decode bytes in position 0-2: unexpected end of data",
            ),
            (
                b"x\xe2",
                "can't decode byte 0xe2 in position 1: unexpected end of data",
            ),
        ];
        for (bytes, want) in cases {
            let Err(e) = decode_utf8(bytes.to_vec()) else {
                panic!("{bytes:?} must fail")
            };
            assert_eq!(e.text(), format!("'utf-8' codec {want}"));
        }
    }

    #[test]
    fn digits_like_python() {
        assert!(isdigit("123") && isdigit("١") && isdigit("²") && isdigit("①"));
        assert!(!isdigit("") && !isdigit("1_0") && !isdigit("½") && !isdigit(" 1"));
        assert_eq!(int_of_digits("٤").ok().flatten(), Some(4));
        assert_eq!(int_of_digits("1١").ok().flatten(), Some(11));
        let Err(e) = int_of_digits("²") else {
            panic!("int('²') must fail")
        };
        assert_eq!(e.text(), "invalid literal for int() with base 10: '²'");
        let Err(e) = int_of_digits(&"1".repeat(4400)) else {
            panic!("over the digit limit")
        };
        assert!(e.text().contains("value has 4400 digits"));
        assert_eq!(int_of_digits(&"9".repeat(60)).ok(), Some(None));
    }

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
