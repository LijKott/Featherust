//! `urllib.request.urlopen(url_or_request, timeout=...).read()` as CPython 3.14 runs it with
//! the default opener: ProxyHandler (proxies from `getproxies()`), HTTPHandler,
//! HTTPSHandler, HTTPRedirectHandler, HTTPErrorProcessor / HTTPDefaultErrorHandler,
//! FTPHandler, FileHandler, DataHandler and UnknownHandler, in their handler order, with
//! http.client underneath ([`client`]), TLS ([`tls`]) and the urllib.parse helpers
//! ([`parse`]). Every failure is the exception Python raises ([`PyErr`]).
//!
//! Not reproduced: FTP beyond the server greeting (login and transfer), and IDNA 2003
//! nameprep for non-ASCII host names (UTS 46 is used; they differ for a few characters
//! such as `ß`).

pub mod client;
pub mod env;
pub mod exc;
pub mod parse;
pub mod ssl_data;
pub mod tls;

pub use exc::PyErr;

use client::{Connection, Failure};
use parse::{splithost, splittag, splittype, unquote, unwrap};

/// `urllib.request.Request`.
#[derive(Clone, Debug)]
struct Request {
    full_url: String,
    fragment: Option<String>,
    typ: String,
    host: String,
    selector: String,
    data: Option<Vec<u8>>,
    headers: Vec<(String, String)>,
    unredirected: Vec<(String, String)>,
    tunnel_host: Option<String>,
    method: Option<String>,
    timeout: f64,
    redirect_dict: Option<Vec<(String, usize)>>,
}

/// `str.capitalize()`.
fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f
            .to_uppercase()
            .chain(c.flat_map(char::to_lowercase))
            .collect(),
        None => String::new(),
    }
}

/// `str.title()`.
fn title(s: &str) -> String {
    let mut out = String::new();
    let mut prev_cased = false;
    for ch in s.chars() {
        if prev_cased {
            out.extend(ch.to_lowercase());
        } else {
            out.extend(ch.to_uppercase());
        }
        prev_cased = ch.is_alphabetic();
    }
    out
}

fn dict_set(d: &mut Vec<(String, String)>, k: &str, v: &str) {
    match d.iter_mut().find(|(n, _)| n == k) {
        Some(slot) => slot.1 = v.to_string(),
        None => d.push((k.to_string(), v.to_string())),
    }
}

impl Request {
    fn new(
        url: &str,
        data: Option<Vec<u8>>,
        headers: &[(String, String)],
        method: Option<&str>,
    ) -> Result<Request, PyErr> {
        let mut r = Request {
            full_url: String::new(),
            fragment: None,
            typ: String::new(),
            host: String::new(),
            selector: String::new(),
            data,
            headers: Vec::new(),
            unredirected: Vec::new(),
            tunnel_host: None,
            method: method.map(str::to_string),
            timeout: 0.0,
            redirect_dict: None,
        };
        let (u, frag) = splittag(&unwrap(url));
        r.full_url = u;
        r.fragment = frag;
        let (typ, rest) = splittype(&r.full_url);
        let Some(typ) = typ else {
            return Err(PyErr::value_error(&format!(
                "unknown url type: {}",
                crate::str_repr(&r.get_full_url())
            )));
        };
        r.typ = typ;
        let (host, selector) = splithost(&rest);
        r.host = host.map(|h| unquote(&h)).unwrap_or_default();
        r.selector = selector;
        for (k, v) in headers {
            dict_set(&mut r.headers, &capitalize(k), v);
        }
        // origin_req_host = request_host(self): urlparse may raise.
        parse::urlparse(&r.get_full_url())?;
        Ok(r)
    }

    fn get_full_url(&self) -> String {
        match &self.fragment {
            Some(f) if !f.is_empty() => format!("{}#{f}", self.full_url),
            _ => self.full_url.clone(),
        }
    }

    fn get_method(&self) -> String {
        match &self.method {
            Some(m) => m.clone(),
            None if self.data.is_some() => "POST".into(),
            None => "GET".into(),
        }
    }

    fn has_header(&self, name: &str) -> bool {
        self.headers.iter().any(|(k, _)| k == name)
            || self.unredirected.iter().any(|(k, _)| k == name)
    }

    fn has_proxy(&self) -> bool {
        self.selector == self.get_full_url()
    }

    fn set_proxy(&mut self, host: &str, typ: &str) {
        if self.typ == "https" && self.tunnel_host.is_none() {
            self.tunnel_host = Some(self.host.clone());
        } else {
            self.typ = typ.to_string();
            self.selector = self.get_full_url();
        }
        self.host = host.to_string();
    }
}

