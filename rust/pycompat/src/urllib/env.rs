//! Proxy selection: `getproxies()`, `proxy_bypass()`, `_parse_proxy()` (CPython 3.14).
//!
//! The environment is read like `os.environ` (undecodable bytes become surrogates, see
//! [`crate::pystr`]). On macOS, as in CPython, the SystemConfiguration proxy settings
//! (`_scproxy`) are used when no `*_proxy` variable is set.

use super::exc::PyErr;
use super::parse::{splitpasswd, splitport, splittype, splituser};

/// `os.environ` items in environment order.
pub fn environ() -> Vec<(String, String)> {
    std::env::vars_os()
        .map(|(k, v)| (crate::pystr::from_os(&k), crate::pystr::from_os(&v)))
        .collect()
}

fn dict_set(d: &mut Vec<(String, String)>, k: &str, v: &str) {
    match d.iter_mut().find(|(n, _)| n == k) {
        Some(slot) => slot.1 = v.to_string(),
        None => d.push((k.to_string(), v.to_string())),
    }
}

/// `getproxies_environment()` over the given environment.
pub fn getproxies_environment_of(vars: &[(String, String)]) -> Vec<(String, String)> {
    let mut proxies: Vec<(String, String)> = Vec::new();
    let mut environment: Vec<(&str, &str, String)> = Vec::new();
    for (name, value) in vars {
        let chars: Vec<char> = name.chars().collect();
        let n = chars.len();
        if n > 5
            && chars[n - 6] == '_'
            && chars[n - 5..].iter().collect::<String>().to_lowercase() == "proxy"
        {
            let proxy_name: String = chars[..n - 6].iter().collect::<String>().to_lowercase();
            if !value.is_empty() {
                dict_set(&mut proxies, &proxy_name, value);
            }
            environment.push((name, value, proxy_name));
        }
    }
    if vars.iter().any(|(k, _)| k == "REQUEST_METHOD") {
        proxies.retain(|(k, _)| k != "http");
    }
    for (name, value, proxy_name) in environment {
        if name.ends_with("_proxy") {
            if value.is_empty() {
                proxies.retain(|(k, _)| *k != proxy_name);
            } else {
                dict_set(&mut proxies, &proxy_name, value);
            }
        }
    }
    proxies
}

/// `getproxies_environment()`.
pub fn getproxies_environment() -> Vec<(String, String)> {
    getproxies_environment_of(&environ())
}

