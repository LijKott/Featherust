//! `urllib.request.urlopen(...).read()` as dash.py uses it: a blocking HTTP/1.1 client over
//! `std::net` that picks its proxy from the environment the way urllib does
//! (`getproxies_environment`, `proxy_bypass_environment`), and fails with urllib's exception
//! classes and messages. Errors are `"<python class>: <str(exception)>"`.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::time::Duration;

use super::obj::is_py_space;

const URL_ERROR: &str = "urllib.error.URLError";

fn url_error(reason: impl std::fmt::Display) -> String {
    format!("{URL_ERROR}: <urlopen error {reason}>")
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

/// Python's `str.strip()`.
fn py_strip(s: &str) -> &str {
    s.trim_matches(is_py_space)
}

/// A parsed `urllib.request.Request`.
struct Req {
    full_url: String,
    typ: String,
    host: String,
    selector: String,
}

fn unquote(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && b[i + 1].is_ascii_hexdigit()
            && b[i + 2].is_ascii_hexdigit()
        {
            let hex = std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("00");
            out.push(u8::from_str_radix(hex, 16).unwrap_or(0));
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn parse_request(url: &str) -> Result<Req, String> {
    // unwrap()
    let mut u = py_strip(url).to_string();
    if u.starts_with('<') && u.ends_with('>') && u.chars().count() >= 2 {
        let inner: String = {
            let mut c = u.chars();
            c.next();
            c.next_back();
            c.collect()
        };
        u = py_strip(&inner).to_string();
    }
    if let Some(rest) = u.strip_prefix("URL:") {
        u = py_strip(rest).to_string();
    }
    // _splittag
    let full_url = u.clone();
    let without_tag = match u.rfind('#') {
        Some(i) => u[..i].to_string(),
        None => u.clone(),
    };
    // _splittype
    let cut = without_tag.find(['/', ':']);
    let (typ, rest) = match cut {
        Some(i) if i > 0 && without_tag.as_bytes()[i] == b':' => (
            without_tag[..i].to_lowercase(),
            without_tag[i + 1..].to_string(),
        ),
        _ => {
            return Err(format!(
                "ValueError: unknown url type: {}",
                pycompat::str_repr(&full_url)
            ));
        }
    };
    // _splithost
    let (host, selector) = match rest.strip_prefix("//") {
        Some(after) => {
            let end = after.find(['/', '#', '?']).unwrap_or(after.len());
            let host = after[..end].to_string();
            let mut path = after[end..].to_string();
            if !path.is_empty() && !path.starts_with('/') {
                path = format!("/{path}");
            }
            (unquote(&host), path)
        }
        None => (String::new(), rest),
    };
    Ok(Req {
        full_url: without_tag,
        typ,
        host,
        selector,
    })
}

/// `getproxies_environment()`.
fn env_proxies() -> Vec<(String, String)> {
    let mut proxies: Vec<(String, String)> = Vec::new();
    let set = |p: &mut Vec<(String, String)>, k: String, v: String| {
        if let Some(slot) = p.iter_mut().find(|(n, _)| *n == k) {
            slot.1 = v;
        } else {
            p.push((k, v));
        }
    };
    let vars: Vec<(String, String)> = std::env::vars_os()
        .map(|(k, v)| {
            (
                k.to_string_lossy().into_owned(),
                v.to_string_lossy().into_owned(),
            )
        })
        .collect();
    for (name, value) in &vars {
        let lower = name.to_lowercase();
        if !value.is_empty() && lower.ends_with("_proxy") {
            set(
                &mut proxies,
                lower[..lower.len() - 6].to_string(),
                value.clone(),
            );
        }
    }
    if vars.iter().any(|(k, _)| k == "REQUEST_METHOD") {
        proxies.retain(|(k, _)| k != "http");
    }
    for (name, value) in &vars {
        if name.ends_with("_proxy") {
            let lower = name.to_lowercase();
            let key = lower[..lower.len() - 6].to_string();
            if value.is_empty() {
                proxies.retain(|(k, _)| *k != key);
            } else {
                set(&mut proxies, key, value.clone());
            }
        }
    }
    proxies
}

/// `_splitport(host)`.
fn split_port(host: &str) -> (&str, Option<&str>) {
    if let Some(i) = host.rfind(':') {
        let port = &host[i + 1..];
        if port.bytes().all(|b| b.is_ascii_digit()) {
            return (&host[..i], Some(port));
        }
    }
    (host, None)
}

/// `proxy_bypass_environment(host)`.
fn bypass(host: &str, proxies: &[(String, String)]) -> bool {
    let Some((_, no_proxy)) = proxies.iter().find(|(k, _)| k == "no") else {
        return false;
    };
    if no_proxy == "*" {
        return true;
    }
    let host = host.to_lowercase();
    let (hostonly, _) = split_port(&host);
    for name in no_proxy.split(',') {
        let name = py_strip(name);
        if name.is_empty() {
            continue;
        }
        let name = name.trim_start_matches('.').to_lowercase();
        if hostonly == name || host == name {
            return true;
        }
        let dotted = format!(".{name}");
        if hostonly.ends_with(&dotted) || host.ends_with(&dotted) {
            return true;
        }
    }
    false
}

/// `_parse_proxy(proxy)`: (scheme, hostport).
fn parse_proxy(proxy: &str) -> (Option<String>, String) {
    let (scheme, rest) = match proxy.find(['/', ':']) {
        Some(i) if i > 0 && proxy.as_bytes()[i] == b':' && proxy[i + 1..].starts_with("//") => {
            (Some(proxy[..i].to_lowercase()), &proxy[i + 3..])
        }
        _ => (None, proxy),
    };
    let authority = match rest.find('/') {
        Some(i) => &rest[..i],
        None => rest,
    };
    let hostport = match authority.rfind('@') {
        Some(i) => &authority[i + 1..],
        None => authority,
    };
    (scheme, hostport.to_string())
}

/// http.client's `_get_hostport`.
fn host_port(hostport: &str, default: u16) -> Result<(String, u16), String> {
    let i = hostport.rfind(':');
    let j = hostport.rfind(']');
    let (mut host, port) = match i {
        Some(i) if j.is_none_or(|j| i > j) => {
            let p = &hostport[i + 1..];
            let port = if p.is_empty() {
                default
            } else {
                match super::obj::parse_int(p) {
                    Some(n) if (0..=65535).contains(&n) => n as u16,
                    Some(_) => {
                        return Err(
                            "OverflowError: getsockaddrarg: port must be 0-65535.".to_string()
                        );
                    }
                    None => {
                        return Err(format!("http.client.InvalidURL: nonnumeric port: '{p}'"));
                    }
                }
            };
            (hostport[..i].to_string(), port)
        }
        _ => (hostport.to_string(), default),
    };
    if host.starts_with('[') && host.ends_with(']') && host.len() >= 2 {
        host = host[1..host.len() - 1].to_string();
    }
    if let Some(bad) = host.chars().find(|c| (*c as u32) <= 0x20 || *c == '\x7f') {
        return Err(format!(
            "http.client.InvalidURL: URL can't contain control characters. {} (found at least {})",
            pycompat::str_repr(&host),
            pycompat::str_repr(&bad.to_string())
        ));
    }
    Ok((host, port))
}

fn gai_error(e: &std::io::Error) -> String {
    let text = e.to_string();
    let reason = text
        .strip_prefix("failed to lookup address information: ")
        .unwrap_or(&text)
        .to_string();
    let code = match reason.as_str() {
        "Name or service not known" => -2,
        "Temporary failure in name resolution" => -3,
        "Non-recoverable failure in name resolution" => -4,
        "No address associated with hostname" => -5,
        "ai_family not supported" => -6,
        "Servname not supported for ai_socktype" => -8,
        "Address family for hostname not supported" => -9,
        "Memory allocation failure" => -10,
        "System error" => -11,
        _ => 0,
    };
    if code == 0 {
        reason
    } else {
        format!("[Errno {code}] {reason}")
    }
}

fn timeout_duration(timeout: f64) -> Result<Option<Duration>, String> {
    if timeout.is_nan() {
        return Err("ValueError: Invalid value NaN (not a number)".into());
    }
    if timeout < 0.0 {
        return Err("ValueError: Timeout value out of range".into());
    }
    if timeout > 9.2e9 {
        return Err("OverflowError: timestamp out of range for C PyTime_t".into());
    }
    Ok(Some(Duration::from_secs_f64(timeout)))
}

/// `socket.create_connection((host, port), timeout)`; `Err` is a Python error string where
/// URLError wraps OSErrors.
fn connect(host: &str, port: u16, timeout: f64) -> Result<TcpStream, String> {
    let addrs: Vec<SocketAddr> = match (host, port).to_socket_addrs() {
        Ok(a) => a.collect(),
        Err(e) => return Err(url_error(gai_error(&e))),
    };
    let dur = timeout_duration(timeout)?;
    let mut first: Option<String> = None;
    for addr in addrs {
        let attempt = match dur {
            Some(d) if d.is_zero() => {
                first.get_or_insert_with(|| url_error("[Errno 115] Operation now in progress"));
                continue;
            }
            Some(d) => TcpStream::connect_timeout(&addr, d),
            None => TcpStream::connect(addr),
        };
        match attempt {
            Ok(s) => {
                let _ = s.set_read_timeout(dur);
                let _ = s.set_write_timeout(dur);
                return Ok(s);
            }
            Err(e) => {
                let text = if e.kind() == std::io::ErrorKind::TimedOut {
                    "timed out".to_string()
                } else {
                    errno_text(&e)
                };
                first.get_or_insert_with(|| url_error(text));
            }
        }
    }
    Err(first.unwrap_or_else(|| url_error("getaddrinfo returns an empty list")))
}

fn read_error(e: &std::io::Error) -> String {
    if matches!(
        e.kind(),
        std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
    ) {
        "TimeoutError: timed out".to_string()
    } else {
        format!("OSError: {}", errno_text(e))
    }
}

/// Status code, reason phrase and headers of a response.
type StatusAndHeaders = (u16, String, Vec<(String, String)>);

struct Resp {
    status: u16,
    reason: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

fn header<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
}

fn read_status_and_headers(reader: &mut BufReader<TcpStream>) -> Result<StatusAndHeaders, String> {
    let mut line = Vec::new();
    let n = reader
        .read_until(b'\n', &mut line)
        .map_err(|e| url_error(errno_text(&e)))?;
    if n == 0 {
        return Err(url_error("Remote end closed connection without response"));
    }
    let text = String::from_utf8_lossy(&line).into_owned();
    let trimmed = text.trim_end_matches(['\r', '\n']);
    let mut parts = trimmed.splitn(3, ' ');
    let version = parts.next().unwrap_or("");
    let code = parts.next().unwrap_or("");
    let reason = parts.next().unwrap_or("").to_string();
    if !version.starts_with("HTTP/") {
        return Err(format!(
            "{URL_ERROR}: <urlopen error {}>",
            pycompat::str_repr(&text)
        ));
    }
    let status: u16 = match code.parse() {
        Ok(c) if (100..=999).contains(&c) && code.len() == 3 => c,
        _ => {
            return Err(format!(
                "{URL_ERROR}: <urlopen error {}>",
                pycompat::str_repr(&text)
            ));
        }
    };
    let mut headers = Vec::new();
    loop {
        let mut h = Vec::new();
        let n = reader
            .read_until(b'\n', &mut h)
            .map_err(|e| url_error(errno_text(&e)))?;
        if n == 0 {
            break;
        }
        let hs = String::from_utf8_lossy(&h).into_owned();
        let hs = hs.trim_end_matches(['\r', '\n']);
        if hs.is_empty() {
            break;
        }
        if let Some((k, v)) = hs.split_once(':') {
            headers.push((k.trim().to_string(), v.trim().to_string()));
        }
    }
    Ok((status, reason, headers))
}

fn read_body(
    reader: &mut BufReader<TcpStream>,
    headers: &[(String, String)],
    method: &str,
    status: u16,
) -> Result<Vec<u8>, String> {
    let mut body = Vec::new();
    if method == "HEAD" || status == 204 || status == 304 || (100..200).contains(&status) {
        return Ok(body);
    }
    if header(headers, "Transfer-Encoding").is_some_and(|v| v.eq_ignore_ascii_case("chunked")) {
        loop {
            let mut line = Vec::new();
            reader
                .read_until(b'\n', &mut line)
                .map_err(|e| read_error(&e))?;
            let s = String::from_utf8_lossy(&line).into_owned();
            let size_text = s.split(';').next().unwrap_or("").trim();
            let size = usize::from_str_radix(size_text, 16).map_err(|_| {
                format!(
                    "http.client.IncompleteRead: IncompleteRead({} bytes read)",
                    body.len()
                )
            })?;
            if size == 0 {
                let mut trailer = Vec::new();
                loop {
                    trailer.clear();
                    let n = reader
                        .read_until(b'\n', &mut trailer)
                        .map_err(|e| read_error(&e))?;
                    if n == 0 || trailer == b"\r\n" || trailer == b"\n" {
                        break;
                    }
                }
                return Ok(body);
            }
            let start = body.len();
            body.resize(start + size, 0);
            reader
                .read_exact(&mut body[start..])
                .map_err(|e| read_error(&e))?;
            let mut crlf = Vec::new();
            reader
                .read_until(b'\n', &mut crlf)
                .map_err(|e| read_error(&e))?;
        }
    }
    if let Some(len) = header(headers, "Content-Length").and_then(|v| v.parse::<usize>().ok()) {
        let mut chunk = vec![0u8; len];
        let mut got = 0;
        while got < len {
            let n = reader.read(&mut chunk[got..]).map_err(|e| read_error(&e))?;
            if n == 0 {
                return Err(format!(
                    "http.client.IncompleteRead: IncompleteRead({got} bytes read, {} more expected)",
                    len - got
                ));
            }
            got += n;
        }
        return Ok(chunk);
    }
    reader.read_to_end(&mut body).map_err(|e| read_error(&e))?;
    Ok(body)
}

/// One request on a fresh connection; returns the parsed response.
fn exchange(
    stream: TcpStream,
    request_line_target: &str,
    method: &str,
    host_header: &str,
    data: Option<(&[u8], &str)>,
) -> Result<Resp, String> {
    let line = format!("{method} {request_line_target} HTTP/1.1");
    if let Some((pos, c)) = line.chars().enumerate().find(|(_, c)| !c.is_ascii()) {
        return Err(format!(
            "UnicodeEncodeError: 'ascii' codec can't encode character {} in position {pos}: ordinal not in range(128)",
            pycompat::str_repr(&c.to_string())
        ));
    }
    let mut head = format!("{line}\r\nAccept-Encoding: identity\r\n");
    if let Some((body, _)) = data {
        head.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    head.push_str(&format!(
        "Host: {host_header}\r\nUser-Agent: Python-urllib/3.14\r\n"
    ));
    if let Some((_, ctype)) = data {
        head.push_str(&format!("Content-Type: {ctype}\r\n"));
    }
    head.push_str("Connection: close\r\n\r\n");
    let mut payload: Vec<u8> = head.into_bytes();
    if let Some((body, _)) = data {
        payload.extend_from_slice(body);
    }
    let mut writer = stream.try_clone().map_err(|e| url_error(errno_text(&e)))?;
    writer
        .write_all(&payload)
        .map_err(|e| url_error(errno_text(&e)))?;
    let mut reader = BufReader::new(stream);
    let (status, reason, headers) = read_status_and_headers(&mut reader)?;
    let body = read_body(&mut reader, &headers, method, status)?;
    Ok(Resp {
        status,
        reason,
        headers,
        body,
    })
}

fn validate_target(target: &str) -> Result<(), String> {
    if let Some(bad) = target.chars().find(|c| (*c as u32) <= 0x20 || *c == '\x7f') {
        return Err(format!(
            "http.client.InvalidURL: URL can't contain control characters. {} (found at least {})",
            pycompat::str_repr(target),
            pycompat::str_repr(&bad.to_string())
        ));
    }
    Ok(())
}

/// `urlopen(url, data, timeout).read()`. `data` is `(body, content type)` for a POST.
pub fn urlopen(url: &str, data: Option<(&[u8], &str)>, timeout: f64) -> Result<Vec<u8>, String> {
    let mut url = url.to_string();
    let mut data = data;
    let mut visited: Vec<String> = Vec::new();
    loop {
        let req = parse_request(&url)?;
        let resp = open_once(&req, data, timeout)?;
        let resp = match resp {
            Opened::Body(b) => return Ok(b),
            Opened::Http(r) => r,
        };
        let method = if data.is_some() { "POST" } else { "GET" };
        let code = resp.status;
        let redirect = matches!(code, 301 | 302 | 303 | 307 | 308);
        let location = header(&resp.headers, "location").or_else(|| header(&resp.headers, "uri"));
        if redirect && let Some(loc) = location {
            let allowed = (method == "GET") || (method == "POST" && matches!(code, 301..=303));
            if !allowed {
                return Err(format!(
                    "urllib.error.HTTPError: HTTP Error {code}: {}",
                    resp.reason
                ));
            }
            let new_url = join_url(&req.full_url, loc);
            let count = visited.iter().filter(|u| **u == new_url).count();
            if count >= 4 || visited.len() >= 10 {
                return Err(format!(
                    "urllib.error.HTTPError: HTTP Error {code}: The HTTP server returned a redirect error that would lead to an infinite loop.\nThe last 30x error message was:\n{}",
                    resp.reason
                ));
            }
            visited.push(new_url.clone());
            url = new_url;
            data = None;
            continue;
        }
        return Err(format!(
            "urllib.error.HTTPError: HTTP Error {code}: {}",
            resp.reason
        ));
    }
}

enum Opened {
    Body(Vec<u8>),
    Http(Resp),
}

fn join_url(base: &str, loc: &str) -> String {
    if loc.contains("://") {
        return loc.to_string();
    }
    let scheme_end = base.find("://").map_or(0, |i| i + 3);
    let host_end = base[scheme_end..]
        .find('/')
        .map_or(base.len(), |i| scheme_end + i);
    if loc.starts_with('/') {
        format!("{}{loc}", &base[..host_end])
    } else {
        let dir_end = base
            .rfind('/')
            .filter(|&i| i >= host_end)
            .map_or(base.len(), |i| i + 1);
        let prefix = &base[..dir_end];
        if dir_end == base.len() && host_end == base.len() {
            format!("{prefix}/{loc}")
        } else {
            format!("{prefix}{loc}")
        }
    }
}

fn open_once(req: &Req, data: Option<(&[u8], &str)>, timeout: f64) -> Result<Opened, String> {
    match req.typ.as_str() {
        "http" | "https" => {}
        "data" => return data_url(&req.full_url).map(Opened::Body),
        "file" => return file_url(req).map(Opened::Body),
        other => return Err(url_error(format!("unknown url type: {other}"))),
    }
    if req.host.is_empty() {
        return Err(url_error("no host given"));
    }
    let proxies = env_proxies();
    let proxy = proxies
        .iter()
        .find(|(k, _)| *k == req.typ)
        .map(|(_, v)| v.clone())
        .filter(|_| !bypass(&req.host, &proxies));
    let method = if data.is_some() { "POST" } else { "GET" };
    let resp = match (req.typ.as_str(), proxy) {
        ("http", Some(proxy)) => {
            let (ptype, hostport) = parse_proxy(&proxy);
            if ptype.as_deref().is_some_and(|t| t != "http") {
                return Err(url_error("https proxies are not supported by this build"));
            }
            let (host, port) = host_port(&hostport, 80)?;
            validate_target(&req.full_url)?;
            let stream = connect(&host, port, timeout)?;
            exchange(stream, &req.full_url, method, &req.host, data)?
        }
        ("http", None) => {
            let (host, port) = host_port(&req.host, 80)?;
            let target = if req.selector.is_empty() {
                "/"
            } else {
                &req.selector
            };
            validate_target(target)?;
            let stream = connect(&host, port, timeout)?;
            exchange(stream, target, method, &req.host, data)?
        }
        (_, Some(proxy)) => {
            // https through an http proxy: CONNECT tunnel first.
            let (_, hostport) = parse_proxy(&proxy);
            let (host, port) = host_port(&hostport, 80)?;
            let stream = connect(&host, port, timeout)?;
            let (thost, tport) = host_port(&req.host, 443)?;
            let tunnel =
                format!("CONNECT {thost}:{tport} HTTP/1.1\r\nHost: {thost}:{tport}\r\n\r\n");
            let mut writer = stream.try_clone().map_err(|e| url_error(errno_text(&e)))?;
            writer
                .write_all(tunnel.as_bytes())
                .map_err(|e| url_error(errno_text(&e)))?;
            let mut reader = BufReader::new(stream);
            let (code, reason, _) = read_status_and_headers(&mut reader)?;
            if code != 200 {
                return Err(url_error(format!(
                    "Tunnel connection failed: {code} {}",
                    reason.trim()
                )));
            }
            return Err(url_error("TLS is not supported by this build"));
        }
        (_, None) => {
            let (host, port) = host_port(&req.host, 443)?;
            connect(&host, port, timeout)?;
            return Err(url_error("TLS is not supported by this build"));
        }
    };
    if (200..300).contains(&resp.status) {
        Ok(Opened::Body(resp.body))
    } else {
        Ok(Opened::Http(resp))
    }
}

fn data_url(url: &str) -> Result<Vec<u8>, String> {
    let rest = url.split_once(':').map_or("", |(_, r)| r);
    let Some((mediatype, payload)) = rest.split_once(',') else {
        return Err("ValueError: data error: no comma in the URL".into());
    };
    let is_b64 = mediatype.ends_with(";base64");
    let raw = unquote(payload);
    if is_b64 {
        decode_base64(raw.as_bytes())
    } else {
        Ok(raw.into_bytes())
    }
}

/// `base64.decodebytes` (binascii's non-strict `a2b_base64`): characters outside the
/// alphabet are skipped, `=` only counts at the end.
fn decode_base64(input: &[u8]) -> Result<Vec<u8>, String> {
    let val = |c: u8| -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => u32::from(c - b'A'),
            b'a'..=b'z' => u32::from(c - b'a') + 26,
            b'0'..=b'9' => u32::from(c - b'0') + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        })
    };
    let mut data = Vec::new();
    let mut pads = 0usize;
    for &c in input {
        if c == b'=' {
            pads += 1;
        } else if let Some(v) = val(c) {
            data.push(v);
            pads = 0;
        }
    }
    let q = data.len() % 4;
    if q == 1 {
        return Err(format!(
            "binascii.Error: Invalid base64-encoded string: number of data characters ({}) cannot be 1 more than a multiple of 4",
            data.len()
        ));
    }
    if q != 0 && q + pads < 4 {
        return Err("binascii.Error: Incorrect padding".into());
    }
    let mut out = Vec::new();
    for chunk in data.chunks(4) {
        let mut acc = 0u32;
        for (i, &v) in chunk.iter().enumerate() {
            acc |= v << (18 - 6 * i);
        }
        let bytes = acc.to_be_bytes();
        out.extend_from_slice(&bytes[1..chunk.len()]);
    }
    Ok(out)
}

fn file_url(req: &Req) -> Result<Vec<u8>, String> {
    let host = req.host.to_lowercase();
    if !host.is_empty() && host != "localhost" && host != "127.0.0.1" {
        return Err(url_error("file:// scheme is supported only on localhost"));
    }
    let path = unquote(&req.selector);
    match std::fs::read(&path) {
        Ok(b) => Ok(b),
        Err(e) => Err(url_error(format!(
            "{}: {}",
            errno_text(&e),
            pycompat::str_repr(&path)
        ))),
    }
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
    fn request_parsing_matches_urllib() {
        let Err(e) = parse_request("a.b.c/metrics") else {
            panic!("must fail")
        };
        assert_eq!(e, "ValueError: unknown url type: 'a.b.c/metrics'");
        let Ok(r) = parse_request("<URL: HTTP://h:1/x#frag >") else {
            panic!("parses")
        };
        assert_eq!(
            (r.typ.as_str(), r.host.as_str(), r.selector.as_str()),
            ("http", "h:1", "/x")
        );
    }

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
