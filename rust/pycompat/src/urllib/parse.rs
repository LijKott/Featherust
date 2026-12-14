//! The parts of `urllib.parse` that urllib.request and http.client use (CPython 3.14).

use super::exc::PyErr;
use crate::pyint;

const SCHEME_CHARS: &str = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789+-.";
const USES_RELATIVE: &[&str] = &[
    "", "ftp", "http", "gopher", "nntp", "imap", "wais", "file", "https", "shttp", "mms",
    "prospero", "rtsp", "rtsps", "rtspu", "sftp", "svn", "svn+ssh", "ws", "wss",
];
const USES_NETLOC: &[&str] = &[
    "",
    "ftp",
    "http",
    "gopher",
    "nntp",
    "telnet",
    "imap",
    "wais",
    "file",
    "mms",
    "https",
    "shttp",
    "snews",
    "prospero",
    "rtsp",
    "rtsps",
    "rtspu",
    "rsync",
    "svn",
    "svn+ssh",
    "sftp",
    "nfs",
    "git",
    "git+ssh",
    "ws",
    "wss",
    "itms-services",
];
const USES_PARAMS: &[&str] = &[
    "", "ftp", "hdl", "prospero", "http", "imap", "https", "shttp", "rtsp", "rtsps", "rtspu",
    "sip", "sips", "mms", "sftp", "tel",
];

/// `unwrap(url)`: `<URL:type://host/path>` -> `type://host/path`.
pub fn unwrap(url: &str) -> String {
    let mut u = pyint::strip(url).to_string();
    if u.starts_with('<') && u.ends_with('>') && u.chars().count() >= 2 {
        u = pyint::strip(&u[1..u.len() - 1]).to_string();
    }
    if let Some(rest) = u.strip_prefix("URL:") {
        u = pyint::strip(rest).to_string();
    }
    u
}

/// `_splittag`: rpartition on `#`.
pub fn splittag(url: &str) -> (String, Option<String>) {
    match url.rfind('#') {
        Some(i) => (url[..i].to_string(), Some(url[i + 1..].to_string())),
        None => (url.to_string(), None),
    }
}

/// `_splittype`: `([^/:]+):(.*)`.
pub fn splittype(url: &str) -> (Option<String>, String) {
    match url.find(['/', ':']) {
        Some(i) if i > 0 && url.as_bytes()[i] == b':' => {
            (Some(url[..i].to_lowercase()), url[i + 1..].to_string())
        }
        _ => (None, url.to_string()),
    }
}

/// `_splithost`: `//([^/#?]*)(.*)`.
pub fn splithost(url: &str) -> (Option<String>, String) {
    match url.strip_prefix("//") {
        Some(rest) => {
            let end = rest.find(['/', '#', '?']).unwrap_or(rest.len());
            let mut path = rest[end..].to_string();
            if !path.is_empty() && !path.starts_with('/') {
                path.insert(0, '/');
            }
            (Some(rest[..end].to_string()), path)
        }
        None => (None, url.to_string()),
    }
}

/// `_splituser`: rpartition on `@`.
pub fn splituser(host: &str) -> (Option<String>, String) {
    match host.rfind('@') {
        Some(i) => (Some(host[..i].to_string()), host[i + 1..].to_string()),
        None => (None, host.to_string()),
    }
}

/// `_splitpasswd`: partition on `:`.
pub fn splitpasswd(user: &str) -> (String, Option<String>) {
    match user.find(':') {
        Some(i) => (user[..i].to_string(), Some(user[i + 1..].to_string())),
        None => (user.to_string(), None),
    }
}

/// `_splitport`: `(.*):([0-9]*)` fullmatch.
pub fn splitport(host: &str) -> (String, Option<String>) {
    if let Some(i) = host.rfind(':') {
        let port = &host[i + 1..];
        if port.bytes().all(|b| b.is_ascii_digit()) {
            let h = host[..i].to_string();
            return (h, (!port.is_empty()).then(|| port.to_string()));
        }
    }
    (host.to_string(), None)
}

/// `_splitattr`: split on `;`.
pub fn splitattr(url: &str) -> (String, Vec<String>) {
    let mut words = url.split(';').map(str::to_string);
    let first = words.next().unwrap_or_default();
    (first, words.collect())
}

/// `_splitvalue`: partition on `=`.
pub fn splitvalue(attr: &str) -> (String, Option<String>) {
    match attr.find('=') {
        Some(i) => (attr[..i].to_string(), Some(attr[i + 1..].to_string())),
        None => (attr.to_string(), None),
    }
}

fn hexval(b: u8) -> Option<u8> {
    (b as char).to_digit(16).map(|d| d as u8)
}

