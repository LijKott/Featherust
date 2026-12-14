//! `ssl.create_default_context()` + `wrap_socket(server_hostname=...)` as http.client uses
//! it, and the `ssl` exceptions CPython 3.14 raises.
//!
//! Linux (and every non-Apple target): OpenSSL through the `openssl` crate, configured like
//! CPython's default client context (CERT_REQUIRED, hostname check without partial
//! wildcards, VERIFY_X509_STRICT | VERIFY_X509_PARTIAL_CHAIN | TRUSTED_FIRST, TLS >= 1.2,
//! CPython's cipher string, ALPN `http/1.1`, the system default verify paths so
//! SSL_CERT_FILE / SSL_CERT_DIR are honored). Error texts are CPython's
//! `[LIB: REASON] reason (_ssl.c:LINE)` with the line numbers of the recording build.
//!
//! Apple targets: Security.framework through `native-tls` (system trust store). CPython on
//! macOS links its own OpenSSL, so trust decisions and error texts there can differ; the
//! texts below are mapped to CPython's wording where the cause is recognisable.

use super::exc::PyErr;
#[cfg(not(target_vendor = "apple"))]
use super::ssl_data;

/// `_ssl.c` line of `do_handshake`'s error report in the recording CPython build.
const HANDSHAKE_LINE: u32 = 1085;
/// `_ssl.c` line of the handshake timeout in the recording CPython build.
const HANDSHAKE_TIMEOUT_LINE: u32 = 1067;

/// An exception carried through `std::io::Error` (read/write paths).
#[derive(Debug)]
pub struct IoPyErr(pub PyErr);

impl std::fmt::Display for IoPyErr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0.msg)
    }
}

impl std::error::Error for IoPyErr {}

fn io_err(e: PyErr) -> std::io::Error {
    std::io::Error::other(IoPyErr(e))
}

fn timeout(op: &str) -> PyErr {
    PyErr::simple("TimeoutError", &format!("The {op} operation timed out"))
}

fn handshake_timeout() -> PyErr {
    PyErr::simple(
        "TimeoutError",
        &format!("_ssl.c:{HANDSHAKE_TIMEOUT_LINE}: The handshake operation timed out"),
    )
}

/// `ssl.SSLError` family with errno and message.
fn ssl_exc(class: &str, errno: i32, msg: &str) -> PyErr {
    let short = class.rsplit('.').next().unwrap_or(class);
    PyErr {
        class: class.to_string(),
        msg: msg.to_string(),
        repr: format!("{short}({errno}, {})", crate::str_repr(msg)),
    }
}

fn is_would_block(e: &std::io::Error) -> bool {
    matches!(
        e.kind(),
        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
    )
}

#[cfg(not(target_vendor = "apple"))]
mod imp {
    use super::*;
    use openssl::ssl::{
        ErrorCode, HandshakeError, Ssl, SslContext, SslContextBuilder, SslMethod, SslOptions,
        SslStream, SslVerifyMode, SslVersion,
    };
    use openssl::x509::verify::{X509CheckFlags, X509VerifyFlags};
    use std::io::{Read, Write};
    use std::net::TcpStream;
    use std::sync::OnceLock;

    pub struct TlsStream(SslStream<TcpStream>);

