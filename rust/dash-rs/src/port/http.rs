//! `urllib.request.urlopen(...).read()` as dash.py uses it: a blocking HTTP/1.1 client over
//! `std::net` that picks its proxy from the environment the way urllib does
//! (`getproxies_environment`, `proxy_bypass_environment`), and fails with urllib's exception
//! classes and messages. Errors are `"<python class>: <str(exception)>"`.

//! `urllib.request.urlopen(...).read()` as dash.py uses it, through the shared
//! [`pycompat::urllib`] port of CPython's urllib / http.client. Errors are
//! `"<python class>: <str(exception)>"`; [`exc_repr`] gives `repr()` of one of them.

use std::cell::RefCell;

thread_local! {
    /// `repr()` of the urllib exceptions raised on this thread, by their error string.
    static REPRS: RefCell<Vec<(String, String)>> = const { RefCell::new(Vec::new()) };
}

fn raise(e: pycompat::urllib::PyErr) -> String {
    let line = format!("{}: {}", e.class, e.msg);
    REPRS.with(|r| {
        let mut r = r.borrow_mut();
        if !r.iter().any(|(l, _)| *l == line) {
            r.push((line.clone(), e.repr.clone()));
        }
    });
    line
}

/// `repr(exc)` of an error string returned by [`urlopen`], if it came from there.
pub fn exc_repr(e: &str) -> Option<String> {
    REPRS.with(|r| {
        r.borrow()
            .iter()
            .find(|(l, _)| l == e)
            .map(|(_, v)| v.clone())
    })
}

/// `[Errno N] text` for an OS error, as Python prints an `OSError`.
pub fn errno_text(e: &std::io::Error) -> String {
    match e.raw_os_error() {
        Some(code) => {
            let full = std::io::Error::from_raw_os_error(code).to_string();
            let text = full
                .strip_suffix(&format!(" (os error {code})"))
                .unwrap_or(&full)
                .to_string();
            format!("[Errno {code}] {text}")
        }
        None => e.to_string(),
    }
}

/// `str(OSError)` for a failure on one file: `[Errno N] text: 'path'`.
pub fn os_error(e: &std::io::Error, path: &str) -> String {
    let class = match e.kind() {
        std::io::ErrorKind::NotFound => "FileNotFoundError",
        std::io::ErrorKind::PermissionDenied => "PermissionError",
        std::io::ErrorKind::AlreadyExists => "FileExistsError",
        std::io::ErrorKind::IsADirectory => "IsADirectoryError",
        std::io::ErrorKind::NotADirectory => "NotADirectoryError",
        _ => "OSError",
    };
    format!("{class}: {}: {}", errno_text(e), pycompat::str_repr(path))
}

/// `urlopen(url, timeout=timeout).read()`, or for `data = (body, content type)`
/// `urlopen(Request(url, data=body, headers={"Content-Type": ctype}), timeout).read()`.
pub fn urlopen(url: &str, data: Option<(&[u8], &str)>, timeout: f64) -> Result<Vec<u8>, String> {
    let r = match data {
        Some((body, ctype)) => {
            pycompat::urllib::urlopen_request(url, Some(body), &[("Content-Type", ctype)], timeout)
        }
        None => pycompat::urllib::urlopen(url, timeout),
    };
    r.map_err(raise)
}

/// `bytes.decode()` (UTF-8, strict) with Python's `UnicodeDecodeError` text.
pub fn decode_utf8(body: Vec<u8>) -> Result<String, String> {
    match String::from_utf8(body) {
        Ok(s) => Ok(s),
        Err(e) => {
            let bytes = e.as_bytes();
            let err = e.utf8_error();
            let pos = err.valid_up_to();
            let b = bytes[pos];
            let msg = match err.error_len() {
                Some(_) => {
                    let lead = matches!(b, 0xC2..=0xF4);
                    format!(
                        "can't decode byte 0x{b:02x} in position {pos}: {}",
                        if lead {
                            "invalid continuation byte"
                        } else {
                            "invalid start byte"
                        }
                    )
                }
                None if bytes.len() - pos == 1 => {
                    format!("can't decode byte 0x{b:02x} in position {pos}: unexpected end of data")
                }
                None => format!(
                    "can't decode bytes in position {pos}-{}: unexpected end of data",
                    bytes.len() - 1
                ),
            };
            Err(format!("UnicodeDecodeError: 'utf-8' codec {msg}"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf8_errors_read_like_python() {
        let Err(e) = decode_utf8(vec![b'a', 0xff]) else {
            panic!("must fail")
        };
        assert_eq!(
            e,
            "UnicodeDecodeError: 'utf-8' codec can't decode byte 0xff in position 1: invalid start byte"
        );
    }
}