/// `unquote_to_bytes(s)`.
pub fn unquote_to_bytes(s: &str) -> Vec<u8> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let (Some(h), Some(l)) = (hexval(b[i + 1]), hexval(b[i + 2]))
        {
            out.push(h * 16 + l);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    out
}

/// `unquote(s)` (UTF-8, errors='replace'): each run of ASCII is unquoted and decoded on
/// its own; other characters pass through.
pub fn unquote(s: &str) -> String {
    if !s.contains('%') {
        return s.to_string();
    }
    let mut out = String::new();
    let mut run = String::new();
    for c in s.chars() {
        if c.is_ascii() {
            run.push(c);
        } else {
            if !run.is_empty() {
                out.push_str(&String::from_utf8_lossy(&unquote_to_bytes(&run)));
                run.clear();
            }
            out.push(c);
        }
    }
    if !run.is_empty() {
        out.push_str(&String::from_utf8_lossy(&unquote_to_bytes(&run)));
    }
    out
}

/// `quote(s, safe=string.punctuation, encoding='iso-8859-1')`, the quoting
/// `HTTPRedirectHandler` applies to a Location value (decoded as latin-1, so every
/// character fits a byte).
pub fn quote_redirect(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        let n = c as u32;
        if c.is_ascii_alphanumeric() || c.is_ascii_punctuation() {
            out.push(c);
        } else if n < 0x100 {
            out.push_str(&format!("%{n:02X}"));
        } else {
            // Cannot come from a latin-1 header; encode as UTF-8 bytes like errors=...
            let mut buf = [0u8; 4];
            for b in c.encode_utf8(&mut buf).bytes() {
                out.push_str(&format!("%{b:02X}"));
            }
        }
    }
    out
}

/// A `urlsplit` result; `None` components were absent (urlunsplit cares).
#[derive(Clone, Debug, Default)]
pub struct Split {
    pub scheme: Option<String>,
    pub netloc: Option<String>,
    pub path: String,
    pub query: Option<String>,
    pub fragment: Option<String>,
}

fn is_c0_or_space(c: char) -> bool {
    (c as u32) <= 0x20
}

/// `_urlsplit(url, None, True)`.
pub fn urlsplit(url: &str) -> Result<Split, PyErr> {
    let mut url: String = url
        .trim_start_matches(is_c0_or_space)
        .chars()
        .filter(|c| !matches!(c, '\t' | '\r' | '\n'))
        .collect();
    let mut sp = Split::default();
    if let Some(i) = url.find(':')
        && i > 0
        && url.as_bytes()[0].is_ascii_alphabetic()
        && url[..i].chars().all(|c| SCHEME_CHARS.contains(c))
    {
        sp.scheme = Some(url[..i].to_lowercase());
        url = url[i + 1..].to_string();
    }
    if let Some(rest) = url.strip_prefix("//") {
        let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        let netloc = rest[..end].to_string();
        url = rest[end..].to_string();
        if netloc.contains('[') != netloc.contains(']') {
            return Err(PyErr::value_error("Invalid IPv6 URL"));
        }
        if netloc.contains('[') && netloc.contains(']') {
            check_bracketed_netloc(&netloc)?;
        }
        sp.netloc = Some(netloc);
    }
    if let Some(i) = url.find('#') {
        sp.fragment = Some(url[i + 1..].to_string());
        url.truncate(i);
    }
    if let Some(i) = url.find('?') {
        sp.query = Some(url[i + 1..].to_string());
        url.truncate(i);
    }
    if let Some(n) = &sp.netloc {
        check_netloc(n)?;
    }
    sp.path = url;
    Ok(sp)
}

fn check_netloc(netloc: &str) -> Result<(), PyErr> {
    use unicode_normalization::UnicodeNormalization;
    if netloc.is_empty() || netloc.is_ascii() {
        return Ok(());
    }
    let n: String = netloc
        .chars()
        .filter(|c| !matches!(c, '@' | ':' | '#' | '?'))
        .collect();
    let n2: String = n.nfkc().collect();
    if n == n2 {
        return Ok(());
    }
    if n2.contains(['/', '?', '#', '@', ':']) {
        return Err(PyErr::value_error(&format!(
            "netloc '{netloc}' contains invalid characters under NFKC normalization"
        )));
    }
    Ok(())
}

fn check_bracketed_netloc(netloc: &str) -> Result<(), PyErr> {
    let hostport = netloc.rsplit_once('@').map_or(netloc, |(_, h)| h);
    let hostname = match hostport.split_once('[') {
        Some((before, bracketed)) => {
            if !before.is_empty() {
                return Err(PyErr::value_error("Invalid IPv6 URL"));
            }
            let (host, port) = bracketed.split_once(']').unwrap_or((bracketed, ""));
            if !port.is_empty() && !port.starts_with(':') {
                return Err(PyErr::value_error("Invalid IPv6 URL"));
            }
            host
        }
        None => hostport.split(':').next().unwrap_or(""),
    };
    check_bracketed_host(hostname)
}