    fn context() -> Result<SslContext, PyErr> {
        let fail = |e: openssl::error::ErrorStack| PyErr::simple("ssl.SSLError", &e.to_string());
        let mut b = SslContextBuilder::new(SslMethod::tls_client()).map_err(fail)?;
        b.set_options(
            SslOptions::ALL
                | SslOptions::NO_SSLV3
                | SslOptions::NO_COMPRESSION
                | SslOptions::CIPHER_SERVER_PREFERENCE
                | SslOptions::ENABLE_MIDDLEBOX_COMPAT,
        );
        b.set_min_proto_version(Some(SslVersion::TLS1_2))
            .map_err(fail)?;
        b.set_cipher_list(
            "@SECLEVEL=2:ECDH+AESGCM:ECDH+CHACHA20:ECDH+AES:DHE+AES:!aNULL:!eNULL:!aDSS:!SHA1:!AESCCM",
        )
        .map_err(fail)?;
        b.set_verify(SslVerifyMode::PEER);
        b.verify_param_mut()
            .set_flags(
                X509VerifyFlags::X509_STRICT
                    | X509VerifyFlags::PARTIAL_CHAIN
                    | X509VerifyFlags::TRUSTED_FIRST,
            )
            .map_err(fail)?;
        b.set_default_verify_paths().map_err(fail)?;
        b.set_alpn_protos(b"\x08http/1.1").map_err(fail)?;
        Ok(b.build())
    }

    fn shared() -> Result<SslContext, PyErr> {
        static CTX: OnceLock<Result<SslContext, PyErr>> = OnceLock::new();
        CTX.get_or_init(context).clone()
    }

    /// `PySSL_SetError` + `fill_and_set_sslerror` (CPython 3.14 `_ssl.c`): the exception
    /// type and errno from the SSL error code and the last queued OpenSSL error, the
    /// message `[LIB: REASON] errstr[: verify] (_ssl.c:LINE)` with LIB / REASON looked up
    /// by OpenSSL's (library, reason) codes in CPython's tables ([`super::super::ssl_data`]).
    fn from_ssl_error(
        e: &openssl::ssl::Error,
        verify: Option<(i32, &str)>,
        host: &str,
        line: u32,
    ) -> PyErr {
        const SSL: i32 = 20;
        const SYS: i32 = 2;
        const VERIFY_FAILED: i32 = 134;
        const UNEXPECTED_EOF: i32 = 294;
        let last = e.ssl_error().and_then(|s| s.errors().last());
        let lib_reason = last.map(|x| (x.library_code(), x.reason_code()));
        let mut class = "ssl.SSLError";
        let mut errstr: Option<String> = None;
        let mut errno: i32;
        if lib_reason.is_some_and(|(l, _)| l == SYS)
            && matches!(e.code(), ErrorCode::SYSCALL | ErrorCode::SSL)
        {
            // A system error is being reported; reason is set to errno
            let code = lib_reason.map_or(0, |(_, r)| r);
            return PyErr::from_io(&std::io::Error::from_raw_os_error(code));
        }
        match e.code() {
            ErrorCode::ZERO_RETURN => {
                errstr = Some("TLS/SSL connection has been closed (EOF)".into());
                class = "ssl.SSLZeroReturnError";
                errno = 6;
            }
            ErrorCode::SYSCALL => {
                if last.is_none() {
                    if let Some(io) = e.io_error() {
                        return PyErr::from_io(io);
                    }
                    errno = 8;
                    class = "ssl.SSLEOFError";
                    errstr = Some("EOF occurred in violation of protocol".into());
                } else {
                    if lib_reason == Some((SSL, VERIFY_FAILED)) {
                        class = "ssl.SSLCertVerificationError";
                    }
                    errno = 5;
                }
            }
            ErrorCode::SSL => {
                errno = 1;
                if last.is_none() {
                    errstr = Some("A failure in the SSL library occurred".into());
                }
                if lib_reason == Some((SSL, VERIFY_FAILED)) {
                    class = "ssl.SSLCertVerificationError";
                }
                if lib_reason == Some((SSL, UNEXPECTED_EOF)) {
                    errno = 8;
                    class = "ssl.SSLEOFError";
                    errstr = Some("EOF occurred in violation of protocol".into());
                }
            }
            _ => {
                if let Some(io) = e.io_error() {
                    return PyErr::from_io(io);
                }
                errno = 9;
                errstr = Some("Invalid error code".into());
            }
        }
        // fill_and_set_sslerror
        let mut msg = String::new();
        if let Some((lib, reason)) = lib_reason
            && let Some((_, name)) = ssl_data::LIBS.iter().find(|(n, _)| *n == lib)
        {
            msg.push('[');
            msg.push_str(name);
            let table = ssl_data::errors(openssl::version::number() as u64);
            if let Ok(i) = table.binary_search_by(|(l, r, _)| (*l, *r).cmp(&(lib, reason))) {
                msg.push_str(": ");
                msg.push_str(table[i].2);
            }
            msg.push_str("] ");
        }
        match errstr.or_else(|| last.and_then(|x| x.reason().map(str::to_string))) {
            Some(t) => msg.push_str(&t),
            None => msg.push_str(&format!(
                "unknown error (0x{:x})",
                last.map_or(0, |x| x.code())
            )),
        }
        if class == "ssl.SSLCertVerificationError" {
            let v = match verify {
                Some((62, _)) => format!(
                    "Hostname mismatch, certificate is not valid for {}.",
                    crate::str_repr(host)
                ),
                Some((64, _)) => format!(
                    "IP address mismatch, certificate is not valid for {}.",
                    crate::str_repr(host)
                ),
                Some((_, s)) => s.to_string(),
                None => "None".to_string(),
            };
            msg.push_str(": ");
            msg.push_str(&v);
        }
        msg.push_str(&format!(" (_ssl.c:{line})"));
        ssl_exc(class, errno, &msg)
    }