/// What a handler's `<proto>_open` returned.
enum Resp {
    Http(client::Response),
    Bytes(Vec<u8>),
}

impl Resp {
    fn read(&mut self) -> Result<Vec<u8>, PyErr> {
        match self {
            Resp::Http(r) => r.read(),
            Resp::Bytes(b) => Ok(std::mem::take(b)),
        }
    }
}

/// The default `OpenerDirector`.
pub struct Opener {
    proxies: Vec<(String, String)>,
}

const INF_MSG: &str = "The HTTP server returned a redirect error that would lead to an infinite loop.\nThe last 30x error message was:\n";

impl Opener {
    /// `build_opener()`: proxies from `getproxies()` now.
    pub fn new() -> Opener {
        Opener {
            proxies: env::getproxies(),
        }
    }

    /// An opener with explicit proxies (`ProxyHandler(proxies)`).
    pub fn with_proxies(proxies: Vec<(String, String)>) -> Opener {
        Opener { proxies }
    }

    /// `open(url or Request(url, data, headers), timeout).read()`.
    pub fn open_read(
        &self,
        url: &str,
        data: Option<&[u8]>,
        headers: &[(&str, &str)],
        timeout: f64,
    ) -> Result<Vec<u8>, PyErr> {
        let headers: Vec<(String, String)> = headers
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        let mut req = Request::new(url, data.map(<[u8]>::to_vec), &headers, None)?;
        req.timeout = timeout;
        let mut resp = self.open(&mut req)?;
        resp.read()
    }

    fn open(&self, req: &mut Request) -> Result<Resp, PyErr> {
        let protocol = req.typ.clone();
        if protocol == "http" || protocol == "https" {
            self.do_request(req)?;
        }
        let resp = self.open_chain(req)?;
        if protocol == "http" || protocol == "https" {
            return self.http_response(req, resp);
        }
        Ok(resp)
    }

    fn open_chain(&self, req: &mut Request) -> Result<Resp, PyErr> {
        let protocol = req.typ.clone();
        if let Some((_, proxy)) = self.proxies.iter().find(|(k, _)| *k == protocol)
            && let Some(r) = self.proxy_open(req, &proxy.clone())?
        {
            return Ok(r);
        }
        match protocol.as_str() {
            "http" => return self.do_open(req, false).map(Resp::Http),
            "https" => return self.do_open(req, true).map(Resp::Http),
            "ftp" => return ftp_open(req).map(Resp::Bytes),
            "file" => return file_open(req).map(Resp::Bytes),
            "data" => return data_open(req).map(Resp::Bytes),
            _ => {}
        }
        Err(PyErr::url_error_str(&format!(
            "unknown url type: {}",
            req.typ
        )))
    }

    /// `ProxyHandler.proxy_open`.
    fn proxy_open(&self, req: &mut Request, proxy: &str) -> Result<Option<Resp>, PyErr> {
        let orig_type = req.typ.clone();
        let (proxy_type, user, password, hostport) = env::parse_proxy(proxy)?;
        let proxy_type = proxy_type.unwrap_or_else(|| orig_type.clone());
        if !req.host.is_empty() && env::proxy_bypass(&req.host) {
            return Ok(None);
        }
        if let (Some(u), Some(p)) = (&user, &password)
            && !u.is_empty()
            && !p.is_empty()
        {
            let user_pass = format!("{}:{}", unquote(u), unquote(p));
            if let Some(msg) = crate::pystr::utf8_encode_error(&user_pass, "utf-8") {
                return Err(PyErr::simple("UnicodeEncodeError", &msg));
            }
            let creds = base64(user_pass.as_bytes());
            dict_set(
                &mut req.headers,
                "Proxy-authorization",
                &format!("Basic {creds}"),
            );
        }
        let hostport = unquote(&hostport);
        req.set_proxy(&hostport, &proxy_type);
        if orig_type == proxy_type || orig_type == "https" {
            Ok(None)
        } else {
            self.open(req).map(Some)
        }
    }

