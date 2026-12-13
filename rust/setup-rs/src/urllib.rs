//! `urllib.request.urlopen` for the plain-HTTP requests setup.py makes: proxies
//! from the environment exactly as `getproxies_environment` and
//! `proxy_bypass_environment` read them, the request line and headers
//! http.client writes, redirects as `HTTPRedirectHandler` follows them, and the
//! `str()` of the errors it raises.

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

use crate::pyrt::{self, errno_text};

/// `urllib.request.getproxies_environment()`: scheme -> proxy URL.
pub fn getproxies_environment() -> Vec<(String, String)> {
    let vars: Vec<(String, String)> = std::env::vars_os()
        .map(|(k, v)| {
            (
                k.to_string_lossy().into_owned(),
                v.to_string_lossy().into_owned(),
            )
        })
        .collect();
    let mut proxies: Vec<(String, String)> = Vec::new();
    let set = |p: &mut Vec<(String, String)>, k: String, v: String| {
        if let Some(e) = p.iter_mut().find(|(n, _)| *n == k) {
            e.1 = v;
        } else {
            p.push((k, v));
        }
    };
    for (name, value) in &vars {
        let lname = name.to_lowercase();
        if !value.is_empty() && lname.ends_with("_proxy") {
            set(
                &mut proxies,
                lname[..lname.len() - 6].to_string(),
                value.clone(),
            );
        }
    }
    if vars.iter().any(|(k, _)| k == "REQUEST_METHOD") {
        proxies.retain(|(k, _)| k != "http");
    }
    for (name, value) in &vars {
        if name.ends_with("_proxy") {
            let lname = name.to_lowercase();
            let key = lname[..lname.len() - 6].to_string();
            if !value.is_empty() {
                set(&mut proxies, key, value.clone());
            } else {
                proxies.retain(|(k, _)| *k != key);
            }
        }
    }
    proxies
}

