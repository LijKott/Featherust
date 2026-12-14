//! CPython 3.14 codec behavior: the UTF-8 decoder's `UnicodeDecodeError` texts for the
//! first invalid sequence of a byte string (`'utf-8' codec can't decode byte 0xff in
//! position 2: invalid start byte`, `bytes in position 2-3: unexpected end of data`, ...),
//! and `json.loads(bytes)`'s decoding: `bytes.decode(json.detect_encoding(b),
//! 'surrogatepass')`, lone surrogates coming out as their [`crate::pystr`] stand-ins.

/// The `UnicodeDecodeError` message (without the class) for decoding `bytes` strictly, or
/// `None` when they are valid UTF-8.
pub fn utf8_decode_error(bytes: &[u8]) -> Option<String> {
    let e = std::str::from_utf8(bytes).err()?;
    let start = e.valid_up_to();
    let lead = bytes[start];
    let (end, reason) = match e.error_len() {
        None => (bytes.len(), "unexpected end of data"),
        Some(n) => {
            let is_lead = matches!(lead, 0xC2..=0xF4);
            if n == 1 && !is_lead {
                (start + 1, "invalid start byte")
            } else {
                (start + n, "invalid continuation byte")
            }
        }
    };
    Some(if end - start == 1 {
        format!("'utf-8' codec can't decode byte 0x{lead:02x} in position {start}: {reason}")
    } else {
        format!(
            "'utf-8' codec can't decode bytes in position {start}-{}: {reason}",
            end - 1
        )
    })
}

use crate::pystr::{push_code_point, push_text};

/// `json.detect_encoding(b)`.
pub fn detect_encoding(b: &[u8]) -> &'static str {
    if b.starts_with(&[0, 0, 0xfe, 0xff]) || b.starts_with(&[0xff, 0xfe, 0, 0]) {
        return "utf-32";
    }
    if b.starts_with(&[0xfe, 0xff]) || b.starts_with(&[0xff, 0xfe]) {
        return "utf-16";
    }
    if b.starts_with(&[0xef, 0xbb, 0xbf]) {
        return "utf-8-sig";
    }
    if b.len() >= 4 {
        if b[0] == 0 {
            return if b[1] != 0 { "utf-16-be" } else { "utf-32-be" };
        }
        if b[1] == 0 {
            return if b[2] != 0 || b[3] != 0 {
                "utf-16-le"
            } else {
                "utf-32-le"
            };
        }
    } else if b.len() == 2 {
        if b[0] == 0 {
            return "utf-16-be";
        }
        if b[1] == 0 {
            return "utf-16-le";
        }
    }
    "utf-8"
}

fn decode_error(codec: &str, start: usize, end: usize, b: &[u8], reason: &str) -> String {
    if end - start == 1 {
        format!(
            "'{codec}' codec can't decode byte 0x{:02x} in position {start}: {reason}",
            b[start]
        )
    } else {
        format!(
            "'{codec}' codec can't decode bytes in position {start}-{}: {reason}",
            end - 1
        )
    }
}

/// `b.decode('utf-8', 'surrogatepass')` (`offset` is added to reported positions).
fn utf8_surrogatepass(b: &[u8], codec: &str, offset: usize) -> Result<String, String> {
    let mut out = String::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match std::str::from_utf8(&b[i..]) {
            Ok(s) => {
                push_text(&mut out, s);
                break;
            }
            Err(e) => {
                let good = e.valid_up_to();
                push_text(&mut out, std::str::from_utf8(&b[i..i + good]).unwrap_or(""));
                let at = i + good;
                // surrogatepass: ED A0..BF 80..BF is U+D800..U+DFFF
                if at + 2 < b.len()
                    && b[at] == 0xed
                    && (0xa0..=0xbf).contains(&b[at + 1])
                    && (0x80..=0xbf).contains(&b[at + 2])
                {
                    let cp =
                        0xd000 | (u32::from(b[at + 1] & 0x3f) << 6) | u32::from(b[at + 2] & 0x3f);
                    push_code_point(&mut out, cp);
                    i = at + 3;
                    continue;
                }
                let lead = b[at];
                let msg = match e.error_len() {
                    None => decode_error(
                        codec,
                        offset + at,
                        offset + b.len(),
                        &[&vec![0; offset][..], b].concat(),
                        "unexpected end of data",
                    ),
                    Some(n) => {
                        let reason = if (0x80..=0xc1).contains(&lead) || lead >= 0xf5 {
                            "invalid start byte"
                        } else {
                            "invalid continuation byte"
                        };
                        decode_error(
                            codec,
                            offset + at,
                            offset + at + n,
                            &[&vec![0; offset][..], b].concat(),
                            reason,
                        )
                    }
                };
                return Err(msg);
            }
        }
    }
    Ok(out)
}