    /// `AbstractHTTPHandler.do_request_`.
    fn do_request(&self, req: &mut Request) -> Result<(), PyErr> {
        if req.host.is_empty() {
            return Err(PyErr::url_error_str("no host given"));
        }
        if let Some(d) = &req.data {
            let len = d.len();
            if !req.has_header("Content-type") {
                dict_set(
                    &mut req.unredirected,
                    "Content-type",
                    "application/x-www-form-urlencoded",
                );
            }
            if !req.has_header("Content-length") && !req.has_header("Transfer-encoding") {
                dict_set(&mut req.unredirected, "Content-length", &len.to_string());
            }
        }
        let mut sel_host = req.host.clone();
        if req.has_proxy() {
            let (_, sel) = splittype(&req.selector);
            sel_host = splithost(&sel).0.unwrap_or_default();
        }
        if !req.has_header("Host") {
            dict_set(&mut req.unredirected, "Host", &sel_host);
        }
        if !req.has_header("User-agent") {
            dict_set(&mut req.unredirected, "User-agent", "Python-urllib/3.14");
        }
        Ok(())
    }

    /// `AbstractHTTPHandler.do_open`.
    fn do_open(&self, req: &mut Request, https: bool) -> Result<client::Response, PyErr> {
        if req.host.is_empty() {
            return Err(PyErr::url_error_str("no host given"));
        }
        let mut h = Connection::new(&req.host, req.timeout, https)?;
        let mut headers = req.unredirected.clone();
        for (k, v) in &req.headers {
            dict_set(&mut headers, k, v);
        }
        dict_set(&mut headers, "Connection", "close");
        let mut titled: Vec<(String, String)> = Vec::new();
        for (k, v) in &headers {
            dict_set(&mut titled, &title(k), v);
        }
        let mut headers = titled;
        if let Some(th) = req.tunnel_host.clone() {
            let mut tunnel_headers = Vec::new();
            if let Some(i) = headers.iter().position(|(k, _)| k == "Proxy-Authorization") {
                let (k, v) = headers.remove(i);
                tunnel_headers.push((k, v));
            }
            h.set_tunnel(&th, tunnel_headers)?;
        }
        match h.request(
            &req.get_method(),
            &req.selector,
            req.data.as_deref(),
            &headers,
        ) {
            Ok(r) => Ok(r),
            Err(Failure::Request(e)) if client::is_os_error(&e) => Err(PyErr::url_error(&e)),
            Err(Failure::Request(e)) | Err(Failure::Response(e)) => Err(e),
        }
    }

    /// `HTTPErrorProcessor.http_response` and the error handlers it calls.
    fn http_response(&self, req: &mut Request, resp: Resp) -> Result<Resp, PyErr> {
        let Resp::Http(r) = resp else {
            return Ok(resp);
        };
        if (200..300).contains(&r.status) {
            return Ok(Resp::Http(r));
        }
        let code = r.status;
        let msg = r.reason.clone();
        if matches!(code, 301 | 302 | 303 | 307 | 308)
            && let Some(out) = self.http_error_302(req, r, code)?
        {
            return Ok(out);
        }
        Err(PyErr::http_error(code, &msg))
    }

    /// `HTTPRedirectHandler.http_error_302`; `None` when it does not handle the response.
    fn http_error_302(
        &self,
        req: &mut Request,
        mut fp: client::Response,
        code: i64,
    ) -> Result<Option<Resp>, PyErr> {
        let msg = fp.reason.clone();
        let newurl = match client::header(&fp.headers, "location")
            .or_else(|| client::header(&fp.headers, "uri"))
        {
            Some(u) => u.to_string(),
            None => return Ok(None),
        };
        let mut parts = parse::urlparse(&newurl)?;
        if !matches!(parts.scheme.as_str(), "http" | "https" | "ftp" | "") {
            return Err(PyErr::http_error(
                code,
                &format!("{msg} - Redirection to url '{newurl}' is not allowed"),
            ));
        }
        if parts.path.is_empty() && !parts.netloc.is_empty() {
            parts.path = "/".into();
        }
        let newurl = parse::quote_redirect(&parse::urlunparse(&parts));
        let newurl = parse::urljoin(&req.get_full_url(), &newurl)?;
        // redirect_request
        let m = req.get_method();
        if !((matches!(code, 301 | 302 | 303 | 307 | 308) && (m == "GET" || m == "HEAD"))
            || (matches!(code, 301..=303) && m == "POST"))
        {
            return Err(PyErr::http_error(code, &msg));
        }
        let newurl = newurl.replace(' ', "%20");
        let newheaders: Vec<(String, String)> = req
            .headers
            .iter()
            .filter(|(k, _)| {
                let l = k.to_lowercase();
                l != "content-length" && l != "content-type"
            })
            .cloned()
            .collect();
        let mut new = Request::new(
            &newurl,
            None,
            &newheaders,
            Some(if m == "HEAD" { "HEAD" } else { "GET" }),
        )?;
        let mut visited = req.redirect_dict.clone().unwrap_or_default();
        if req.redirect_dict.is_some() {
            let count = visited
                .iter()
                .find(|(u, _)| *u == newurl)
                .map_or(0, |(_, n)| *n);
            if count >= 4 || visited.len() >= 10 {
                return Err(PyErr::http_error(code, &format!("{INF_MSG}{msg}")));
            }
        }
        match visited.iter_mut().find(|(u, _)| *u == newurl) {
            Some(slot) => slot.1 += 1,
            None => visited.push((newurl.clone(), 1)),
        }
        req.redirect_dict = Some(visited.clone());
        new.redirect_dict = Some(visited);
        fp.read()?;
        new.timeout = req.timeout;
        let r = self.open(&mut new);
        // The visited dict is shared between the requests of one chain.
        req.redirect_dict = new.redirect_dict.clone();
        r.map(Some)
    }
}

