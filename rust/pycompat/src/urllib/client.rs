//! `http.client.HTTPConnection` / `HTTPSConnection` / `HTTPResponse` as urllib drives them
//! (CPython 3.14): request encoding and validation, `socket.create_connection`, CONNECT
//! tunnels, TLS, the status line / header / body parsing and every error they raise.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

use super::exc::{PyErr, bytes_repr, check_ascii, decode_latin1, encode_latin1};
use super::tls;
use crate::pyint;

const MAXLINE: usize = 65536;
const MAXHEADERS: usize = 100;
const MAXINTERIM: usize = 100;

/// A connected socket, plain or TLS.
pub enum Stream {
    Tcp(TcpStream),
    Tls(Box<tls::TlsStream>),
}

impl Read for Stream {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self {
            Stream::Tcp(s) => s.read(buf),
            Stream::Tls(s) => s.read(buf),
        }
    }
}

impl Write for Stream {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        match self {
            Stream::Tcp(s) => s.write(buf),
            Stream::Tls(s) => s.write(buf),
        }
    }
    fn flush(&mut self) -> std::io::Result<()> {
        match self {
            Stream::Tcp(s) => s.flush(),
            Stream::Tls(s) => s.flush(),
        }
    }
}

/// Python's `str.split(None, maxsplit)`.
pub fn split_ws(s: &str, maxsplit: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = s.trim_start_matches(pyint::is_space);
    while !rest.is_empty() {
        if out.len() == maxsplit {
            out.push(rest.to_string());
            break;
        }
        let end = rest.find(pyint::is_space).unwrap_or(rest.len());
        out.push(rest[..end].to_string());
        rest = rest[end..].trim_start_matches(pyint::is_space);
    }
    out
}

/// `fp.readline(limit)` on a buffered socket file.
fn readline<R: BufRead>(fp: &mut R, limit: usize) -> std::io::Result<Vec<u8>> {
    let mut line = Vec::new();
    while line.len() < limit {
        let buf = fp.fill_buf()?;
        if buf.is_empty() {
            break;
        }
        let want = limit - line.len();
        let take = buf.iter().take(want).position(|&b| b == b'\n');
        match take {
            Some(i) => {
                line.extend_from_slice(&buf[..=i]);
                fp.consume(i + 1);
                break;
            }
            None => {
                let n = buf.len().min(want);
                line.extend_from_slice(&buf[..n]);
                fp.consume(n);
            }
        }
    }
    Ok(line)
}

fn line_too_long(kind: &str) -> PyErr {
    PyErr::simple(
        "http.client.LineTooLong",
        &format!("got more than {MAXLINE} bytes when reading {kind}"),
    )
}

/// `_read_headers(fp)`: the raw header lines, the terminating blank line included.
fn read_headers<R: BufRead>(fp: &mut R) -> Result<Vec<Vec<u8>>, PyErr> {
    let mut headers = Vec::new();
    loop {
        let line = readline(fp, MAXLINE + 1).map_err(|e| PyErr::from_io(&e))?;
        if line.len() > MAXLINE {
            return Err(line_too_long("header line"));
        }
        let end = line.is_empty() || line == b"\r\n" || line == b"\n";
        headers.push(line);
        if headers.len() > MAXHEADERS {
            return Err(PyErr::simple(
                "http.client.HTTPException",
                &format!("got more than {MAXHEADERS} headers"),
            ));
        }
        if end {
            break;
        }
    }
    Ok(headers)
}

