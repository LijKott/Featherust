//! The Rust port of `weightless/scripts/task.py`.
//!
//! Replace each `unimplemented!` with the port of the source function. Return `Err` where
//! the source throws or raises: the caller gets an error there too. After changing a
//! signature, run `rust-anything refresh` to regenerate the bindings. `rust-anything diff` checks
//! behavior against what the source recorded.

#![forbid(unsafe_code)]

/// Port of `human` (`weightless/scripts/task.py:31`).
pub fn human(n: f64) -> Result<String, String> {
    let _ = &n;
    unimplemented!("port `human` from weightless/scripts/task.py")
}

/// Port of `parse_ts` (`weightless/scripts/task.py:39`).
pub fn parse_ts(value: String) -> Result<Option<serde_json::Value>, String> {
    let _ = &value;
    unimplemented!("port `parse_ts` from weightless/scripts/task.py")
}

/// Port of `scan` (`weightless/scripts/task.py:46`).
pub fn scan(path: String) -> Result<Option<serde_json::Value>, String> {
    let _ = &path;
    unimplemented!("port `scan` from weightless/scripts/task.py")
}

/// Port of `fmt_row` (`weightless/scripts/task.py:88`).
pub fn fmt_row(s: serde_json::Value) -> Result<String, String> {
    let _ = &s;
    unimplemented!("port `fmt_row` from weightless/scripts/task.py")
}
