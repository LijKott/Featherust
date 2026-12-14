//! `posixpath` and `glob` on Python strs (OS strings decoded with surrogateescape, see
//! [`crate::pystr`]): `expanduser` (HOME, else the password database; `~user`), `split`,
//! `join`, `dirname`, `basename`, `glob.glob` and `fnmatch`.

use crate::pystr;
use std::ffi::OsString;
use std::os::unix::ffi::OsStrExt;

fn os(p: &str) -> OsString {
    pystr::to_os(p).unwrap_or_else(|_| OsString::from(p))
}

fn home_of_uid() -> Option<String> {
    let uid = nix::unistd::Uid::current();
    nix::unistd::User::from_uid(uid)
        .ok()
        .flatten()
        .map(|u| pystr::from_os(u.dir.as_os_str()))
}

fn home_of_name(name: &str) -> Result<Option<String>, String> {
    if name.contains('\0') {
        return Err("ValueError: embedded null character".into());
    }
    let bytes = os(name);
    let Ok(name) = std::str::from_utf8(bytes.as_bytes()) else {
        return Ok(None);
    };
    Ok(nix::unistd::User::from_name(name)
        .ok()
        .flatten()
        .map(|u| pystr::from_os(u.dir.as_os_str())))
}

/// `os.path.expanduser(path)`.
pub fn expanduser(path: &str) -> Result<String, String> {
    if !path.starts_with('~') {
        return Ok(path.to_string());
    }
    let i = path[1..].find('/').map_or(path.len(), |i| i + 1);
    let home = if i == 1 {
        match pystr::env("HOME") {
            Some(h) => h,
            None => match home_of_uid() {
                Some(h) => h,
                None => return Ok(path.to_string()),
            },
        }
    } else {
        match home_of_name(&path[1..i])? {
            Some(h) => h,
            None => return Ok(path.to_string()),
        }
    };
    let mut out = home.trim_end_matches('/').to_string();
    out.push_str(&path[i..]);
    if out.is_empty() {
        out.push('/');
    }
    Ok(out)
}

/// `os.path.join(a, b)`.
pub fn join(a: &str, b: &str) -> String {
    if b.starts_with('/') || a.is_empty() {
        return b.to_string();
    }
    let mut out = a.to_string();
    if !out.ends_with('/') {
        out.push('/');
    }
    out.push_str(b);
    out
}

/// `os.path.split(p)`.
pub fn split(p: &str) -> (String, String) {
    let i = p.rfind('/').map_or(0, |i| i + 1);
    let (head, tail) = (&p[..i], &p[i..]);
    let head = if !head.is_empty() && head.chars().any(|c| c != '/') {
        head.trim_end_matches('/')
    } else {
        head
    };
    (head.to_string(), tail.to_string())
}

pub fn dirname(p: &str) -> String {
    split(p).0
}

pub fn basename(p: &str) -> &str {
    p.rfind('/').map_or(p, |i| &p[i + 1..])
}

fn has_magic(p: &str) -> bool {
    p.contains(['*', '?', '['])
}

fn lexists(p: &str) -> bool {
    std::fs::symlink_metadata(os(p)).is_ok()
}

fn isdir(p: &str) -> bool {
    std::fs::metadata(os(p)).is_ok_and(|m| m.is_dir())
}

/// `os.scandir` order, `entry.is_dir()` (following links) when `dironly`.
fn listdir(dir: &str, dironly: bool) -> Vec<String> {
    let arg = if dir.is_empty() { ".".into() } else { os(dir) };
    let Ok(rd) = std::fs::read_dir(arg) else {
        return Vec::new();
    };
    rd.filter_map(Result::ok)
        .filter(|e| !dironly || std::fs::metadata(e.path()).is_ok_and(|m| m.is_dir()))
        .map(|e| pystr::from_os(&e.file_name()))
        .collect()
}

fn glob1(dir: &str, pattern: &str, dironly: bool) -> Vec<String> {
    let pat: Vec<PyChar> = pystr::code_points(pattern).collect();
    let hidden = pattern.starts_with('.');
    listdir(dir, dironly)
        .into_iter()
        .filter(|n| hidden || !n.starts_with('.'))
        .filter(|n| fnmatch(&pystr::code_points(n).collect::<Vec<_>>(), &pat))
        .collect()
}