/// `email.parser.Parser(policy=compat32).parsestr(...)` of a header block: (name, value)
/// in order, values as `Message.get` returns them.
pub fn parse_header_lines(lines: &[Vec<u8>]) -> Vec<(String, String)> {
    let text = decode_latin1(&lines.concat());
    // feedparser splits on universal newlines, keeping the line ends
    let mut split: Vec<&str> = Vec::new();
    let b = text.as_bytes();
    let mut start = 0;
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\r' {
            let end = if b.get(i + 1) == Some(&b'\n') {
                i + 2
            } else {
                i + 1
            };
            split.push(&text[start..end]);
            start = end;
            i = end;
        } else if b[i] == b'\n' {
            split.push(&text[start..=i]);
            start = i + 1;
            i += 1;
        } else {
            i += 1;
        }
    }
    if start < text.len() {
        split.push(&text[start..]);
    }
    let header_re = |l: &str| -> bool {
        if l.starts_with("From ") || l.starts_with(['\t', ' ']) {
            return true;
        }
        for c in l.chars() {
            if c == ':' {
                return true;
            }
            let n = c as u32;
            if !((0x21..=0x39).contains(&n) || (0x3b..=0x7e).contains(&n)) {
                return false;
            }
        }
        false
    };
    let mut hlines: Vec<&str> = Vec::new();
    for l in split {
        if !header_re(l) {
            break;
        }
        hlines.push(l);
    }
    let mut out: Vec<(String, String)> = Vec::new();
    let mut last: Vec<&str> = Vec::new();
    let flush = |last: &mut Vec<&str>, out: &mut Vec<(String, String)>| {
        if last.is_empty() {
            return;
        }
        let (name, value) = last[0].split_once(':').unwrap_or((last[0], ""));
        let mut v = value.trim_start_matches([' ', '\t']).to_string();
        for cont in &last[1..] {
            v.push_str(cont);
        }
        let v = v.trim_end_matches(['\r', '\n']).to_string();
        out.push((name.to_string(), v));
        last.clear();
    };
    let n = hlines.len();
    for (lineno, line) in hlines.iter().enumerate() {
        if line.starts_with([' ', '\t']) {
            if !last.is_empty() {
                last.push(line);
            }
            continue;
        }
        flush(&mut last, &mut out);
        if line.starts_with("From ") {
            if lineno == n - 1 {
                return out;
            }
            continue;
        }
        match line.find(':') {
            Some(0) | None => continue,
            Some(_) => last.push(line),
        }
    }
    flush(&mut last, &mut out);
    out
}

/// `Message.get(name)`.
pub fn header<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    let lower = name.to_lowercase();
    headers
        .iter()
        .find(|(k, _)| k.to_lowercase() == lower)
        .map(|(_, v)| v.as_str())
}

/// `HTTPResponse`.
pub struct Response {
    fp: Option<BufReader<Stream>>,
    pub status: i64,
    pub reason: String,
    pub headers: Vec<(String, String)>,
    chunked: bool,
    /// Remaining Content-Length as normalized decimal text.
    length: Option<String>,
}

/// `_read_status()`: (version, status, reason).
fn read_status<R: BufRead>(fp: &mut R) -> Result<(String, i64, String), PyErr> {
    let raw = readline(fp, MAXLINE + 1).map_err(|e| PyErr::from_io(&e))?;
    let line = decode_latin1(&raw);
    if raw.len() > MAXLINE {
        return Err(line_too_long("status line"));
    }
    if line.is_empty() {
        return Err(PyErr {
            class: "http.client.RemoteDisconnected".into(),
            msg: "Remote end closed connection without response".into(),
            repr: "RemoteDisconnected('Remote end closed connection without response')".into(),
        });
    }
    let bad = || PyErr::simple("http.client.BadStatusLine", &line);
    let parts = split_ws(&line, 2);
    let (version, status, reason) = if parts.len() == 3 {
        (parts[0].clone(), parts[1].clone(), parts[2].clone())
    } else {
        let p2 = split_ws(&line, 1);
        if p2.len() == 2 {
            (p2[0].clone(), p2[1].clone(), String::new())
        } else {
            (String::new(), String::new(), String::new())
        }
    };
    if !version.starts_with("HTTP/") {
        return Err(bad());
    }
    let status = match pyint::int_digits(&status) {
        Some(t) => match t.parse::<i64>() {
            Ok(n) if (100..=999).contains(&n) => n,
            _ => return Err(bad()),
        },
        None => return Err(bad()),
    };
    Ok((version, status, reason))
}