fn utf16(b: &[u8], big: bool, codec: &str, offset: usize) -> Result<String, String> {
    let mut out = String::new();
    let n = b.len() / 2 * 2;
    let unit = |i: usize| -> u32 {
        if big {
            u32::from(b[i]) << 8 | u32::from(b[i + 1])
        } else {
            u32::from(b[i + 1]) << 8 | u32::from(b[i])
        }
    };
    let mut i = 0;
    while i < n {
        let u = unit(i);
        if (0xd800..0xdc00).contains(&u) && i + 2 < n && (0xdc00..0xe000).contains(&unit(i + 2)) {
            let lo = unit(i + 2);
            let cp = 0x10000 + ((u - 0xd800) << 10) + (lo - 0xdc00);
            push_code_point(&mut out, cp);
            i += 4;
            continue;
        }
        push_code_point(&mut out, u);
        i += 2;
    }
    if n < b.len() {
        let full = [&vec![0; offset][..], b].concat();
        return Err(decode_error(
            codec,
            offset + n,
            offset + b.len(),
            &full,
            "truncated data",
        ));
    }
    Ok(out)
}

fn utf32(b: &[u8], big: bool, codec: &str, offset: usize) -> Result<String, String> {
    let mut out = String::new();
    let full = [&vec![0; offset][..], b].concat();
    let n = b.len() / 4 * 4;
    for i in (0..n).step_by(4) {
        let w = [b[i], b[i + 1], b[i + 2], b[i + 3]];
        let cp = if big {
            u32::from_be_bytes(w)
        } else {
            u32::from_le_bytes(w)
        };
        match char::from_u32(cp) {
            Some(_) => push_code_point(&mut out, cp),
            None if (0xd800..0xe000).contains(&cp) => push_code_point(&mut out, cp),
            None => {
                return Err(decode_error(
                    codec,
                    offset + i,
                    offset + i + 4,
                    &full,
                    "code point not in range(0x110000)",
                ));
            }
        }
    }
    if n < b.len() {
        return Err(decode_error(
            codec,
            offset + n,
            offset + b.len(),
            &full,
            "truncated data",
        ));
    }
    Ok(out)
}

/// `b.decode(json.detect_encoding(b), 'surrogatepass')`.
pub fn json_bytes_decode(b: &[u8]) -> Result<String, String> {
    match detect_encoding(b) {
        "utf-8-sig" => utf8_surrogatepass(&b[3..], "utf-8", 3),
        "utf-16" => {
            let big = b[0] == 0xfe;
            utf16(&b[2..], big, "utf-16", 2)
        }
        "utf-32" => {
            let big = b[0] == 0;
            utf32(&b[4..], big, "utf-32", 4)
        }
        "utf-16-be" => utf16(b, true, "utf-16-be", 0),
        "utf-16-le" => utf16(b, false, "utf-16-le", 0),
        "utf-32-be" => utf32(b, true, "utf-32-be", 0),
        "utf-32-le" => utf32(b, false, "utf-32-le", 0),
        _ => utf8_surrogatepass(b, "utf-8", 0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_like_cpython() {
        assert_eq!(utf8_decode_error(b"ok"), None);
        assert_eq!(
            utf8_decode_error(b"ab\xff").as_deref(),
            Some("'utf-8' codec can't decode byte 0xff in position 2: invalid start byte")
        );
        assert_eq!(
            utf8_decode_error(b"ab\xe2\x28\xa1").as_deref(),
            Some("'utf-8' codec can't decode byte 0xe2 in position 2: invalid continuation byte")
        );
        assert_eq!(
            utf8_decode_error(b"ab\xe2\x82").as_deref(),
            Some("'utf-8' codec can't decode bytes in position 2-3: unexpected end of data")
        );
        assert_eq!(
            utf8_decode_error(b"\xf0\x9f\x98").as_deref(),
            Some("'utf-8' codec can't decode bytes in position 0-2: unexpected end of data")
        );
        assert_eq!(
            utf8_decode_error(b"\xf0\x9f\x28").as_deref(),
            Some("'utf-8' codec can't decode bytes in position 0-1: invalid continuation byte")
        );
        assert_eq!(
            utf8_decode_error(b"x\xed\xa0\x80").as_deref(),
            Some("'utf-8' codec can't decode byte 0xed in position 1: invalid continuation byte")
        );
    }

    #[test]
    fn decodes_like_python() {
        assert_eq!(json_bytes_decode(b"\xef\xbb\xbf{}").as_deref(), Ok("{}"));
        assert_eq!(
            json_bytes_decode(b"\"\xed\xa0\x80\""),
            Ok(format!("\"{}\"", crate::pystr::surrogate(0xd800)))
        );
        assert_eq!(
            json_bytes_decode(b"{\xff}"),
            Err("'utf-8' codec can't decode byte 0xff in position 1: invalid start byte".into())
        );
        assert_eq!(
            json_bytes_decode(b"{}\xe2\x82"),
            Err("'utf-8' codec can't decode bytes in position 2-3: unexpected end of data".into())
        );
        assert_eq!(json_bytes_decode(b"{\x00}\x00").as_deref(), Ok("{}"));
        assert_eq!(
            json_bytes_decode(b"\xff\xfe{\x00}\x00").as_deref(),
            Ok("{}")
        );
    }
}