/// `urllib.request.proxy_bypass_environment(host, proxies)`; `host` may carry a port.
pub fn proxy_bypass_environment(host: &str, proxies: &[(String, String)]) -> bool {
    let Some((_, no_proxy)) = proxies.iter().find(|(k, _)| k == "no") else {
        return false;
    };
    if no_proxy == "*" {
        return true;
    }
    let host = host.to_lowercase();
    let hostonly = splitport(&host).0;
    for name in no_proxy.split(',') {
        let name = pyrt::strip(name);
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

/// `urllib.parse._splitport`: `host:digits` -> (host, Some(port)).
fn splitport(host: &str) -> (String, Option<String>) {
    if let Some(i) = host.rfind(':') {
        let (h, p) = (&host[..i], &host[i + 1..]);
        if p.chars().all(|c| c.is_ascii_digit()) {
            return (
                h.to_string(),
                if p.is_empty() {
                    None
                } else {
                    Some(p.to_string())
                },
            );
        }
    }
    (host.to_string(), None)
}

/// The parts of a URL urllib routes on.
struct Target {
    scheme: String,
    /// `req.host`: netloc without userinfo (may include the port).
    host: String,
    selector: String,
}

fn parse(url: &str) -> Result<Target, String> {
    let Some(i) = url.find(':') else {
        return Err(format!("unknown url type: {}", pycompat::str_repr(url)));
    };
    let scheme = url[..i].to_lowercase();
    let rest = &url[i + 1..];
    let Some(rest) = rest.strip_prefix("//") else {
        return Err("<urlopen error no host given>".to_string());
    };
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let netloc = &rest[..end];
    let mut selector = rest[end..].to_string();
    if let Some(h) = selector.find('#') {
        selector.truncate(h);
    }
    let host = netloc.rsplit('@').next().unwrap_or("").to_string();
    if host.is_empty() {
        return Err("<urlopen error no host given>".into());
    }
    Ok(Target {
        scheme,
        host,
        selector,
    })
}

/// (connect host, port) of `host[:port]`, brackets removed.
fn host_port(host: &str, default: u16) -> Result<(String, u16), String> {
    let (h, p) = if let Some(stripped) = host.strip_prefix('[') {
        match stripped.find(']') {
            Some(j) => {
                let h = &stripped[..j];
                let after = &stripped[j + 1..];
                (
                    h.to_string(),
                    after.strip_prefix(':').map(|s| s.to_string()),
                )
            }
            None => (host.to_string(), None),
        }
    } else {
        match host.rfind(':') {
            Some(i) if !host[..i].contains(':') => {
                (host[..i].to_string(), Some(host[i + 1..].to_string()))
            }
            _ => (host.to_string(), None),
        }
    };
    let port = match p.as_deref() {
        None | Some("") => default,
        Some(s) => s
            .parse::<u16>()
            .map_err(|_| format!("nonnumeric port: '{s}'"))?,
    };
    Ok((h, port))
}

fn urlopen_error(reason: &str) -> String {
    format!("<urlopen error {reason}>")
}

fn io_reason(e: &std::io::Error) -> String {
    if e.kind() == std::io::ErrorKind::TimedOut || e.kind() == std::io::ErrorKind::WouldBlock {
        return "timed out".into();
    }
    let (code, text) = errno_text(e);
    if code != 0 {
        return format!("[Errno {code}] {text}");
    }
    // name resolution: "failed to lookup address information: <gai_strerror>"
    let gai = text
        .strip_prefix("failed to lookup address information: ")
        .unwrap_or(&text);
    let n = match gai {
        "Name or service not known" => -2,
        "Temporary failure in name resolution" => -3,
        "Non-recoverable failure in name resolution" => -4,
        "No address associated with hostname" => -5,
        "Address family for hostname not supported" => -9,
        _ => return gai.to_string(),
    };
    format!("[Errno {n}] {gai}")
}

pub struct Response {
    pub status: u16,
    pub reason: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

fn send(
    method: &str,
    url: &str,
    body: Option<&[u8]>,
    content_type: Option<&str>,
    timeout: Duration,
) -> Result<Response, String> {
    let t = parse(url)?;
    if t.scheme != "http" {
        if t.scheme == "https" {
            return Err(urlopen_error("https is not supported by this build"));
        }
        return Err(urlopen_error(&format!("unknown url type: {}", t.scheme)));
    }
    let proxies = getproxies_environment();
    let proxy = proxies
        .iter()
        .find(|(k, _)| k == "http")
        .map(|(_, v)| v.clone());
    let use_proxy = proxy.is_some() && !proxy_bypass_environment(&t.host, &proxies);
    let (connect, selector) = if use_proxy {
        let p = proxy.unwrap_or_default();
        let p = if p.contains("://") {
            p
        } else {
            format!("http://{p}")
        };
        let pt = parse(&p)?;
        (
            host_port(&pt.host, 80)?,
            url.split('#').next().unwrap_or(url).to_string(),
        )
    } else {
        (
            host_port(&t.host, 80)?,
            if t.selector.is_empty() {
                "/".to_string()
            } else {
                t.selector.clone()
            },
        )
    };
    let addrs: Vec<_> = (connect.0.as_str(), connect.1)
        .to_socket_addrs()
        .map_err(|e| urlopen_error(&io_reason(&e)))?
        .collect();
    let mut stream = None;
    let mut last_err = None;
    for a in &addrs {
        match TcpStream::connect_timeout(a, timeout) {
            Ok(s) => {
                stream = Some(s);
                break;
            }
            Err(e) => last_err = Some(e),
        }
    }
    let mut stream = match stream {
        Some(s) => s,
        None => {
            return Err(match last_err {
                Some(e) => urlopen_error(&io_reason(&e)),
                None => urlopen_error("getaddrinfo returns an empty list"),
            });
        }
    };
    let _ = stream.set_read_timeout(Some(timeout));
    let _ = stream.set_write_timeout(Some(timeout));
    let mut req = format!("{method} {selector} HTTP/1.1\r\nAccept-Encoding: identity\r\n");
    if let Some(b) = body {
        req.push_str(&format!(
            "Content-Type: {}\r\nContent-Length: {}\r\n",
            content_type.unwrap_or("application/x-www-form-urlencoded"),
            b.len()
        ));
    }
    req.push_str(&format!(
        "Host: {}\r\nUser-Agent: Python-urllib/3.14\r\nConnection: close\r\n\r\n",
        t.host
    ));
    let mut data = req.into_bytes();
    if let Some(b) = body {
        data.extend_from_slice(b);
    }
    stream
        .write_all(&data)
        .map_err(|e| urlopen_error(&io_reason(&e)))?;
    let mut raw = Vec::new();
    if let Err(e) = stream.read_to_end(&mut raw)
        && raw.is_empty()
    {
        return Err(io_reason(&e));
    }
    parse_response(&raw)
}

fn parse_response(raw: &[u8]) -> Result<Response, String> {
    let Some(head_end) = raw.windows(4).position(|w| w == b"\r\n\r\n") else {
        return Err("Remote end closed connection without response".into());
    };
    let head = String::from_utf8_lossy(&raw[..head_end]).into_owned();
    let mut lines = head.split("\r\n");
    let status_line = lines.next().unwrap_or("");
    let mut parts = status_line.splitn(3, ' ');
    let _version = parts.next();
    let status: u16 = parts
        .next()
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| pycompat::str_repr(status_line))?;
    let reason = parts.next().unwrap_or("").to_string();
    let headers: Vec<(String, String)> = lines
        .filter_map(|l| {
            l.split_once(':')
                .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
        })
        .collect();
    let rest = &raw[head_end + 4..];
    let header = |n: &str| {
        headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(n))
            .map(|(_, v)| v.clone())
    };
    let body = if header("Transfer-Encoding").is_some_and(|v| v.eq_ignore_ascii_case("chunked")) {
        dechunk(rest)
    } else if let Some(n) = header("Content-Length").and_then(|v| v.parse::<usize>().ok()) {
        rest[..n.min(rest.len())].to_vec()
    } else {
        rest.to_vec()
    };
    Ok(Response {
        status,
        reason,
        headers,
        body,
    })
}

fn dechunk(mut b: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    while let Some(i) = b.windows(2).position(|w| w == b"\r\n") {
        let size_line = String::from_utf8_lossy(&b[..i]).into_owned();
        let size = usize::from_str_radix(size_line.split(';').next().unwrap_or("").trim(), 16)
            .unwrap_or(0);
        b = &b[i + 2..];
        if size == 0 || b.len() < size {
            out.extend_from_slice(&b[..size.min(b.len())]);
            break;
        }
        out.extend_from_slice(&b[..size]);
        b = &b[(size + 2).min(b.len())..];
    }
    out
}

/// `urlopen(url or Request(url, data, headers), timeout=...)` and `.read()`.
/// `Err` holds `str(exc)` of what urllib raised.
pub fn urlopen(
    url: &str,
    body: Option<&[u8]>,
    content_type: Option<&str>,
    timeout: Duration,
) -> Result<Vec<u8>, String> {
    let mut url = url.to_string();
    let mut method = if body.is_some() { "POST" } else { "GET" };
    let mut body = body;
    let mut redirects = 0;
    loop {
        let r = send(method, &url, body, content_type, timeout)?;
        if (200..300).contains(&r.status) {
            return Ok(r.body);
        }
        let location = r
            .headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("location") || k.eq_ignore_ascii_case("uri"))
            .map(|(_, v)| v.clone());
        if matches!(r.status, 301 | 302 | 303 | 307 | 308)
            && let Some(loc) = location
        {
            if (r.status == 307 || r.status == 308) && method == "POST" {
                return Err(format!("HTTP Error {}: {}", r.status, r.reason));
            }
            redirects += 1;
            if redirects > 10 {
                return Err(format!(
                    "HTTP Error {}: The HTTP server returned a redirect error that would lead to an infinite loop.\nThe last 30x error message was:\n{}",
                    r.status, r.reason
                ));
            }
            url = urljoin(&url, &loc);
            method = "GET";
            body = None;
            continue;
        }
        return Err(format!("HTTP Error {}: {}", r.status, r.reason));
    }
}