impl Response {
    /// `HTTPResponse.begin()`.
    pub fn begin(stream: Stream, method: &str) -> Result<Response, PyErr> {
        let mut fp = BufReader::with_capacity(8192, stream);
        let mut got = None;
        for _ in 0..MAXINTERIM {
            let (version, status, reason) = read_status(&mut fp)?;
            if status != 100 {
                got = Some((version, status, reason));
                break;
            }
            read_headers(&mut fp)?;
        }
        let Some((version, status, reason)) = got else {
            return Err(PyErr::simple(
                "http.client.HTTPException",
                &format!("got more than {MAXINTERIM} interim responses"),
            ));
        };
        let reason = pyint::strip(&reason).to_string();
        if !(version == "HTTP/1.0" || version == "HTTP/0.9" || version.starts_with("HTTP/1.")) {
            return Err(PyErr::simple("http.client.UnknownProtocol", &version));
        }
        let headers = parse_header_lines(&read_headers(&mut fp)?);
        let chunked = header(&headers, "transfer-encoding")
            .is_some_and(|t| !t.is_empty() && t.to_lowercase() == "chunked");
        let mut length = None;
        if let Some(l) = header(&headers, "content-length")
            && !l.is_empty()
            && !chunked
        {
            length = pyint::int_digits(l)
                .filter(|t| pyint::digit_count(t) <= 4300 && !t.starts_with('-'));
        }
        if status == 204 || status == 304 || (100..200).contains(&status) || method == "HEAD" {
            length = Some("0".into());
        }
        Ok(Response {
            fp: Some(fp),
            status,
            reason,
            headers,
            chunked,
            length,
        })
    }

    /// `read()`: the whole body.
    pub fn read(&mut self) -> Result<Vec<u8>, PyErr> {
        let Some(mut fp) = self.fp.take() else {
            return Ok(Vec::new());
        };
        if self.chunked {
            return read_chunked(&mut fp);
        }
        match self.length.take() {
            None => {
                let mut out = Vec::new();
                fp.read_to_end(&mut out).map_err(|e| PyErr::from_io(&e))?;
                Ok(out)
            }
            Some(len) => safe_read(&mut fp, &len),
        }
    }
}

/// `a - b` for a non-negative decimal text `a` and `b <= a`.
fn dec_sub(a: &str, b: usize) -> String {
    if let Ok(x) = a.parse::<u128>() {
        return (x - b as u128).to_string();
    }
    let mut digits: Vec<u8> = a.bytes().map(|c| c - b'0').collect();
    let mut borrow = b as u128;
    for d in digits.iter_mut().rev() {
        if borrow == 0 {
            break;
        }
        let sub = (borrow % 10) as u8;
        borrow /= 10;
        if *d >= sub {
            *d -= sub;
        } else {
            *d = *d + 10 - sub;
            borrow += 1;
        }
    }
    let s: String = digits.iter().map(|d| char::from(b'0' + d)).collect();
    let t = s.trim_start_matches('0');
    if t.is_empty() { "0".into() } else { t.into() }
}

/// `_safe_read(amt)` with `amt` as decimal text (it may exceed any machine integer; a
/// negative `amt` reads to EOF, as `fp.read(-1)` does).
fn safe_read<R: Read>(fp: &mut R, amt: &str) -> Result<Vec<u8>, PyErr> {
    let mut out = Vec::new();
    if amt.starts_with('-') {
        fp.read_to_end(&mut out).map_err(|e| PyErr::from_io(&e))?;
        return Ok(out);
    }
    let want: Option<usize> = amt.parse().ok();
    let mut buf = [0u8; 65536];
    loop {
        if want.is_some_and(|w| out.len() >= w) {
            return Ok(out);
        }
        let room = want.map_or(buf.len(), |w| (w - out.len()).min(buf.len()));
        let n = fp.read(&mut buf[..room]).map_err(|e| PyErr::from_io(&e))?;
        if n == 0 {
            let got = out.len();
            return Err(PyErr::incomplete_read(got, Some(dec_sub(amt, got))));
        }
        out.extend_from_slice(&buf[..n]);
    }
}