impl Default for Opener {
    fn default() -> Self {
        Opener::new()
    }
}

fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(char::from(T[((n >> (18 - 6 * i)) & 63) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// `socket.gethostbyname(host)`.
fn gethostbyname(host: &str) -> Result<std::net::Ipv4Addr, PyErr> {
    let hints = dns_lookup::AddrInfoHints {
        socktype: dns_lookup::SockType::Stream.into(),
        address: dns_lookup::AddrFamily::Inet.into(),
        ..Default::default()
    };
    match dns_lookup::getaddrinfo(Some(host), None, Some(hints)) {
        Ok(it) => {
            for a in it.flatten() {
                if let std::net::SocketAddr::V4(v4) = a.sockaddr {
                    return Ok(*v4.ip());
                }
            }
            Err(PyErr::gai(-2, "Name or service not known"))
        }
        Err(e) => {
            let io: std::io::Error = e.into();
            let text = io.to_string();
            let text = text
                .strip_prefix("failed to lookup address information: ")
                .unwrap_or(&text)
                .to_string();
            Err(PyErr::gai(
                crate::oserr::gai_code(&text).unwrap_or(-2),
                &text,
            ))
        }
    }
}

/// `FTPHandler.ftp_open` up to the server greeting.
fn ftp_open(req: &Request) -> Result<Vec<u8>, PyErr> {
    use std::io::BufRead;
    if req.host.is_empty() {
        return Err(PyErr::url_error_str("ftp error: no host given"));
    }
    let (host, port) = parse::splitport(&req.host);
    let port = match port {
        None => "21".to_string(),
        Some(p) => crate::pyint::int_digits(&p).unwrap_or(p),
    };
    let (_user, host) = parse::splituser(&host);
    let host = unquote(&host);
    let ip = gethostbyname(&host).map_err(|e| PyErr::url_error(&e))?;
    let ftp_err = |e: &PyErr| PyErr::url_error_str(&format!("ftp error: {}", e.msg));
    let sock = client::create_connection(&ip.to_string(), &port, req.timeout).map_err(|e| {
        if client::is_os_error(&e) {
            ftp_err(&e)
        } else {
            e
        }
    })?;
    let mut fp = std::io::BufReader::new(sock);
    let mut line = String::new();
    fp.read_line(&mut line)
        .map_err(|e| ftp_err(&PyErr::from_io(&e)))?;
    if line.is_empty() {
        return Err(PyErr::url_error_str("ftp error: "));
    }
    let resp = line.trim_end_matches(['\r', '\n']).to_string();
    Err(PyErr::url_error_str(&format!("ftp error: {resp}")))
}

/// `FileHandler.open_local_file`.
fn file_open(req: &Request) -> Result<Vec<u8>, PyErr> {
    let url = req.get_full_url();
    let sp = parse::urlsplit(&url)?;
    if sp.scheme.as_deref() != Some("file") {
        return Err(PyErr::url_error_str("URL is missing a 'file:' scheme"));
    }
    let authority = sp.netloc.unwrap_or_default();
    let local = authority.is_empty()
        || authority == "localhost"
        || dns_lookup::get_hostname().is_ok_and(|h| h == authority)
        || gethostbyname(&authority).is_ok_and(|ip| {
            [
                "localhost".to_string(),
                dns_lookup::get_hostname().unwrap_or_default(),
            ]
            .iter()
            .any(|n| gethostbyname(n).is_ok_and(|x| x == ip))
        });
    if !local {
        return Err(PyErr::url_error_str(
            "file:// scheme is supported only on localhost",
        ));
    }
    let path = unquote(&sp.path);
    let os = crate::pystr::to_os(&path).map_err(|m| PyErr::simple("UnicodeEncodeError", &m))?;
    match std::fs::read(&os) {
        Ok(b) => Ok(b),
        Err(e) => {
            let inner = PyErr::from_io(&e);
            Err(PyErr {
                class: "urllib.error.URLError".into(),
                msg: format!("<urlopen error {}: {}>", inner.msg, crate::str_repr(&path)),
                repr: format!("URLError({})", inner.repr),
            })
        }
    }
}

/// `DataHandler.data_open`.
fn data_open(req: &Request) -> Result<Vec<u8>, PyErr> {
    let url = req.get_full_url();
    let unpack = || PyErr::value_error("not enough values to unpack (expected 2, got 1)");
    let (_, rest) = url.split_once(':').ok_or_else(unpack)?;
    let (mediatype, data) = rest.split_once(',').ok_or_else(unpack)?;
    if mediatype.chars().any(|c| (c as u32) < 0x20 || c == '\x7f') {
        return Err(PyErr::value_error(
            "Control characters not allowed in data: mediatype",
        ));
    }
    let data = parse::unquote_to_bytes(data);
    if mediatype.ends_with(";base64") {
        return decode_base64(&data);
    }
    Ok(data)
}

/// `base64.decodebytes` (binascii's non-strict `a2b_base64`).
fn decode_base64(input: &[u8]) -> Result<Vec<u8>, PyErr> {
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
        return Err(PyErr::simple(
            "binascii.Error",
            &format!(
                "Invalid base64-encoded string: number of data characters ({}) cannot be 1 more than a multiple of 4",
                data.len()
            ),
        ));
    }
    if q != 0 && q + pads < 4 {
        return Err(PyErr::simple("binascii.Error", "Incorrect padding"));
    }
    let mut out = Vec::new();
    for chunk in data.chunks(4) {
        let mut acc = 0u32;
        for (i, &v) in chunk.iter().enumerate() {
            acc |= v << (18 - 6 * i);
        }
        out.extend_from_slice(&acc.to_be_bytes()[1..chunk.len()]);
    }
    Ok(out)
}

/// The process-wide default opener (`urlopen`'s `_opener`, built on first use).
fn opener() -> &'static Opener {
    static OPENER: std::sync::OnceLock<Opener> = std::sync::OnceLock::new();
    OPENER.get_or_init(Opener::new)
}

/// `urllib.request.urlopen(url, timeout=timeout).read()`.
pub fn urlopen(url: &str, timeout: f64) -> Result<Vec<u8>, PyErr> {
    opener().open_read(url, None, &[], timeout)
}

/// `urlopen(Request(url, data=data, headers=headers), timeout=timeout).read()`.
pub fn urlopen_request(
    url: &str,
    data: Option<&[u8]>,
    headers: &[(&str, &str)],
    timeout: f64,
) -> Result<Vec<u8>, PyErr> {
    opener().open_read(url, data, headers, timeout)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helpers() {
        assert_eq!(base64(b"u:p"), "dTpw");
        assert_eq!(base64(b"us@r:p:w"), "dXNAcjpwOnc=");
        assert_eq!(title("proxy-authorization"), "Proxy-Authorization");
        assert_eq!(capitalize("Content-Type"), "Content-type");
    }
}

#[cfg(test)]
mod ssl_table_tests {
    use super::ssl_data::{LIBS, errors};

    fn name(v: u64, lib: i32, reason: i32) -> Option<&'static str> {
        let t = errors(v);
        t.binary_search_by(|(l, r, _)| (*l, *r).cmp(&(lib, reason)))
            .ok()
            .map(|i| t[i].2)
    }

    #[test]
    fn mnemonics_by_openssl_version() {
        assert!(LIBS.contains(&(20, "SSL")) && LIBS.contains(&(11, "X509")));
        // OpenSSL 3.5 (CPython's _ssl_data_35.h) and 3.0 (_ssl_data_300.h)
        assert_eq!(name(0x3050_0090, 20, 267), Some("WRONG_VERSION_NUMBER"));
        assert_eq!(
            name(0x3050_0090, 20, 294),
            Some("UNEXPECTED_EOF_WHILE_READING")
        );
        assert_eq!(name(0x3050_0090, 20, 313), Some("RECORD_LAYER_FAILURE"));
        assert_eq!(
            name(0x3000_00d0, 20, 134),
            Some("CERTIFICATE_VERIFY_FAILED")
        );
        assert_eq!(name(0x3000_00d0, 20, 313), None);
    }
}