fn check_bracketed_host(hostname: &str) -> Result<(), PyErr> {
    if hostname.starts_with(['v', 'V']) {
        let rest = &hostname[1..];
        let ok = match rest.split_once('.') {
            Some((hex, tail)) => {
                !hex.is_empty() && hex.bytes().all(|b| b.is_ascii_hexdigit()) && !tail.is_empty()
            }
            None => false,
        };
        if !ok {
            return Err(PyErr::value_error("IPvFuture address is invalid"));
        }
        return Ok(());
    }
    if hostname.parse::<std::net::Ipv4Addr>().is_ok() && ipv4_strict(hostname) {
        return Err(PyErr::value_error("An IPv4 address cannot be in brackets"));
    }
    let ok = match hostname.split_once('%') {
        Some((addr, scope)) => !scope.is_empty() && addr.parse::<std::net::Ipv6Addr>().is_ok(),
        None => hostname.parse::<std::net::Ipv6Addr>().is_ok() || ipv4_strict(hostname),
    };
    if ok {
        Ok(())
    } else {
        Err(PyErr::value_error(&format!(
            "{} does not appear to be an IPv4 or IPv6 address",
            crate::str_repr(hostname)
        )))
    }
}

/// `ipaddress.IPv4Address(s)` accepts it (no leading zeros, four octets).
fn ipv4_strict(s: &str) -> bool {
    let parts: Vec<&str> = s.split('.').collect();
    parts.len() == 4
        && parts.iter().all(|p| {
            !p.is_empty()
                && p.len() <= 3
                && p.bytes().all(|b| b.is_ascii_digit())
                && (p.len() == 1 || !p.starts_with('0'))
                && p.parse::<u16>().is_ok_and(|v| v <= 255)
        })
}

/// `_urlunsplit`.
pub fn urlunsplit_raw(
    scheme: Option<&str>,
    netloc: Option<&str>,
    path: &str,
    query: Option<&str>,
    fragment: Option<&str>,
) -> String {
    let mut url = path.to_string();
    if let Some(n) = netloc {
        if !url.is_empty() && !url.starts_with('/') {
            url.insert(0, '/');
        }
        url = format!("//{n}{url}");
    } else if url.starts_with("//") {
        url = format!("//{url}");
    }
    if let Some(s) = scheme.filter(|s| !s.is_empty()) {
        url = format!("{s}:{url}");
    }
    if let Some(q) = query {
        url = format!("{url}?{q}");
    }
    if let Some(f) = fragment {
        url = format!("{url}#{f}");
    }
    url
}

/// The six parts of `urlparse`, empty strings for absent components.
#[derive(Clone, Debug, Default)]
pub struct Parsed {
    pub scheme: String,
    pub netloc: String,
    pub path: String,
    pub params: String,
    pub query: String,
    pub fragment: String,
}

/// `urlparse(url)`.
pub fn urlparse(url: &str) -> Result<Parsed, PyErr> {
    let sp = urlsplit(url)?;
    let scheme = sp.scheme.clone().unwrap_or_default();
    let mut path = sp.path.clone();
    let mut params = String::new();
    if USES_PARAMS.contains(&scheme.as_str()) && path.contains(';') {
        let i = if path.contains('/') {
            let last = path.rfind('/').unwrap_or(0);
            path[last..].find(';').map(|j| j + last)
        } else {
            path.find(';')
        };
        if let Some(i) = i {
            params = path[i + 1..].to_string();
            path.truncate(i);
        }
    }
    Ok(Parsed {
        scheme,
        netloc: sp.netloc.unwrap_or_default(),
        path,
        params,
        query: sp.query.unwrap_or_default(),
        fragment: sp.fragment.unwrap_or_default(),
    })
}

/// `urlunparse(parts)`.
pub fn urlunparse(p: &Parsed) -> String {
    let netloc = if p.netloc.is_empty() {
        if !p.scheme.is_empty()
            && USES_NETLOC.contains(&p.scheme.as_str())
            && (p.path.is_empty() || p.path.starts_with('/'))
        {
            Some("")
        } else {
            None
        }
    } else {
        Some(p.netloc.as_str())
    };
    let mut url = p.path.clone();
    if !p.params.is_empty() {
        url = format!("{url};{}", p.params);
    }
    urlunsplit_raw(
        (!p.scheme.is_empty()).then_some(p.scheme.as_str()),
        netloc,
        &url,
        (!p.query.is_empty()).then_some(p.query.as_str()),
        (!p.fragment.is_empty()).then_some(p.fragment.as_str()),
    )
}