/// `_read_chunked(None)`.
fn read_chunked<R: BufRead>(fp: &mut R) -> Result<Vec<u8>, PyErr> {
    let mut value: Vec<u8> = Vec::new();
    let mut first = true;
    loop {
        // _get_chunk_left
        if !first && let Err(e) = safe_read(fp, "2") {
            if e.class == "http.client.IncompleteRead" {
                return Err(PyErr::incomplete_read(value.len(), None));
            }
            return Err(e);
        }
        first = false;
        let line = readline(fp, MAXLINE + 1).map_err(|e| PyErr::from_io(&e))?;
        if line.len() > MAXLINE {
            return Err(line_too_long("chunk size"));
        }
        let line = match line.iter().position(|&b| b == b';') {
            Some(i) => &line[..i],
            None => &line[..],
        };
        let Some(size) = pyint::int_hex(&decode_latin1(line)) else {
            return Err(PyErr::incomplete_read(value.len(), None));
        };
        if size == "0" {
            discard_trailer(fp)?;
            return Ok(value);
        }
        match safe_read(fp, &size) {
            Ok(b) => value.extend_from_slice(&b),
            Err(e) if e.class == "http.client.IncompleteRead" => {
                // re-raised as IncompleteRead(b''.join(value)): the partial chunk is dropped
                return Err(PyErr::incomplete_read(value.len(), None));
            }
            Err(e) => return Err(e),
        }
    }
}

fn discard_trailer<R: BufRead>(fp: &mut R) -> Result<(), PyErr> {
    let mut n = 0;
    loop {
        let line = readline(fp, MAXLINE + 1).map_err(|e| PyErr::from_io(&e))?;
        if line.len() > MAXLINE {
            return Err(line_too_long("trailer line"));
        }
        if line.is_empty() || line == b"\r\n" || line == b"\n" {
            return Ok(());
        }
        n += 1;
        if n > MAXHEADERS {
            return Err(PyErr::simple(
                "http.client.HTTPException",
                &format!("got more than {MAXHEADERS} trailers"),
            ));
        }
    }
}

/// `HTTPConnection._get_hostport(host, None)`: the port as decimal text.
pub fn get_hostport(host: &str, default_port: u16) -> Result<(String, String), PyErr> {
    let i = host.rfind(':');
    let j = host.rfind(']');
    let (mut h, port) = match i {
        Some(i) if j.is_none_or(|j| i > j) => {
            let p = &host[i + 1..];
            let port = match pyint::int_digits(p) {
                Some(n) => n,
                None if p.is_empty() => default_port.to_string(),
                None => {
                    return Err(PyErr::simple(
                        "http.client.InvalidURL",
                        &format!("nonnumeric port: '{p}'"),
                    ));
                }
            };
            (host[..i].to_string(), port)
        }
        _ => (host.to_string(), default_port.to_string()),
    };
    if h.starts_with('[') && h.ends_with(']') && h.len() >= 2 {
        h = h[1..h.len() - 1].to_string();
    }
    Ok((h, port))
}

fn invalid_url_chars(s: &str) -> Result<(), PyErr> {
    if let Some(c) = s.chars().find(|&c| (c as u32) <= 0x20 || c == '\x7f') {
        return Err(PyErr::simple(
            "http.client.InvalidURL",
            &format!(
                "URL can't contain control characters. {} (found at least {})",
                crate::str_repr(s),
                crate::str_repr(&c.to_string())
            ),
        ));
    }
    Ok(())
}

/// The CONNECT tunnel of an `HTTPConnection.set_tunnel` call.
pub struct Tunnel {
    pub host: String,
    pub port: String,
    pub headers: Vec<(String, String)>,
}

/// One `HTTPConnection` / `HTTPSConnection`, used for a single request.
pub struct Connection {
    pub host: String,
    pub port: String,
    pub timeout: f64,
    pub https: bool,
    pub tunnel: Option<Tunnel>,
    sock: Option<Stream>,
}

/// IDNA-encode a hostname the way `socket` does for non-ASCII names.
fn idna(host: &str) -> Result<String, PyErr> {
    if host.is_ascii() {
        return Ok(host.to_string());
    }
    idna::domain_to_ascii(host).map_err(|_| {
        PyErr::simple(
            "UnicodeError",
            "encoding with 'idna' codec failed (UnicodeError: label empty or too long)",
        )
    })
}

fn timeout_duration(t: f64) -> Option<Duration> {
    if t.is_finite() && t > 0.0 && t < 1e10 {
        Some(Duration::from_secs_f64(t))
    } else {
        None
    }
}

