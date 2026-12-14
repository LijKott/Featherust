//! Python `str` values that Rust's `String` cannot hold: lone surrogates.
//!
//! A Python str may contain lone surrogates (U+D800..U+DFFF): `json.loads('"\ud800"')`, or
//! `os.environ` values decoded with `surrogateescape` (undecodable byte `0xNN` becomes
//! U+DCNN). Rust strings cannot hold them, so the Featherust units carry a Python str in a
//! `String` with an escape: [`ESC`] (U+10FFFF, a noncharacter) followed by
//!
//! * a char in U+10F000..=U+10F7FF: the surrogate U+D800 + (char - U+10F000);
//! * [`ESC`] again: one genuine U+10FFFF.
//!
//! Every other char stands for itself, so ordinary text (private-use characters included)
//! is unchanged and never mistaken for a surrogate. Code that builds a Python str from
//! code points uses [`push_code_point`] / [`push_text`]; code that measures, indexes, orders
//! or prints one goes through [`code_points`] / [`py_len`] / [`cmp`] / [`to_text`].
//!
//! Limitation: a `String` that did not come through these helpers and holds a raw U+10FFFF
//! directly followed by a char in U+10F000..=U+10F7FF reads as a surrogate (a genuine
//! U+10FFFF alone, or followed by anything else, reads as itself).

use std::ffi::{OsStr, OsString};

/// The escape char.
pub const ESC: char = '\u{10FFFF}';
const BASE: u32 = 0x10F000;

/// Appends Python code point `cp` (a surrogate, U+10FFFF, or any other char).
pub fn push_code_point(out: &mut String, cp: u32) {
    if (0xD800..=0xDFFF).contains(&cp) {
        out.push(ESC);
        out.push(char::from_u32(BASE + (cp - 0xD800)).unwrap_or('\u{fffd}'));
    } else if cp == 0x10FFFF {
        out.push(ESC);
        out.push(ESC);
    } else {
        out.push(char::from_u32(cp).unwrap_or('\u{fffd}'));
    }
}

/// Appends ordinary text (no surrogates) as a Python str: a genuine U+10FFFF is escaped.
pub fn push_text(out: &mut String, text: &str) {
    if !text.contains(ESC) {
        out.push_str(text);
        return;
    }
    for c in text.chars() {
        push_code_point(out, c as u32);
    }
}

/// Ordinary text as a Python str ([`push_text`]).
pub fn from_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    push_text(&mut out, text);
    out
}

/// A Python str holding exactly the surrogate `u`.
pub fn surrogate(u: u32) -> String {
    let mut out = String::new();
    push_code_point(&mut out, u);
    out
}

/// A Python str from code points.
pub fn from_code_points(cps: impl IntoIterator<Item = u32>) -> String {
    let mut out = String::new();
    for cp in cps {
        push_code_point(&mut out, cp);
    }
    out
}

/// The Python code points of a str (what `ord()` gives for each of its characters).
pub fn code_points(s: &str) -> CodePoints<'_> {
    CodePoints { it: s.chars() }
}

/// Iterator returned by [`code_points`].
pub struct CodePoints<'a> {
    it: std::str::Chars<'a>,
}

impl Iterator for CodePoints<'_> {
    type Item = u32;

    fn next(&mut self) -> Option<u32> {
        let c = self.it.next()?;
        if c != ESC {
            return Some(c as u32);
        }
        let mut peek = self.it.clone();
        match peek.next() {
            Some(ESC) => {
                self.it = peek;
                Some(0x10FFFF)
            }
            Some(p) if (BASE..BASE + 0x800).contains(&(p as u32)) => {
                self.it = peek;
                Some(0xD800 + (p as u32 - BASE))
            }
            _ => Some(0x10FFFF),
        }
    }
}

/// `len(s)`.
pub fn py_len(s: &str) -> usize {
    if !s.contains(ESC) {
        return s.chars().count();
    }
    code_points(s).count()
}

/// `true` when the string holds a lone surrogate.
pub fn has_surrogate(s: &str) -> bool {
    s.contains(ESC) && code_points(s).any(|cp| (0xD800..=0xDFFF).contains(&cp))
}

/// The plain text of a str with no surrogates (escapes removed); `Err` holds the
/// `UnicodeEncodeError` message of encoding it to UTF-8 (`utf8_encode_error`).
pub fn to_text(s: &str) -> Result<String, String> {
    if !s.contains(ESC) {
        return Ok(s.to_string());
    }
    if let Some(msg) = utf8_encode_error(s, "utf-8") {
        return Err(msg);
    }
    Ok(code_points(s).filter_map(char::from_u32).collect())
}

/// `bytes.decode('utf-8', 'surrogateescape')`: every byte that is not part of a valid
/// UTF-8 sequence becomes U+DC80..U+DCFF.
pub fn decode_surrogateescape(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    for chunk in bytes.utf8_chunks() {
        push_text(&mut out, chunk.valid());
        for &b in chunk.invalid() {
            push_code_point(&mut out, 0xDC00 + u32::from(b));
        }
    }
    out
}

/// An `OsStr` as `os.environ` / `os.fsdecode` decode it.
pub fn from_os(s: &OsStr) -> String {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        decode_surrogateescape(s.as_bytes())
    }
    #[cfg(not(unix))]
    {
        s.to_string_lossy().into_owned()
    }
}