/// `proxy_bypass_environment(host, proxies)`.
pub fn proxy_bypass_environment(host: &str, proxies: &[(String, String)]) -> bool {
    let Some((_, no_proxy)) = proxies.iter().find(|(k, _)| k == "no") else {
        return false;
    };
    if no_proxy == "*" {
        return true;
    }
    let host = host.to_lowercase();
    let (hostonly, _) = splitport(&host);
    for name in no_proxy.split(',') {
        let name = crate::pyint::strip(name);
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

/// `getproxies()`.
pub fn getproxies() -> Vec<(String, String)> {
    let env = getproxies_environment();
    if !env.is_empty() {
        return env;
    }
    sysconf::proxies()
}

/// `proxy_bypass(host)`.
pub fn proxy_bypass(host: &str) -> bool {
    let env = getproxies_environment();
    if cfg!(target_vendor = "apple") && env.is_empty() {
        return proxy_bypass_macosx_sysconf(host, &sysconf::settings());
    }
    proxy_bypass_environment(host, &env)
}

/// `_scproxy._get_proxy_settings()`.
#[derive(Clone, Debug, Default)]
pub struct ProxySettings {
    pub exclude_simple: bool,
    pub exceptions: Vec<String>,
}

/// `fnmatch.fnmatch(name, pat)` on POSIX (case-sensitive): `*`, `?`, `[seq]`, `[!seq]`.
pub fn fnmatch(name: &str, pat: &str) -> bool {
    fn m(n: &[char], p: &[char]) -> bool {
        match p.first() {
            None => n.is_empty(),
            Some('*') => (0..=n.len()).any(|i| m(&n[i..], &p[1..])),
            Some('?') => !n.is_empty() && m(&n[1..], &p[1..]),
            Some('[') => {
                let close = p.iter().skip(2).position(|&c| c == ']').map(|i| i + 2);
                match (close, n.first()) {
                    (Some(end), Some(&c)) => {
                        let mut set = &p[1..end];
                        let neg = set.first() == Some(&'!');
                        if neg {
                            set = &set[1..];
                        }
                        let mut hit = false;
                        let mut i = 0;
                        while i < set.len() {
                            if i + 2 < set.len() && set[i + 1] == '-' {
                                if set[i] <= c && c <= set[i + 2] {
                                    hit = true;
                                }
                                i += 3;
                            } else {
                                if set[i] == c {
                                    hit = true;
                                }
                                i += 1;
                            }
                        }
                        hit != neg && m(&n[1..], &p[end + 1..])
                    }
                    (None, Some(&c)) => c == '[' && m(&n[1..], &p[1..]),
                    (_, None) => false,
                }
            }
            Some(&c) => n.first() == Some(&c) && m(&n[1..], &p[1..]),
        }
    }
    let n: Vec<char> = name.chars().collect();
    let p: Vec<char> = pat.chars().collect();
    m(&n, &p)
}

/// `_proxy_bypass_macosx_sysconf(host, proxy_settings)`.
pub fn proxy_bypass_macosx_sysconf(host: &str, settings: &ProxySettings) -> bool {
    let (hostonly, _) = splitport(host);
    if !host.contains('.') && settings.exclude_simple {
        return true;
    }
    let ip2num = |s: &str| -> Option<u32> {
        let mut parts: Vec<u32> = Vec::new();
        for p in s.split('.') {
            parts.push(crate::pyint::int_i128(p)? as u32);
        }
        parts.resize(4, 0);
        Some((parts[0] << 24) | (parts[1] << 16) | (parts[2] << 8) | parts[3])
    };
    let host_ip: Option<u32> = hostonly.parse::<std::net::Ipv4Addr>().ok().map(u32::from);
    for value in &settings.exceptions {
        if value.is_empty() {
            continue;
        }
        // re.match(r"(\d+(?:\.\d+)*)(/\d+)?", value)
        let digits_end = value
            .char_indices()
            .take_while(|(_, c)| c.is_ascii_digit() || *c == '.')
            .last()
            .map(|(i, c)| i + c.len_utf8());
        let ip_part = digits_end.map(|e| value[..e].trim_end_matches('.'));
        let is_ip = ip_part.is_some_and(|p| {
            !p.is_empty()
                && p.split('.')
                    .all(|x| !x.is_empty() && x.bytes().all(|b| b.is_ascii_digit()))
        });
        if is_ip && let Some(hip) = host_ip {
            let p = ip_part.unwrap_or("");
            let rest = &value[p.len()..];
            let mask = match rest.strip_prefix('/') {
                Some(m)
                    if !m.is_empty() && m.bytes().take_while(u8::is_ascii_digit).count() > 0 =>
                {
                    let d: String = m.chars().take_while(char::is_ascii_digit).collect();
                    d.parse::<i64>().unwrap_or(-1)
                }
                _ => 8 * (p.matches('.').count() as i64 + 1),
            };
            if !(0..=32).contains(&mask) {
                continue;
            }
            let Some(base) = ip2num(p) else { continue };
            let shift = 32 - mask as u32;
            let (a, b) = if shift >= 32 {
                (0, 0)
            } else {
                (hip >> shift, base >> shift)
            };
            if a == b {
                return true;
            }
        } else if fnmatch(host, value) {
            return true;
        }
    }
    false
}

/// `_parse_proxy(proxy)`: (scheme, user, password, hostport).
pub type ParsedProxy = (Option<String>, Option<String>, Option<String>, String);

pub fn parse_proxy(proxy: &str) -> Result<ParsedProxy, PyErr> {
    let (scheme, r_scheme) = splittype(proxy);
    let (scheme, authority) = if !r_scheme.starts_with('/') {
        (None, proxy.to_string())
    } else {
        if !r_scheme.starts_with("//") {
            return Err(PyErr::value_error(&format!(
                "proxy URL with no authority: {}",
                crate::str_repr(proxy)
            )));
        }
        let end = match r_scheme.find('@') {
            Some(sep) => r_scheme[sep..].find('/').map(|i| i + sep),
            None => r_scheme[2..].find('/').map(|i| i + 2),
        };
        let authority = match end {
            Some(e) if e >= 2 => r_scheme[2..e].to_string(),
            Some(_) => String::new(),
            None => r_scheme[2..].to_string(),
        };
        (scheme, authority)
    };
    let (userinfo, hostport) = splituser(&authority);
    let (user, password) = match userinfo {
        Some(u) => {
            let (user, pw) = splitpasswd(&u);
            (Some(user), pw)
        }
        None => (None, None),
    };
    Ok((scheme, user, password, hostport))
}

#[cfg(not(target_vendor = "apple"))]
mod sysconf {
    pub fn proxies() -> Vec<(String, String)> {
        Vec::new()
    }
    pub fn settings() -> super::ProxySettings {
        super::ProxySettings::default()
    }
}

#[cfg(target_vendor = "apple")]
mod sysconf {
    use core_foundation::array::CFArray;
    use core_foundation::base::{CFType, TCFType};
    use core_foundation::dictionary::CFDictionary;
    use core_foundation::number::CFNumber;
    use core_foundation::string::CFString;
    use system_configuration::dynamic_store::SCDynamicStoreBuilder;

    fn dict() -> Option<CFDictionary<CFString, CFType>> {
        SCDynamicStoreBuilder::new("weightless")
            .build()
            .get_proxies()
    }

    fn get(d: &CFDictionary<CFString, CFType>, key: &str) -> Option<CFType> {
        d.find(CFString::new(key)).map(|v| v.clone())
    }

    fn num(d: &CFDictionary<CFString, CFType>, key: &str) -> Option<i64> {
        get(d, key)?.downcast::<CFNumber>()?.to_i64()
    }

    fn string(d: &CFDictionary<CFString, CFType>, key: &str) -> Option<String> {
        Some(get(d, key)?.downcast::<CFString>()?.to_string())
    }

    /// `_scproxy._get_proxies()`.
    pub fn proxies() -> Vec<(String, String)> {
        let Some(d) = dict() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for (proto, prefix) in [
            ("http", "HTTP"),
            ("https", "HTTPS"),
            ("ftp", "FTP"),
            ("gopher", "Gopher"),
        ] {
            if num(&d, &format!("{prefix}Enable")).unwrap_or(0) == 0 {
                continue;
            }
            let Some(host) = string(&d, &format!("{prefix}Proxy")) else {
                continue;
            };
            let url = match num(&d, &format!("{prefix}Port")) {
                Some(p) if p != 0 => format!("http://{host}:{p}"),
                _ => format!("http://{host}"),
            };
            out.push((proto.to_string(), url));
        }
        out
    }

    /// The strings of an array's CoreFoundation description, `(\n    "a",\n    b\n)`
    /// (reading the elements themselves would need `unsafe`).
    fn parse_description(text: &str) -> Vec<String> {
        let inner = text.trim().trim_start_matches('(').trim_end_matches(')');
        inner
            .lines()
            .map(|l| l.trim().trim_end_matches(','))
            .filter(|l| !l.is_empty())
            .map(|l| {
                let l = l
                    .strip_prefix('"')
                    .and_then(|x| x.strip_suffix('"'))
                    .unwrap_or(l);
                l.replace("\\\"", "\"").replace("\\\\", "\\")
            })
            .collect()
    }

    /// `_scproxy._get_proxy_settings()`.
    pub fn settings() -> super::ProxySettings {
        let Some(d) = dict() else {
            return super::ProxySettings::default();
        };
        let exclude_simple = num(&d, "ExcludeSimpleHostnames").unwrap_or(0) != 0;
        let exceptions = get(&d, "ExceptionsList")
            .and_then(|v| v.downcast::<CFArray>())
            .map(|a| parse_description(&format!("{:?}", a.as_CFType())))
            .unwrap_or_default();
        super::ProxySettings {
            exclude_simple,
            exceptions,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kv(v: &[(&str, &str)]) -> Vec<(String, String)> {
        v.iter()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect()
    }

    #[test]
    fn env_proxies() {
        let p = getproxies_environment_of(&kv(&[
            ("HTTP_PROXY", "http://a"),
            ("http_proxy", "http://b"),
            ("FOO_Proxy", "x"),
            ("NO_PROXY", "lane.test"),
        ]));
        assert_eq!(
            p,
            kv(&[("http", "http://b"), ("foo", "x"), ("no", "lane.test")])
        );
        let cgi = getproxies_environment_of(&kv(&[
            ("HTTP_PROXY", "http://a"),
            ("REQUEST_METHOD", "GET"),
        ]));
        assert!(cgi.is_empty());
        assert!(proxy_bypass_environment("a.lane.test:80", &p));
        assert!(!proxy_bypass_environment("xlane.test", &p));
    }

    #[test]
    fn proxies_parse() {
        let p = |s: &str| parse_proxy(s).unwrap_or_default();
        assert_eq!(p("http://u:p@h:1/x").3, "h:1");
        assert_eq!(p("http://u:p@h:1/x").2.as_deref(), Some("p"));
        assert_eq!(p("127.0.0.1:8080").0, None);
        assert!(parse_proxy("http:/x").is_err());
    }

    #[test]
    fn macos_bypass() {
        let s = ProxySettings {
            exclude_simple: true,
            exceptions: vec!["*.local".into(), "169.254/16".into(), "10.1".into()],
        };
        assert!(proxy_bypass_macosx_sysconf("printer", &s));
        assert!(proxy_bypass_macosx_sysconf("a.local", &s));
        assert!(proxy_bypass_macosx_sysconf("169.254.3.4", &s));
        assert!(proxy_bypass_macosx_sysconf("10.1.2.3", &s));
        assert!(!proxy_bypass_macosx_sysconf("10.2.2.3", &s));
        assert!(fnmatch("abc", "a[a-c]c") && !fnmatch("abc", "a[!b]c"));
    }
}