/// `socket.create_connection((host, port), timeout)`; errors are what it raises.
pub fn create_connection(host: &str, port: &str, timeout: f64) -> Result<TcpStream, PyErr> {
    if port.parse::<i64>().is_err() {
        return Err(PyErr::simple(
            "OverflowError",
            "Python int too large to convert to C long",
        ));
    }
    let h = idna(host)?;
    let hints = dns_lookup::AddrInfoHints {
        socktype: dns_lookup::SockType::Stream.into(),
        ..Default::default()
    };
    let addrs: Vec<SocketAddr> = match dns_lookup::getaddrinfo(Some(&h), Some(port), Some(hints)) {
        Ok(it) => it.filter_map(|a| a.ok()).map(|a| a.sockaddr).collect(),
        Err(e) => {
            let io: std::io::Error = e.into();
            if let Some(code) = io.raw_os_error() {
                return Err(PyErr::from_io(&std::io::Error::from_raw_os_error(code)));
            }
            let text = io.to_string();
            let text = text
                .strip_prefix("failed to lookup address information: ")
                .unwrap_or(&text)
                .to_string();
            let code = crate::oserr::gai_code(&text).unwrap_or(-2);
            return Err(PyErr::gai(code, &text));
        }
    };
    let dur = timeout_duration(timeout);
    let mut last: Option<PyErr> = None;
    for addr in addrs {
        // sock.settimeout(timeout): seconds as a C PyTime_t (int64 nanoseconds)
        if (timeout * 1e9).ceil() >= 9_223_372_036_854_775_807.0 {
            return Err(PyErr::simple(
                "OverflowError",
                "timestamp out of range for C PyTime_t",
            ));
        }
        let r = match dur {
            Some(d) => TcpStream::connect_timeout(&addr, d),
            None => TcpStream::connect(addr),
        };
        match r {
            Ok(s) => {
                let _ = s.set_read_timeout(dur);
                let _ = s.set_write_timeout(dur);
                let _ = s.set_nodelay(true);
                return Ok(s);
            }
            Err(e) => last = Some(PyErr::from_io(&e)),
        }
    }
    Err(last.unwrap_or_else(|| PyErr::simple("OSError", "getaddrinfo returns an empty list")))
}

fn wrap_ipv6(host: &str) -> String {
    if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]")
    } else {
        host.to_string()
    }
}

/// `_is_legal_header_name`: `[^:\s][^:\r\n]*` fullmatch.
fn legal_header_name(b: &[u8]) -> bool {
    match b.split_first() {
        None => false,
        Some((&f, rest)) => {
            f != b':'
                && !matches!(f, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c)
                && !rest.iter().any(|&c| matches!(c, b':' | b'\r' | b'\n'))
        }
    }
}

/// `_is_illegal_header_value`: `\n(?![ \t])|\r(?![ \t\n])`.
fn illegal_header_value(b: &[u8]) -> bool {
    b.iter().enumerate().any(|(i, &c)| {
        let next = b.get(i + 1).copied();
        (c == b'\n' && !matches!(next, Some(b' ' | b'\t')))
            || (c == b'\r' && !matches!(next, Some(b' ' | b'\t' | b'\n')))
    })
}

fn header_line(name: &str, value: &str) -> Result<Vec<u8>, PyErr> {
    check_ascii(name)?;
    if !legal_header_name(name.as_bytes()) {
        return Err(PyErr::value_error(&format!(
            "Invalid header name {}",
            bytes_repr(name.as_bytes())
        )));
    }
    let v = encode_latin1(value)?;
    if illegal_header_value(&v) {
        return Err(PyErr::value_error(&format!(
            "Invalid header value {}",
            bytes_repr(&v)
        )));
    }
    let mut out = name.as_bytes().to_vec();
    out.extend_from_slice(b": ");
    out.extend_from_slice(&v);
    Ok(out)
}

/// Where an error was raised, for urllib's `except OSError: raise URLError(err)` around
/// `h.request(...)` (and not around `getresponse()`).
pub enum Failure {
    /// Raised by `h.request` (connect, tunnel, TLS, send).
    Request(PyErr),
    /// Raised by `h.getresponse()`.
    Response(PyErr),
}