fn urljoin(base: &str, loc: &str) -> String {
    if loc.contains("://") {
        return loc.to_string();
    }
    let Ok(t) = parse(base) else {
        return loc.to_string();
    };
    if loc.starts_with('/') {
        return format!("{}://{}{}", t.scheme, t.host, loc);
    }
    let dir = t.selector.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
    format!("{}://{}{}/{}", t.scheme, t.host, dir, loc)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bypass_rules() {
        let p = vec![
            ("http".to_string(), "http://x:1".to_string()),
            (
                "no".to_string(),
                "example.test, .Lane.TEST:8078".to_string(),
            ),
        ];
        assert!(proxy_bypass_environment("lane.test:8078", &p));
        assert!(proxy_bypass_environment("a.example.test:80", &p));
        assert!(!proxy_bypass_environment("ample.test", &p));
        let star = vec![("no".to_string(), "*".to_string())];
        assert!(proxy_bypass_environment("anything", &star));
        assert!(!proxy_bypass_environment("anything", &[]));
    }

    #[test]
    fn chunked_bodies() {
        assert_eq!(dechunk(b"3\r\nabc\r\n2\r\nde\r\n0\r\n\r\n"), b"abcde");
        let r = parse_response(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nhi!")
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(r.body, b"hi");
    }
}