fn glob0(dir: &str, base: &str) -> Vec<String> {
    if !base.is_empty() {
        if lexists(&join(dir, base)) {
            return vec![base.to_string()];
        }
    } else if isdir(dir) {
        return vec![base.to_string()];
    }
    Vec::new()
}

fn iglob(path: &str, dironly: bool) -> Vec<String> {
    let (dir, base) = split(path);
    if !has_magic(path) {
        if !base.is_empty() {
            if lexists(path) {
                return vec![path.to_string()];
            }
        } else if isdir(&dir) {
            return vec![path.to_string()];
        }
        return Vec::new();
    }
    if dir.is_empty() {
        return glob1("", &base, dironly);
    }
    let dirs = if dir != path && has_magic(&dir) {
        iglob(&dir, true)
    } else {
        vec![dir.clone()]
    };
    let mut out = Vec::new();
    for d in dirs {
        let names = if has_magic(&base) {
            glob1(&d, &base, dironly)
        } else {
            glob0(&d, &base)
        };
        for n in names {
            out.push(join(&d, &n));
        }
    }
    out
}

/// `glob.glob(pattern)` (not recursive, hidden names excluded).
pub fn glob(pattern: &str) -> Vec<String> {
    iglob(pattern, false)
}

/// A Python code point (surrogates included).
type PyChar = u32;

enum Tok {
    Star,
    Any,
    Lit(PyChar),
    /// A character class: negated, its items (single chars and ranges).
    Set(bool, Vec<(PyChar, PyChar)>),
    Never,
}

fn ord(c: PyChar) -> u32 {
    c
}

/// `fnmatch._translate`, as tokens instead of a regex.
fn translate(pat: &[PyChar]) -> Vec<Tok> {
    let n = pat.len();
    let mut res = Vec::new();
    let mut i = 0;
    let is = |c: PyChar, ch: char| c == ch as u32;
    while i < n {
        let c = pat[i];
        i += 1;
        if is(c, '*') {
            res.push(Tok::Star);
            while i < n && is(pat[i], '*') {
                i += 1;
            }
        } else if is(c, '?') {
            res.push(Tok::Any);
        } else if is(c, '[') {
            let mut j = i;
            if j < n && is(pat[j], '!') {
                j += 1;
            }
            if j < n && is(pat[j], ']') {
                j += 1;
            }
            while j < n && !is(pat[j], ']') {
                j += 1;
            }
            if j >= n {
                res.push(Tok::Lit('[' as u32));
                continue;
            }
            // chunks separated by range hyphens
            let mut chunks: Vec<Vec<PyChar>> = Vec::new();
            let stuff = &pat[i..j];
            if !stuff.iter().any(|&c| is(c, '-')) {
                chunks.push(stuff.to_vec());
            } else {
                let mut ii = i;
                let mut k = if is(pat[i], '!') { i + 2 } else { i + 1 };
                loop {
                    let found = (k..j).find(|&x| is(pat[x], '-'));
                    let Some(kk) = found else { break };
                    chunks.push(pat[ii..kk].to_vec());
                    ii = kk + 1;
                    k = kk + 3;
                }
                let chunk = pat[ii..j].to_vec();
                if !chunk.is_empty() {
                    chunks.push(chunk);
                } else if let Some(last) = chunks.last_mut() {
                    last.push('-' as u32);
                }
                let mut k = chunks.len().saturating_sub(1);
                while k > 0 {
                    let prev_last = chunks[k - 1].last().copied();
                    let first = chunks[k].first().copied();
                    if let (Some(a), Some(b)) = (prev_last, first)
                        && ord(a) > ord(b)
                    {
                        let mut merged = chunks[k - 1][..chunks[k - 1].len() - 1].to_vec();
                        merged.extend_from_slice(&chunks[k][1..]);
                        chunks[k - 1] = merged;
                        chunks.remove(k);
                    }
                    k -= 1;
                }
            }
            i = j + 1;
            let flat: Vec<PyChar> = chunks.iter().flatten().copied().collect();
            if flat.is_empty() && chunks.len() <= 1 {
                res.push(Tok::Never);
                continue;
            }
            if chunks.len() == 1 && flat.len() == 1 && is(flat[0], '!') {
                res.push(Tok::Any);
                continue;
            }
            // Items: within a chunk, single chars; between chunks, a range.
            let mut neg = false;
            let mut items: Vec<(PyChar, PyChar)> = Vec::new();
            for (ci, ch) in chunks.iter().enumerate() {
                let mut chars: &[PyChar] = ch;
                if ci == 0 && chars.first().is_some_and(|&c| is(c, '!')) {
                    neg = true;
                    chars = &chars[1..];
                }
                let lo = usize::from(ci > 0);
                let hi = if ci + 1 < chunks.len() {
                    chars.len().saturating_sub(1)
                } else {
                    chars.len()
                };
                if ci > 0 {
                    // the range from the previous chunk's last char to this one's first
                    let a = chunks[ci - 1].last().copied();
                    if let (Some(a), Some(&b)) = (a, chars.first()) {
                        items.push((a, b));
                    }
                }
                for &c in chars.get(lo..hi.max(lo)).unwrap_or(&[]) {
                    items.push((c, c));
                }
            }
            res.push(Tok::Set(neg, items));
        } else {
            res.push(Tok::Lit(c));
        }
    }
    res
}