/// Whether an exception class is an `OSError` subclass.
pub fn is_os_error(e: &PyErr) -> bool {
    matches!(
        e.short_class(),
        "OSError"
            | "TimeoutError"
            | "ConnectionRefusedError"
            | "ConnectionResetError"
            | "ConnectionAbortedError"
            | "BrokenPipeError"
            | "ConnectionError"
            | "FileNotFoundError"
            | "PermissionError"
            | "BlockingIOError"
            | "InterruptedError"
            | "gaierror"
            | "herror"
            | "SSLError"
            | "SSLCertVerificationError"
            | "SSLEOFError"
            | "SSLZeroReturnError"
            | "SSLSyscallError"
            | "RemoteDisconnected"
    ) || e.class.starts_with("OSError")
}

impl Connection {
    /// `HTTPConnection(host, timeout=t)` (or HTTPS).
    pub fn new(host: &str, timeout: f64, https: bool) -> Result<Connection, PyErr> {
        let (h, port) = get_hostport(host, if https { 443 } else { 80 })?;
        invalid_url_chars(&h)?;
        Ok(Connection {
            host: h,
            port,
            timeout,
            https,
            tunnel: None,
            sock: None,
        })
    }

    /// `set_tunnel(host, headers=...)`.
    pub fn set_tunnel(&mut self, host: &str, headers: Vec<(String, String)>) -> Result<(), PyErr> {
        let (h, port) = get_hostport(host, if self.https { 443 } else { 80 })?;
        let mut headers = headers;
        if !headers.iter().any(|(k, _)| k.to_lowercase() == "host") {
            let enc = idna(&h)?;
            headers.push(("Host".into(), format!("{enc}:{port}")));
        }
        self.tunnel = Some(Tunnel {
            host: h,
            port,
            headers,
        });
        Ok(())
    }

    fn connect(&mut self) -> Result<(), PyErr> {
        let sock = create_connection(&self.host, &self.port, self.timeout)?;
        let mut stream = Stream::Tcp(sock);
        if let Some(t) = &self.tunnel {
            if let Some(c) = t.host.chars().find(|&c| (c as u32) <= 0x20 || c == '\x7f') {
                let _ = c;
                return Err(PyErr::value_error(&format!(
                    "Tunnel host can't contain control characters {}",
                    crate::str_repr(&t.host)
                )));
            }
            let mut req = format!(
                "CONNECT {}:{} HTTP/1.1\r\n",
                wrap_ipv6(&idna(&t.host)?),
                t.port
            )
            .into_bytes();
            for (k, v) in &t.headers {
                let kb = encode_latin1(k)?;
                let vb = encode_latin1(v)?;
                if !legal_header_name(&kb) {
                    return Err(PyErr::value_error(&format!(
                        "Invalid header name {}",
                        bytes_repr(&kb)
                    )));
                }
                if illegal_header_value(&vb) {
                    return Err(PyErr::value_error(&format!(
                        "Invalid header value {}",
                        bytes_repr(&vb)
                    )));
                }
                req.extend_from_slice(&kb);
                req.extend_from_slice(b": ");
                req.extend_from_slice(&vb);
                req.extend_from_slice(b"\r\n");
            }
            req.extend_from_slice(b"\r\n");
            stream.write_all(&req).map_err(|e| PyErr::from_io(&e))?;
            let mut fp = BufReader::with_capacity(8192, stream);
            let (_, code, message) = read_status(&mut fp)?;
            read_headers(&mut fp)?;
            if code != 200 {
                return Err(PyErr::simple(
                    "OSError",
                    &format!(
                        "Tunnel connection failed: {code} {}",
                        pyint::strip(&message)
                    ),
                ));
            }
            stream = fp.into_inner();
        }
        if self.https {
            let server_hostname = match &self.tunnel {
                Some(t) => t.host.clone(),
                None => self.host.clone(),
            };
            let Stream::Tcp(tcp) = stream else {
                return Err(PyErr::simple("OSError", "already wrapped"));
            };
            stream = Stream::Tls(Box::new(tls::wrap(tcp, &server_hostname, self.timeout)?));
        }
        self.sock = Some(stream);
        Ok(())
    }

