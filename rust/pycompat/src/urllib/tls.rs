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

    /// Python's `fill_and_set_sslerror` for the last queued OpenSSL error.
    fn from_stack(
        stack: Option<&openssl::error::ErrorStack>,
        verify: Option<(i32, &str)>,
        server_hostname: &str,
        line: u32,
    ) -> PyErr {
        let last = stack.and_then(|s| s.errors().last());
        let Some(err) = last else {
            return ssl_exc(
                "ssl.SSLEOFError",
                8,
                &format!("EOF occurred in violation of protocol (_ssl.c:{line})"),
            );
        };
        let lib = match err.library() {
            Some("SSL routines") => "SSL".to_string(),
            Some("x509 certificate routines") => "X509".to_string(),
            Some("system library") => "SYS".to_string(),
            Some(other) => other.split(' ').next().unwrap_or("").to_uppercase(),
            None => String::new(),
        };
        let reason_str = err.reason().unwrap_or("").to_string();
        let mnemonic = reason_str.to_uppercase().replace(' ', "_");
        if mnemonic == "CERTIFICATE_VERIFY_FAILED" {
            let verify_str = match verify {
                Some((62, _)) => format!(
                    "Hostname mismatch, certificate is not valid for {}.",
                    crate::str_repr(server_hostname)
                ),
                Some((64, _)) => format!(
                    "IP address mismatch, certificate is not valid for {}.",
                    crate::str_repr(server_hostname)
                ),
                Some((_, s)) => s.to_string(),
                None => String::new(),
            };
            return ssl_exc(
                "ssl.SSLCertVerificationError",
                1,
                &format!("[{lib}: {mnemonic}] {reason_str}: {verify_str} (_ssl.c:{line})"),
            );
        }
        if mnemonic == "UNEXPECTED_EOF_WHILE_READING" {
            return ssl_exc(
                "ssl.SSLEOFError",
                8,
                &format!(
                    "[{lib}: {mnemonic}] EOF occurred in violation of protocol (_ssl.c:{line})"
                ),
            );
        }
        ssl_exc(
            "ssl.SSLError",
            1,
            &format!("[{lib}: {mnemonic}] {reason_str} (_ssl.c:{line})"),
        )
    }

    fn from_ssl_error(
        e: &openssl::ssl::Error,
        verify: Option<(i32, &str)>,
        host: &str,
        line: u32,
    ) -> PyErr {
        if let Some(io) = e.io_error() {
            return PyErr::from_io(io);
        }
        match e.code() {
            ErrorCode::ZERO_RETURN => ssl_exc(
                "ssl.SSLZeroReturnError",
                6,
                &format!("TLS/SSL connection has been closed (EOF) (_ssl.c:{line})"),
            ),
            ErrorCode::SYSCALL if e.ssl_error().is_none() => ssl_exc(
                "ssl.SSLEOFError",
                8,
                &format!("EOF occurred in violation of protocol (_ssl.c:{line})"),
            ),
            _ => from_stack(e.ssl_error(), verify, host, line),
        }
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
