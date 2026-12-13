//! OS error numbers as CPython sees them on this platform: the `OSError` subclass an
//! errno maps to (PEP 3151) and `socket.gaierror` codes for getaddrinfo messages.

#[cfg(target_os = "macos")]
mod n {
    pub const EAGAIN: i32 = 35;
    pub const EALREADY: i32 = 37;
    pub const EINPROGRESS: i32 = 36;
    pub const ECONNREFUSED: i32 = 61;
    pub const ECONNRESET: i32 = 54;
    pub const ECONNABORTED: i32 = 53;
    pub const ETIMEDOUT: i32 = 60;
    pub const ESHUTDOWN: i32 = 58;
    pub const ECHILD: i32 = 10;
    pub const ESRCH: i32 = 3;
    pub const EINTR: i32 = 4;
    pub const ENOTCAPABLE: i32 = 93;
    /// getaddrinfo codes (netdb.h) by gai_strerror text.
    pub const GAI: &[(&str, i32)] = &[
        ("Temporary failure in name resolution", 2),
        ("Invalid value for ai_flags", 3),
        ("Non-recoverable failure in name resolution", 4),
        ("ai_family not supported", 5),
        ("Memory allocation failure", 6),
        ("No address associated with nodename", 7),
        ("nodename nor servname provided, or not known", 8),
        ("servname not supported for ai_socktype", 9),
        ("ai_socktype not supported", 10),
        ("System error", 11),
    ];
}

#[cfg(not(target_os = "macos"))]
mod n {
    pub const EAGAIN: i32 = 11;
    pub const EALREADY: i32 = 114;
    pub const EINPROGRESS: i32 = 115;
    pub const ECONNREFUSED: i32 = 111;
    pub const ECONNRESET: i32 = 104;
    pub const ECONNABORTED: i32 = 103;
    pub const ETIMEDOUT: i32 = 110;
    pub const ESHUTDOWN: i32 = 108;
    pub const ECHILD: i32 = 10;
    pub const ESRCH: i32 = 3;
    pub const EINTR: i32 = 4;
    pub const ENOTCAPABLE: i32 = -1000;
    /// glibc getaddrinfo codes by gai_strerror text.
    pub const GAI: &[(&str, i32)] = &[
        ("Bad value for ai_flags", -1),
        ("Name or service not known", -2),
        ("Temporary failure in name resolution", -3),
        ("Non-recoverable failure in name resolution", -4),
        ("No address associated with hostname", -5),
        ("ai_family not supported", -6),
        ("ai_socktype not supported", -7),
        ("Servname not supported for ai_socktype", -8),
        ("Address family for hostname not supported", -9),
        ("Memory allocation failure", -10),
        ("System error", -11),
    ];
}

pub use n::{ECONNREFUSED, ECONNRESET, ETIMEDOUT};

/// The `OSError` subclass CPython raises for `errno` (Objects/exceptions.c).
pub fn exception_class(errno: i32) -> &'static str {
    match errno {
        1 | 13 => "PermissionError",
        2 => "FileNotFoundError",
        17 => "FileExistsError",
        20 => "NotADirectoryError",
        21 => "IsADirectoryError",
        32 => "BrokenPipeError",
        e if e == n::ENOTCAPABLE => "PermissionError",
        e if e == n::EAGAIN || e == n::EALREADY || e == n::EINPROGRESS => "BlockingIOError",
        e if e == n::ESHUTDOWN => "BrokenPipeError",
        e if e == n::ECHILD => "ChildProcessError",
        e if e == n::ESRCH => "ProcessLookupError",
        e if e == n::EINTR => "InterruptedError",
        e if e == n::ECONNREFUSED => "ConnectionRefusedError",
        e if e == n::ECONNRESET => "ConnectionResetError",
        e if e == n::ECONNABORTED => "ConnectionAbortedError",
        e if e == n::ETIMEDOUT => "TimeoutError",
        _ => "OSError",
    }
}

/// The `socket.gaierror` number for a gai_strerror message, as Python prints it
/// (`[Errno N] message`); None when the text is not a getaddrinfo error.
pub fn gai_code(message: &str) -> Option<i32> {
    n::GAI.iter().find(|(m, _)| *m == message).map(|(_, c)| *c)
}

/// `str(socket.gaierror)` from the error std's resolver returned.
pub fn gai_text(e: &std::io::Error) -> String {
    let text = e.to_string();
    let reason = text
        .strip_prefix("failed to lookup address information: ")
        .unwrap_or(&text);
    match gai_code(reason) {
        Some(code) => format!("[Errno {code}] {reason}"),
        None => reason.to_string(),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn classes() {
        assert_eq!(super::exception_class(2), "FileNotFoundError");
        assert_eq!(
            super::exception_class(super::ECONNREFUSED),
            "ConnectionRefusedError"
        );
    }
}
