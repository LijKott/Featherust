//! The exceptions urllib, http.client, socket and ssl raise, as their class, `str()` and
//! `repr()` text.

use crate::str_repr;

/// A raised Python exception.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PyErr {
    /// Qualified class name as Python reports it in a traceback: `urllib.error.URLError`,
    /// `http.client.BadStatusLine`, `socket.gaierror`, `ssl.SSLError`, or a builtin such as
    /// `TimeoutError` / `ValueError`.
    pub class: String,
    /// `str(exc)`.
    pub msg: String,
    /// `repr(exc)`.
    pub repr: String,
}

impl std::fmt::Display for PyErr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.msg)
    }
}

impl PyErr {
    /// The class name without its module (`URLError`).
    pub fn short_class(&self) -> &str {
        self.class.rsplit('.').next().unwrap_or(&self.class)
    }

    /// `"Class: str"`, the last line of a traceback.
    pub fn line(&self) -> String {
        if self.msg.is_empty() {
            self.class.clone()
        } else {
            format!("{}: {}", self.class, self.msg)
        }
    }

    /// An exception constructed with one string argument: `Class('msg')`.
    pub fn simple(class: &str, msg: &str) -> PyErr {
        let short = class.rsplit('.').next().unwrap_or(class);
        PyErr {
            class: class.to_string(),
            msg: msg.to_string(),
            repr: format!("{short}({})", str_repr(msg)),
        }
    }

    pub fn value_error(msg: &str) -> PyErr {
        PyErr::simple("ValueError", msg)
    }

    /// `OSError(errno, strerror)` with the subclass CPython picks for that errno.
    pub fn os(errno: i32, strerror: &str) -> PyErr {
        let class = crate::oserr::exception_class(errno);
        PyErr {
            class: class.to_string(),
            msg: format!("[Errno {errno}] {strerror}"),
            repr: format!("{class}({errno}, {})", str_repr(strerror)),
        }
    }

    /// An `std::io::Error` from a socket call, as CPython raises it.
    pub fn from_io(e: &std::io::Error) -> PyErr {
        if let Some(inner) = e
            .get_ref()
            .and_then(|r| r.downcast_ref::<super::tls::IoPyErr>())
        {
            return inner.0.clone();
        }
        if matches!(
            e.kind(),
            std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
        ) {
            return PyErr::simple("TimeoutError", "timed out");
        }
        match e.raw_os_error() {
            Some(code) => PyErr::os(code, &strerror(code)),
            None => PyErr::simple("OSError", &e.to_string()),
        }
    }

    /// `socket.gaierror(code, text)`.
    pub fn gai(code: i32, text: &str) -> PyErr {
        PyErr {
            class: "socket.gaierror".into(),
            msg: format!("[Errno {code}] {text}"),
            repr: format!("gaierror({code}, {})", str_repr(text)),
        }
    }

    /// `urllib.error.URLError(reason)` wrapping an exception.
    pub fn url_error(reason: &PyErr) -> PyErr {
        PyErr {
            class: "urllib.error.URLError".into(),
            msg: format!("<urlopen error {}>", reason.msg),
            repr: format!("URLError({})", reason.repr),
        }
    }

    /// `urllib.error.URLError('text')`.
    pub fn url_error_str(reason: &str) -> PyErr {
        PyErr {
            class: "urllib.error.URLError".into(),
            msg: format!("<urlopen error {reason}>"),
            repr: format!("URLError({})", str_repr(reason)),
        }
    }

    /// `urllib.error.HTTPError(url, code, msg, hdrs, fp)`.
    pub fn http_error(code: i64, msg: &str) -> PyErr {
        PyErr {
            class: "urllib.error.HTTPError".into(),
            msg: format!("HTTP Error {code}: {msg}"),
            repr: format!("<HTTPError {code}: {}>", str_repr(msg)),
        }
    }