    pub fn wrap(tcp: TcpStream, server_hostname: &str, _timeout: f64) -> Result<TlsStream, PyErr> {
        let ctx = shared()?;
        let fail = |e: openssl::error::ErrorStack| PyErr::simple("ssl.SSLError", &e.to_string());
        let mut ssl = Ssl::new(&ctx).map_err(fail)?;
        let host = server_hostname
            .trim_start_matches('[')
            .trim_end_matches(']');
        let ip = host
            .split('%')
            .next()
            .unwrap_or(host)
            .parse::<std::net::IpAddr>();
        ssl.param_mut()
            .set_hostflags(X509CheckFlags::NO_PARTIAL_WILDCARDS);
        match ip {
            Ok(ip) => ssl.param_mut().set_ip(ip).map_err(fail)?,
            Err(_) => {
                let enc = idna::domain_to_ascii(host).unwrap_or_else(|_| host.to_string());
                ssl.set_hostname(&enc).map_err(fail)?;
                ssl.param_mut().set_host(&enc).map_err(fail)?;
            }
        }
        match ssl.connect(tcp) {
            Ok(s) => Ok(TlsStream(s)),
            Err(HandshakeError::WouldBlock(_)) => Err(handshake_timeout()),
            Err(HandshakeError::SetupFailure(e)) => Err(fail(e)),
            Err(HandshakeError::Failure(mid)) => {
                let e = mid.error();
                if e.io_error().is_some_and(is_would_block) {
                    return Err(handshake_timeout());
                }
                let vr = mid.ssl().verify_result();
                let verify = Some((vr.as_raw(), vr.error_string()));
                Err(from_ssl_error(e, verify, server_hostname, HANDSHAKE_LINE))
            }
        }
    }

    impl Read for TlsStream {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            loop {
                match self.0.ssl_read(buf) {
                    Ok(n) => return Ok(n),
                    Err(e) => {
                        if e.code() == ErrorCode::ZERO_RETURN {
                            return Ok(0);
                        }
                        if let Some(io) = e.io_error() {
                            if is_would_block(io) {
                                return Err(io_err(timeout("read")));
                            }
                            return Err(io_err(PyErr::from_io(io)));
                        }
                        if e.code() == ErrorCode::WANT_READ {
                            continue;
                        }
                        // suppress_ragged_eofs=True: an EOF in violation of the protocol
                        // reads as the end of the stream.
                        let exc = from_ssl_error(&e, None, "", 0);
                        if exc.short_class() == "SSLEOFError" {
                            return Ok(0);
                        }
                        return Err(io_err(exc));
                    }
                }
            }
        }
    }

    impl Write for TlsStream {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            match self.0.ssl_write(buf) {
                Ok(n) => Ok(n),
                Err(e) => match e.io_error() {
                    Some(io) if is_would_block(io) => Err(io_err(timeout("write"))),
                    Some(io) => Err(io_err(PyErr::from_io(io))),
                    None => Err(io_err(from_ssl_error(&e, None, "", 0))),
                },
            }
        }
        fn flush(&mut self) -> std::io::Result<()> {
            self.0.get_mut().flush()
        }
    }
}