/// `urljoin(base, url)`.
pub fn urljoin(base: &str, url: &str) -> Result<String, PyErr> {
    if base.is_empty() {
        return Ok(url.to_string());
    }
    if url.is_empty() {
        return Ok(base.to_string());
    }
    let b = urlsplit(base)?;
    let u = urlsplit(url)?;
    let scheme = u.scheme.clone().or(b.scheme.clone());
    let sch = scheme.as_deref().unwrap_or("");
    if scheme != b.scheme || (!sch.is_empty() && !USES_RELATIVE.contains(&sch)) {
        return Ok(url.to_string());
    }
    let mut netloc = u.netloc.clone();
    if sch.is_empty() || USES_NETLOC.contains(&sch) {
        if netloc.as_deref().is_some_and(|n| !n.is_empty()) {
            return Ok(urlunsplit_raw(
                scheme.as_deref(),
                netloc.as_deref(),
                &u.path,
                u.query.as_deref(),
                u.fragment.as_deref(),
            ));
        }
        netloc = b.netloc.clone();
    }
    let (mut query, mut fragment) = (u.query.clone(), u.fragment.clone());
    if u.path.is_empty() {
        if query.is_none() {
            query = b.query.clone();
            if fragment.is_none() {
                fragment = b.fragment.clone();
            }
        }
        return Ok(urlunsplit_raw(
            scheme.as_deref(),
            netloc.as_deref(),
            &b.path,
            query.as_deref(),
            fragment.as_deref(),
        ));
    }
    let mut base_parts: Vec<&str> = b.path.split('/').collect();
    if base_parts.last().is_some_and(|l| !l.is_empty()) {
        base_parts.pop();
    }
    let segments: Vec<&str> = if u.path.starts_with('/') {
        u.path.split('/').collect()
    } else {
        let mut s: Vec<&str> = base_parts;
        s.extend(u.path.split('/'));
        if s.len() > 2 {
            let last = s.len() - 1;
            let mid: Vec<&str> = s[1..last]
                .iter()
                .copied()
                .filter(|x| !x.is_empty())
                .collect();
            let mut out = vec![s[0]];
            out.extend(mid);
            out.push(s[last]);
            out
        } else {
            s
        }
    };
    let mut resolved: Vec<&str> = Vec::new();
    for seg in &segments {
        match *seg {
            ".." => {
                resolved.pop();
            }
            "." => {}
            s => resolved.push(s),
        }
    }
    if segments.last().is_some_and(|l| *l == "." || *l == "..") {
        resolved.push("");
    }
    let joined = resolved.join("/");
    Ok(urlunsplit_raw(
        scheme.as_deref(),
        netloc.as_deref(),
        if joined.is_empty() { "/" } else { &joined },
        query.as_deref(),
        fragment.as_deref(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn j(b: &str, u: &str) -> String {
        urljoin(b, u).unwrap_or_else(|e| e.msg)
    }

    #[test]
    fn urljoin_like_python() {
        assert_eq!(j("http://h/a/b", "../ok/x?y=1"), "http://h/ok/x?y=1");
        assert_eq!(j("http://h/a/b", "?q"), "http://h/a/b?q");
        assert_eq!(j("http://h/a/b", "//x"), "http://x");
        assert_eq!(j("http://h/a/b", "a/./b/../../../ok/."), "http://h/ok/");
        assert_eq!(j("http://h", "x"), "http://h/x");
        assert_eq!(j("http://h/a/b#f", ""), "http://h/a/b#f");
        assert_eq!(j("http://h/a/b", "ftp://x/y"), "ftp://x/y");
        assert_eq!(j("http://h/a//b/c", "d"), "http://h/a/b/d");
    }

    #[test]
    fn splits() {
        assert_eq!(splitport("h:"), ("h".into(), None));
        assert_eq!(splitport("h:80"), ("h".into(), Some("80".into())));
        assert_eq!(splitport("[::1]"), ("[::1]".into(), None));
        assert_eq!(
            splittype("127.0.0.1:80"),
            (Some("127.0.0.1".into()), "80".into())
        );
        assert_eq!(unquote("a%2Eb%zz%C3"), "a.b%zz\u{fffd}");
        assert_eq!(quote_redirect("/a b\u{e9}"), "/a%20b%E9");
        let p = urlparse("/ok/p;a=b?c").unwrap_or_default();
        assert_eq!((p.path.as_str(), p.params.as_str()), ("/ok/p", "a=b"));
        assert_eq!(urlunparse(&p), "/ok/p;a=b?c");
        assert!(urlsplit("http://[::1/x").is_err());
    }
}