fn matches(toks: &[Tok], s: &[PyChar]) -> bool {
    match toks.first() {
        None => s.is_empty(),
        Some(Tok::Star) => (0..=s.len()).any(|k| matches(&toks[1..], &s[k..])),
        Some(t) => {
            let Some(&c) = s.first() else {
                return false;
            };
            let ok = match t {
                Tok::Any => true,
                Tok::Lit(l) => *l == c,
                Tok::Set(neg, items) => {
                    let hit = items
                        .iter()
                        .any(|(a, b)| ord(*a) <= ord(c) && ord(c) <= ord(*b));
                    hit != *neg
                }
                Tok::Never => false,
                Tok::Star => unreachable!(),
            };
            ok && matches(&toks[1..], &s[1..])
        }
    }
}

/// `fnmatch.fnmatchcase(name, pattern)` (POSIX: case-sensitive).
pub fn fnmatch(name: &[PyChar], pattern: &[PyChar]) -> bool {
    matches(&translate(pattern), name)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn decode(b: &[u8]) -> Vec<u32> {
        crate::pystr::code_points(&crate::pystr::decode_surrogateescape(b)).collect()
    }

    fn m(n: &str, p: &str) -> bool {
        fnmatch(&decode(n.as_bytes()), &decode(p.as_bytes()))
    }

    #[test]
    fn fnmatch_like_python() {
        assert!(m("a.jsonl", "*.jsonl"));
        assert!(!m("a.json", "*.jsonl"));
        assert!(m("h1", "h[1]"));
        assert!(!m("h[1]", "h[1]"));
        assert!(m("h[1", "h[1"));
        assert!(m("b", "[a-c]"));
        assert!(!m("b", "[!a-c]"));
        assert!(m("-", "[a-]"));
        assert!(m("[!]", "[!]"));
        assert!(!m("b", "[c-a]"));
        assert!(m("]", "[]]"));
        assert!(m("ab", "a?"));
    }

    #[test]
    fn paths() {
        assert_eq!(split("/a/b"), ("/a".to_string(), "b".to_string()));
        assert_eq!(split("//b"), ("//".to_string(), "b".to_string()));
        assert_eq!(join("a", "/b"), "/b");
    }
}

#[cfg(test)]
mod diff_tests {
    use super::*;
    fn decode(b: &[u8]) -> Vec<u32> {
        crate::pystr::code_points(&crate::pystr::decode_surrogateescape(b)).collect()
    }

    /// FNMATCH_TABLE: lines `pattern\tbits` from CPython's fnmatchcase over the names below.
    #[test]
    fn against_cpython_table() {
        let Some(path) = std::env::var_os("FNMATCH_TABLE") else {
            return;
        };
        let alpha = ["a", "b", "-", "]", "!", "[", "^", "c", "\\"];
        let mut names = vec![String::new()];
        for a in alpha {
            names.push(a.to_string());
        }
        for a in alpha {
            for b in alpha {
                names.push(format!("{a}{b}"));
            }
        }
        let text = std::fs::read_to_string(path).unwrap();
        let mut bad = 0;
        for line in text.lines() {
            let (p, bits) = line.split_once('\t').unwrap();
            let pat = decode(p.as_bytes());
            for (n, bit) in names.iter().zip(bits.chars()) {
                if fnmatch(&decode(n.as_bytes()), &pat) != (bit == '1') {
                    bad += 1;
                    if bad < 10 {
                        eprintln!("pattern {p:?} name {n:?} want {bit}");
                    }
                }
            }
        }
        assert_eq!(bad, 0);
    }
}