#[cfg(target_vendor = "apple")]
mod imp {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpStream;

    pub struct TlsStream(native_tls::TlsStream<TcpStream>);

    fn map_failure(e: &native_tls::Error, server_hostname: &str) -> PyErr {
        let text = e.to_string();
        let lower = text.to_lowercase();
        let verify = |s: &str| {
            ssl_exc(
                "ssl.SSLCertVerificationError",
                1,
                &format!(
                    "[SSL: CERTIFICATE_VERIFY_FAILED] certificate verify failed: {s} (_ssl.c:{HANDSHAKE_LINE})"
                ),
            )
        };
        if lower.contains("hostname") || lower.contains("host name") {
            let ip = server_hostname.parse::<std::net::IpAddr>().is_ok();
            return verify(&format!(
                "{} mismatch, certificate is not valid for {}.",
                if ip { "IP address" } else { "Hostname" },
                crate::str_repr(server_hostname)
            ));
        }
        if lower.contains("self signed") || lower.contains("self-signed") {
            return verify("self-signed certificate");
        }
        if lower.contains("expired") {
            return verify("certificate has expired");
        }
        if lower.contains("trust") || lower.contains("certificate") || lower.contains("root") {
            return verify("unable to get local issuer certificate");
        }
        ssl_exc(
            "ssl.SSLError",
            1,
            &format!("[SSL] {text} (_ssl.c:{HANDSHAKE_LINE})"),
        )
    }

    pub fn wrap(tcp: TcpStream, server_hostname: &str, _timeout: f64) -> Result<TlsStream, PyErr> {
        let connector = native_tls::TlsConnector::builder()
            .min_protocol_version(Some(native_tls::Protocol::Tlsv12))
            .request_alpns(&["http/1.1"])
            .build()
            .map_err(|e| PyErr::simple("ssl.SSLError", &e.to_string()))?;
        let host = server_hostname
            .trim_start_matches('[')
            .trim_end_matches(']');
        match connector.connect(host, tcp) {
            Ok(s) => Ok(TlsStream(s)),
            Err(native_tls::HandshakeError::WouldBlock(_)) => Err(handshake_timeout()),
            Err(native_tls::HandshakeError::Failure(e)) => {
                if let Some(io) =
                    std::error::Error::source(&e).and_then(|s| s.downcast_ref::<std::io::Error>())
                {
                    if is_would_block(io) {
                        return Err(handshake_timeout());
                    }
                    return Err(PyErr::from_io(io));
                }
                Err(map_failure(&e, host))
            }
        }
    }

    impl Read for TlsStream {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            match self.0.read(buf) {
                Ok(n) => Ok(n),
                Err(e) if is_would_block(&e) => Err(io_err(timeout("read"))),
                Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => Ok(0),
                Err(e) => Err(e),
            }
        }
    }

    impl Write for TlsStream {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            match self.0.write(buf) {
                Ok(n) => Ok(n),
                Err(e) if is_would_block(&e) => Err(io_err(timeout("write"))),
                Err(e) => Err(e),
            }
        }
        fn flush(&mut self) -> std::io::Result<()> {
            self.0.flush()
        }
    }
}

pub use imp::{TlsStream, wrap};