    /// `request(method, url, body, headers)` then `getresponse()`.
    pub fn request(
        &mut self,
        method: &str,
        url: &str,
        body: Option<&[u8]>,
        headers: &[(String, String)],
    ) -> Result<Response, Failure> {
        self.send_request(method, url, body, headers)
            .map_err(Failure::Request)?;
        let Some(stream) = self.sock.take() else {
            return Err(Failure::Response(PyErr::simple(
                "http.client.ResponseNotReady",
                "",
            )));
        };
        Response::begin(stream, method).map_err(Failure::Response)
    }

    fn send_request(
        &mut self,
        method: &str,
        url: &str,
        body: Option<&[u8]>,
        headers: &[(String, String)],
    ) -> Result<(), PyErr> {
        let names: Vec<String> = headers.iter().map(|(k, _)| k.to_lowercase()).collect();
        // putrequest
        if let Some(c) = method.chars().find(|&c| (c as u32) < 0x20) {
            return Err(PyErr::value_error(&format!(
                "method can't contain control characters. {} (found at least {})",
                crate::str_repr(method),
                crate::str_repr(&c.to_string())
            )));
        }
        let url = if url.is_empty() { "/" } else { url };
        invalid_url_chars(url)?;
        let request = format!("{method} {url} HTTP/1.1");
        check_ascii(&request)?;
        let mut buffer: Vec<Vec<u8>> = vec![request.into_bytes()];
        if !names.iter().any(|n| n == "host") {
            let host = idna(&self.host)?;
            let host = wrap_ipv6(&host);
            let v = if self.port == if self.https { "443" } else { "80" } {
                host
            } else {
                format!("{host}:{}", self.port)
            };
            buffer.push(header_line("Host", &v)?);
        }
        if !names.iter().any(|n| n == "accept-encoding") {
            buffer.push(header_line("Accept-Encoding", "identity")?);
        }
        if !names.iter().any(|n| n == "content-length")
            && !names.iter().any(|n| n == "transfer-encoding")
        {
            let len = match body {
                Some(b) => Some(b.len()),
                None if matches!(method.to_uppercase().as_str(), "PATCH" | "POST" | "PUT") => {
                    Some(0)
                }
                None => None,
            };
            if let Some(n) = len {
                buffer.push(header_line("Content-Length", &n.to_string())?);
            }
        }
        for (k, v) in headers {
            buffer.push(header_line(k, v)?);
        }
        buffer.push(Vec::new());
        buffer.push(Vec::new());
        let msg = buffer.join(&b"\r\n"[..]);
        if self.sock.is_none() {
            self.connect()?;
        }
        let Some(sock) = self.sock.as_mut() else {
            return Err(PyErr::simple("http.client.NotConnected", ""));
        };
        sock.write_all(&msg).map_err(|e| PyErr::from_io(&e))?;
        if let Some(b) = body
            && !b.is_empty()
        {
            sock.write_all(b).map_err(|e| PyErr::from_io(&e))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_like_python() {
        assert_eq!(
            split_ws("HTTP/1.1 200 OK\r\n", 2),
            ["HTTP/1.1", "200", "OK\r\n"]
        );
        assert_eq!(split_ws("HTTP/1.1 200\r\n", 2), ["HTTP/1.1", "200"]);
        assert_eq!(split_ws("HTTP/1.1 200\r\n", 1), ["HTTP/1.1", "200\r\n"]);
        assert_eq!(split_ws("  ", 2), Vec::<String>::new());
    }

    #[test]
    fn header_block() {
        let lines: Vec<Vec<u8>> = vec![
            b"X-A: 1\r\n".to_vec(),
            b" continued\r\n".to_vec(),
            b"X: a\rContent-Length: 3 \r\n".to_vec(),
            b": v\r\n".to_vec(),
            b"\r\n".to_vec(),
        ];
        let h = parse_header_lines(&lines);
        assert_eq!(header(&h, "x-a"), Some("1\r\n continued"));
        assert_eq!(header(&h, "content-length"), Some("3 "));
        assert_eq!(h.len(), 3);
    }

    #[test]
    fn decimal_subtraction() {
        assert_eq!(dec_sub("100", 4), "96");
        assert_eq!(
            dec_sub("100000000000000000000000000000000000000000", 9),
            "99999999999999999999999999999999999999991"
        );
    }
}