/// `os.environ.get(name)`.
pub fn env(name: &str) -> Option<String> {
    std::env::var_os(name).map(|v| from_os(&v))
}

/// The `UnicodeEncodeError` text of encoding `s` with `codec` (`'utf-8'`) when it holds
/// surrogates: `'utf-8' codec can't encode character '\ud800' in position 3: surrogates
/// not allowed` (a run of them: `characters in position 3-4`).
pub fn utf8_encode_error(s: &str, codec: &str) -> Option<String> {
    if !s.contains(ESC) {
        return None;
    }
    let cps: Vec<u32> = code_points(s).collect();
    let is_sur = |cp: u32| (0xD800..=0xDFFF).contains(&cp);
    let start = cps.iter().position(|&cp| is_sur(cp))?;
    let mut end = start + 1;
    while end < cps.len() && is_sur(cps[end]) {
        end += 1;
    }
    Some(if end - start == 1 {
        format!(
            "'{codec}' codec can't encode character '\\u{:04x}' in position {start}: surrogates not allowed",
            cps[start]
        )
    } else {
        format!(
            "'{codec}' codec can't encode characters in position {start}-{}: surrogates not allowed",
            end - 1
        )
    })
}

/// `str.encode('utf-8', 'surrogateescape')` -> an `OsString` (`os.fsencode`). `Err` holds
/// the `UnicodeEncodeError` text for surrogates outside U+DC80..U+DCFF.
pub fn to_os(s: &str) -> Result<OsString, String> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt;
        if !s.contains(ESC) {
            return Ok(OsString::from(s));
        }
        let mut out = Vec::with_capacity(s.len());
        for (i, cp) in code_points(s).enumerate() {
            match cp {
                0xDC80..=0xDCFF => out.push((cp - 0xDC00) as u8),
                0xD800..=0xDFFF => {
                    return Err(format!(
                        "'utf-8' codec can't encode character '\\u{cp:04x}' in position {i}: surrogates not allowed"
                    ));
                }
                _ => {
                    let mut buf = [0u8; 4];
                    let c = char::from_u32(cp).unwrap_or('\u{fffd}');
                    out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
                }
            }
        }
        Ok(OsString::from_vec(out))
    }
    #[cfg(not(unix))]
    {
        Ok(OsString::from(to_text(s).unwrap_or_else(|_| s.to_string())))
    }
}

/// Text as `sys.stderr` writes it (UTF-8, `errors='backslashreplace'`): surrogates as `\udXXX`.
pub fn backslashreplace(s: &str) -> String {
    if !s.contains(ESC) {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    for cp in code_points(s) {
        match char::from_u32(cp) {
            Some(c) => out.push(c),
            None => out.push_str(&format!("\\u{cp:04x}")),
        }
    }
    out
}

/// Python's ordering of two strs (code point order, surrogates at their own values).
pub fn cmp(a: &str, b: &str) -> std::cmp::Ordering {
    code_points(a).cmp(code_points(b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn surrogates_round_trip() {
        let s = format!("m{}x", surrogate(0xD800));
        assert_eq!(
            code_points(&s).collect::<Vec<_>>(),
            vec![0x6d, 0xD800, 0x78]
        );
        assert_eq!(py_len(&s), 3);
        assert_eq!(
            utf8_encode_error(&s, "utf-8").as_deref(),
            Some(
                "'utf-8' codec can't encode character '\\ud800' in position 1: surrogates not allowed"
            )
        );
        assert_eq!(backslashreplace(&s), "m\\ud800x");
        let esc = decode_surrogateescape(b"/a\xffb");
        assert_eq!(backslashreplace(&esc), "/a\\udcffb");
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            assert_eq!(
                to_os(&esc).map(|o| o.as_bytes().to_vec()),
                Ok(b"/a\xffb".to_vec())
            );
        }
        assert!(cmp(&s, "m\u{e000}").is_lt());
    }

    #[test]
    fn private_use_is_not_a_surrogate() {
        for c in ['\u{10FFFD}', '\u{10F800}', '\u{10F000}', '\u{F0000}'] {
            let s = format!("a{c}b");
            assert!(!has_surrogate(&s));
            assert_eq!(py_len(&s), 3);
            assert_eq!(code_points(&s).nth(1), Some(c as u32));
            assert_eq!(backslashreplace(&s), s);
        }
        // a genuine U+10FFFF, escaped on the way in, reads back as one char
        let s = from_text("x\u{10FFFF}\u{10F000}");
        assert_eq!(
            code_points(&s).collect::<Vec<_>>(),
            vec![0x78, 0x10FFFF, 0x10F000]
        );
        assert_eq!(to_text(&s).as_deref(), Ok("x\u{10FFFF}\u{10F000}"));
        // unescaped U+10FFFF alone still reads as itself
        assert_eq!(
            code_points("\u{10FFFF}z").collect::<Vec<_>>(),
            vec![0x10FFFF, 0x7a]
        );
        let bytes = "q\u{10FFFF}".as_bytes().to_vec();
        assert_eq!(code_points(&decode_surrogateescape(&bytes)).count(), 2);
    }
}
