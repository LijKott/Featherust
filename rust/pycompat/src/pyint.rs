//! Python `int(str)` (base 10 and 16), `str.isdigit()`, `str.isdecimal()` and
//! `str.isspace()` for the characters CPython 3.14 accepts.

use unicode_properties::{GeneralCategory, UnicodeGeneralCategory};

/// `str.isspace()` for one character (Python's whitespace set).
pub fn is_space(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n' | '\x0b' | '\x0c' | '\r' | '\x1c'..='\x1f' | ' ' | '\u{85}' | '\u{a0}'
            | '\u{1680}' | '\u{2000}'..='\u{200a}' | '\u{2028}' | '\u{2029}' | '\u{202f}'
            | '\u{205f}' | '\u{3000}'
    )
}

/// Python's `str.strip()`.
pub fn strip(s: &str) -> &str {
    s.trim_matches(is_space)
}

/// The decimal value of a Unicode `Nd` character (what `int()` and `isdecimal()` accept).
pub fn decimal_value(c: char) -> Option<u32> {
    if c.is_ascii_digit() {
        return Some(c as u32 - '0' as u32);
    }
    if c.general_category() != GeneralCategory::DecimalNumber {
        return None;
    }
    // Nd characters come in contiguous runs of ten starting at zero.
    let mut run = 0u32;
    let mut cp = c as u32;
    while cp > 0 {
        match char::from_u32(cp - 1) {
            Some(p) if p.general_category() == GeneralCategory::DecimalNumber => {
                run += 1;
                cp -= 1;
            }
            _ => break,
        }
    }
    Some(run % 10)
}

/// Characters where Python's `isdigit()` is true but `isdecimal()` is false (3.14 tables).
const DIGIT_NOT_DECIMAL: &[(u32, u32)] = &[
    (0xB2, 0xB3),
    (0xB9, 0xB9),
    (0x1369, 0x1371),
    (0x19DA, 0x19DA),
    (0x2070, 0x2070),
    (0x2074, 0x2079),
    (0x2080, 0x2089),
    (0x2460, 0x2468),
    (0x2474, 0x247C),
    (0x2488, 0x2490),
    (0x24EA, 0x24EA),
    (0x24F5, 0x24FD),
    (0x24FF, 0x24FF),
    (0x2776, 0x277E),
    (0x2780, 0x2788),
    (0x278A, 0x2792),
    (0x10A40, 0x10A43),
    (0x10E60, 0x10E68),
    (0x11052, 0x1105A),
    (0x1F100, 0x1F10A),
];

/// `c.isdigit()`.
pub fn is_digit_char(c: char) -> bool {
    decimal_value(c).is_some() || {
        let cp = c as u32;
        DIGIT_NOT_DECIMAL
            .iter()
            .any(|&(a, b)| (a..=b).contains(&cp))
    }
}

/// `s.isdigit()` (false for the empty string).
pub fn is_digit(s: &str) -> bool {
    !s.is_empty() && s.chars().all(is_digit_char)
}

/// `s.isdecimal()` (false for the empty string).
pub fn is_decimal(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| decimal_value(c).is_some())
}

/// `int(s)` (base 10): `Some(normalized decimal text)` — an optional `-` then ASCII digits
/// without leading zeros — or `None` where Python raises `ValueError`. Python's
/// 4300-digit conversion limit is not applied here (callers that can reach it check
/// [`digit_count`]).
pub fn int_digits(s: &str) -> Option<String> {
    int_base(s, 10)
}

/// `int(s, 16)` (accepts an optional `0x`/`0X` prefix): the value as normalized decimal
/// text, or `None` on `ValueError`.
pub fn int_hex(s: &str) -> Option<String> {
    int_base(s, 16)
}

fn int_base(s: &str, base: u32) -> Option<String> {
    let t = strip(s);
    let (neg, body) = match t.chars().next()? {
        '-' => (true, &t[1..]),
        '+' => (false, &t[1..]),
        _ => (false, t),
    };
    let body = if base == 16 {
        body.strip_prefix("0x")
            .or_else(|| body.strip_prefix("0X"))
            .map_or(body, |b| b.strip_prefix('_').unwrap_or(b))
    } else {
        body
    };
    if body.is_empty() {
        return None;
    }
    let mut digits: Vec<u32> = Vec::new();
    let mut prev_us = true; // no leading underscore
    for c in body.chars() {
        if c == '_' {
            if prev_us {
                return None;
            }
            prev_us = true;
            continue;
        }
        let d = if base == 16 {
            c.to_digit(16).or_else(|| decimal_value(c))?
        } else {
            decimal_value(c)?
        };
        digits.push(d);
        prev_us = false;
    }
    if prev_us {
        return None;
    }
    // Base conversion to decimal (little-endian base-1e9 limbs).
    let mut limbs: Vec<u64> = vec![0];
    for d in digits {
        let mut carry = u64::from(d);
        for l in limbs.iter_mut() {
            let v = *l * u64::from(base) + carry;
            *l = v % 1_000_000_000;
            carry = v / 1_000_000_000;
        }
        if carry > 0 {
            limbs.push(carry);
        }
    }
    let mut out = String::new();
    let mut iter = limbs.iter().rev();
    if let Some(top) = iter.next() {
        out.push_str(&top.to_string());
    }
    for l in iter {
        out.push_str(&format!("{l:09}"));
    }
    if neg && out != "0" {
        out.insert(0, '-');
    }
    Some(out)
}

/// Number of decimal digits in a normalized integer text (sign excluded).
pub fn digit_count(text: &str) -> usize {
    text.trim_start_matches('-').len()
}

/// `int(s)` when the value fits an `i128`.
pub fn int_i128(s: &str) -> Option<i128> {
    int_digits(s)?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn int_like_python() {
        assert_eq!(int_digits(" +80 ").as_deref(), Some("80"));
        assert_eq!(int_digits("٣").as_deref(), Some("3"));
        assert_eq!(int_digits("1_000").as_deref(), Some("1000"));
        assert_eq!(int_digits("-0").as_deref(), Some("0"));
        assert_eq!(int_digits("0005").as_deref(), Some("5"));
        assert_eq!(int_digits("1__0"), None);
        assert_eq!(int_digits("_1"), None);
        assert_eq!(int_digits("²"), None);
        assert_eq!(int_digits(""), None);
        assert_eq!(int_digits("+"), None);
        assert_eq!(
            int_digits("123456789012345678901234567890123456789012").as_deref(),
            Some("123456789012345678901234567890123456789012")
        );
        assert_eq!(int_hex("0x1f").as_deref(), Some("31"));
        assert_eq!(int_hex(" 1F\r\n").as_deref(), Some("31"));
        assert_eq!(int_hex("0x_1").as_deref(), Some("1"));
        assert_eq!(int_hex("zz"), None);
        assert_eq!(int_hex("0x"), None);
        assert_eq!(int_i128("𝟗"), Some(9));
    }

    #[test]
    fn digit_predicates() {
        assert!(is_digit("²"));
        assert!(!is_decimal("²"));
        assert!(is_digit("١٢"));
        assert!(is_decimal("١٢"));
        assert!(!is_digit(""));
        assert!(!is_digit("1a"));
    }
}