    /// `UnicodeEncodeError(encoding, object, start, end, reason)`.
    pub fn encode_error(
        encoding: &str,
        object: &str,
        start: usize,
        end: usize,
        reason: &str,
    ) -> PyErr {
        let what = if end - start == 1 {
            let c = crate::pystr::code_points(object).nth(start).unwrap_or(0x3f);
            format!("character {} in position {start}", char_escape(c))
        } else {
            format!("characters in position {start}-{}", end - 1)
        };
        PyErr {
            class: "UnicodeEncodeError".into(),
            msg: format!("{} codec can't encode {what}: {reason}", str_repr(encoding)),
            repr: format!(
                "UnicodeEncodeError({}, {}, {start}, {end}, {})",
                str_repr(encoding),
                str_repr(object),
                str_repr(reason)
            ),
        }
    }

    /// `http.client.IncompleteRead(partial, expected)`.
    pub fn incomplete_read(got: usize, expected: Option<String>) -> PyErr {
        let text = match expected {
            Some(e) => format!("IncompleteRead({got} bytes read, {e} more expected)"),
            None => format!("IncompleteRead({got} bytes read)"),
        };
        PyErr {
            class: "http.client.IncompleteRead".into(),
            msg: text.clone(),
            repr: text,
        }
    }
}

/// `'\xe9'`-style quoting of one character as UnicodeEncodeError messages show it.
fn char_escape(n: u32) -> String {
    if n < 0x100 {
        format!("'\\x{n:02x}'")
    } else if n < 0x10000 {
        format!("'\\u{n:04x}'")
    } else {
        format!("'\\U{n:08x}'")
    }
}

/// `os.strerror(code)`.
pub fn strerror(code: i32) -> String {
    let full = std::io::Error::from_raw_os_error(code).to_string();
    full.strip_suffix(&format!(" (os error {code})"))
        .unwrap_or(&full)
        .to_string()
}

/// `s.encode(codec)` for a single-byte codec whose range ends at `limit`: the bytes, or
/// the `UnicodeEncodeError` for the first run of characters it cannot hold.
fn encode_upto(s: &str, codec: &str, limit: u32) -> Result<Vec<u8>, PyErr> {
    let cps: Vec<u32> = crate::pystr::code_points(s).collect();
    match cps.iter().position(|&n| n >= limit) {
        Some(start) => {
            let end = start + cps[start..].iter().take_while(|&&n| n >= limit).count();
            Err(PyErr::encode_error(
                codec,
                s,
                start,
                end,
                &format!("ordinal not in range({limit})"),
            ))
        }
        None => Ok(cps.iter().map(|&n| n as u8).collect()),
    }
}

/// `s.encode('ascii')`.
pub fn check_ascii(s: &str) -> Result<(), PyErr> {
    encode_upto(s, "ascii", 128).map(|_| ())
}

/// `s.encode('latin-1')`.
pub fn encode_latin1(s: &str) -> Result<Vec<u8>, PyErr> {
    encode_upto(s, "latin-1", 256)
}

/// `bytes.decode('latin-1')`.
pub fn decode_latin1(b: &[u8]) -> String {
    b.iter().map(|&x| char::from(x)).collect()
}

/// `repr(bytes)`.
pub fn bytes_repr(b: &[u8]) -> String {
    let quote = if b.contains(&b'\'') && !b.contains(&b'"') {
        '"'
    } else {
        '\''
    };
    let mut out = format!("b{quote}");
    for &x in b {
        match x {
            b'\\' => out.push_str("\\\\"),
            b'\t' => out.push_str("\\t"),
            b'\n' => out.push_str("\\n"),
            b'\r' => out.push_str("\\r"),
            x if x == quote as u8 => {
                out.push('\\');
                out.push(quote);
            }
            0x20..=0x7e => out.push(char::from(x)),
            _ => out.push_str(&format!("\\x{x:02x}")),
        }
    }
    out.push(quote);
    out
}
