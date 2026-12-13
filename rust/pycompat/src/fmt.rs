//! Python float/int formatting: `repr(float)`, the format-spec mini-language
//! (`format(x, spec)`, f-string `{x:spec}`) and `round()`.
//!
//! Ported from CPython's `Python/formatter_unicode.c` and `Python/pystrtod.c`.
//! Rust's `{:.Ne}` / `{:.N}` formatting is correctly rounded (exact binary value,
//! ties to even), the same as CPython's dtoa, so digit generation is delegated to it.

/// A parsed format spec (`[[fill]align][sign][z][#][0][width][grouping][.precision][type]`).
#[derive(Clone, Debug, PartialEq)]
pub struct Spec {
    pub fill: char,
    pub align: Option<char>,
    pub sign: Option<char>,
    pub no_neg_zero: bool,
    pub alternate: bool,
    pub width: Option<usize>,
    pub grouping: Option<char>,
    pub precision: Option<usize>,
    pub typ: Option<char>,
}

/// Parse a format spec the way CPython's `parse_internal_render_format_spec` does
/// (numbers: default alignment `>`).
pub fn parse_spec(spec: &str) -> Result<Spec, String> {
    let c: Vec<char> = spec.chars().collect();
    let mut s = Spec {
        fill: ' ',
        align: None,
        sign: None,
        no_neg_zero: false,
        alternate: false,
        width: None,
        grouping: None,
        precision: None,
        typ: None,
    };
    let is_align = |ch: char| matches!(ch, '<' | '>' | '=' | '^');
    let mut i = 0;
    let mut fill_specified = false;
    if c.len() >= 2 && is_align(c[1]) {
        s.fill = c[0];
        s.align = Some(c[1]);
        fill_specified = true;
        i = 2;
    } else if !c.is_empty() && is_align(c[0]) {
        s.align = Some(c[0]);
        i = 1;
    }
    if i < c.len() && matches!(c[i], '+' | '-' | ' ') {
        s.sign = Some(c[i]);
        i += 1;
    }
    if i < c.len() && c[i] == 'z' {
        s.no_neg_zero = true;
        i += 1;
    }
    if i < c.len() && c[i] == '#' {
        s.alternate = true;
        i += 1;
    }
    if !fill_specified && i < c.len() && c[i] == '0' {
        s.fill = '0';
        if s.align.is_none() {
            s.align = Some('=');
        }
        i += 1;
    }
    let start = i;
    while i < c.len() && c[i].is_ascii_digit() {
        i += 1;
    }
    if i > start {
        let w: String = c[start..i].iter().collect();
        s.width = Some(
            w.parse()
                .map_err(|_| "Too many decimal digits in format string".to_string())?,
        );
    }
    if i < c.len() && c[i] == ',' {
        s.grouping = Some(',');
        i += 1;
    }
    if i < c.len() && c[i] == '_' {
        if s.grouping.is_some() {
            return Err("Cannot specify both ',' and '_'.".into());
        }
        s.grouping = Some('_');
        i += 1;
    }
    if i < c.len() && c[i] == ',' && s.grouping == Some('_') {
        return Err("Cannot specify both ',' and '_'.".into());
    }
    if i < c.len() && c[i] == '.' {
        i += 1;
        let start = i;
        while i < c.len() && c[i].is_ascii_digit() {
            i += 1;
        }
        if i == start {
            return Err("Format specifier missing precision".into());
        }
        let p: String = c[start..i].iter().collect();
        s.precision = Some(
            p.parse()
                .map_err(|_| "Too many decimal digits in format string".to_string())?,
        );
    }
    if c.len() - i > 1 {
        return Err("Invalid format specifier".into());
    }
    if i < c.len() {
        s.typ = Some(c[i]);
    }
    Ok(s)
}

/// Python `repr(float)` (== `str(float)`).
pub fn float_repr(x: f64) -> String {
    if x.is_nan() {
        return "nan".into();
    }
    if x.is_infinite() {
        return if x > 0.0 { "inf".into() } else { "-inf".into() };
    }
    let (digits, decpt) = shortest_digits(x.abs());
    let body = render(&digits, decpt, 'r', 0, false, true);
    if x.is_sign_negative() {
        format!("-{body}")
    } else {
        body
    }
}

/// Shortest round-trip digits and decimal point position (dtoa mode 0).
fn shortest_digits(ax: f64) -> (String, i32) {
    if ax == 0.0 {
        return ("0".into(), 1);
    }
    let (d, dp) = split_exp(&format!("{ax:e}"));
    // Python picks, among the shortest round-tripping strings, the one closest to
    // the exact value: that is the correctly rounded n-digit string if it round-trips.
    if d.len() > 1 {
        let p = d.len() - 1;
        let cand = format!("{ax:.p$e}");
        if cand.parse::<f64>().ok() == Some(ax) {
            return split_exp(&cand);
        }
    }
    (d, dp)
}

/// `d.ddde±N` -> ("dddd", N+1)
fn split_exp(s: &str) -> (String, i32) {
    let (mant, exp) = s.split_once('e').unwrap_or((s, "0"));
    let digits: String = mant.chars().filter(|c| c.is_ascii_digit()).collect();
    let e: i32 = exp.parse().unwrap_or(0);
    (digits, e + 1)
}

fn exp_suffix(e: i32, upper: bool) -> String {
    let sign = if e < 0 { '-' } else { '+' };
    format!("{}{}{:02}", if upper { 'E' } else { 'e' }, sign, e.abs())
}

/// Lay out digits like CPython's `format_float_short` for types 'r', 'g', 'e', 'f'
/// once the digits are known. `precision` is used for 'g' alt padding/threshold.
fn render(
    digits: &str,
    decpt: i32,
    typ: char,
    precision: usize,
    alt: bool,
    add_dot_0: bool,
) -> String {
    let mut d: Vec<u8> = digits.as_bytes().to_vec();
    let use_exp = match typ {
        'r' => decpt <= -4 || decpt > 16,
        'g' => {
            let lim = if add_dot_0 {
                precision as i32 - 1
            } else {
                precision as i32
            };
            decpt <= -4 || decpt > lim
        }
        'e' => true,
        _ => false,
    };
    // 'g' without '#': strip trailing zeros; with '#': pad to precision digits.
    if typ == 'g' || typ == 'r' {
        if alt && typ == 'g' {
            while d.len() < precision {
                d.push(b'0');
            }
        } else {
            while d.len() > 1 && d.last() == Some(&b'0') {
                d.pop();
            }
        }
    }
    let ds = String::from_utf8(d).unwrap_or_default();
    if use_exp {
        let mut out = String::new();
        out.push_str(&ds[..1]);
        if ds.len() > 1 || alt {
            out.push('.');
            out.push_str(&ds[1..]);
        }
        out.push_str(&exp_suffix(decpt - 1, false));
        out
    } else {
        let n = ds.len() as i32;
        let mut out = String::new();
        if decpt <= 0 {
            out.push_str("0.");
            for _ in 0..(-decpt) {
                out.push('0');
            }
            out.push_str(&ds);
        } else if decpt >= n {
            out.push_str(&ds);
            for _ in 0..(decpt - n) {
                out.push('0');
            }
            if add_dot_0 {
                out.push_str(".0");
            } else if alt {
                out.push('.');
            }
        } else {
            out.push_str(&ds[..decpt as usize]);
            out.push('.');
            out.push_str(&ds[decpt as usize..]);
        }
        out
    }
}

/// Python `format(x, spec)` for a float. Invalid specs return the Python error text
/// prefixed with `ValueError: ` (use [`try_format`] to handle them).
pub fn format(spec: &str, x: f64) -> String {
    try_format(spec, x).unwrap_or_else(|e| format!("ValueError: {e}"))
}

/// Python `format(x, spec)` for a float; `Err` carries the `ValueError` message.
pub fn try_format(spec: &str, x: f64) -> Result<String, String> {
    let s = parse_spec(spec)?;
    format_float_spec(&s, x)
}

fn format_float_spec(s: &Spec, x: f64) -> Result<String, String> {
    if let Some(t) = s.typ
        && !matches!(t, 'e' | 'E' | 'f' | 'F' | 'g' | 'G' | 'n' | '%')
    {
        return Err(format!(
            "Unknown format code '{t}' for object of type 'float'"
        ));
    }
    let mut add_dot_0 = false;
    let mut add_pct = false;
    let mut val = x;
    let mut upper = false;
    let t = match s.typ {
        None => {
            add_dot_0 = true;
            if s.precision.is_some() { 'g' } else { 'r' }
        }
        Some('n') => 'g',
        Some('%') => {
            val *= 100.0;
            add_pct = true;
            'f'
        }
        Some(c) => {
            if c.is_ascii_uppercase() {
                upper = true;
            }
            c.to_ascii_lowercase()
        }
    };
    let precision = match (t, s.precision) {
        ('r', _) => 0,
        (_, Some(p)) => p,
        (_, None) => 6,
    };
    let neg = val.is_sign_negative() && !val.is_nan();
    let ax = val.abs();
    let mut body = if !ax.is_finite() {
        let b = if ax.is_nan() { "nan" } else { "inf" };
        if upper {
            b.to_uppercase()
        } else {
            b.to_string()
        }
    } else {
        match t {
            'r' => {
                let (d, dp) = shortest_digits(ax);
                render(&d, dp, 'r', 0, s.alternate, add_dot_0)
            }
            'e' => {
                let (d, dp) = split_exp(&format!("{ax:.precision$e}"));
                let mut b = render(&d, dp, 'e', precision, s.alternate, false);
                if upper {
                    b = b.to_uppercase();
                }
                b
            }
            'f' => {
                let mut b = format!("{ax:.precision$}");
                if s.alternate && precision == 0 {
                    b.push('.');
                }
                b
            }
            _ => {
                // 'g'
                let p = if precision == 0 { 1 } else { precision };
                let (d, dp) = if ax == 0.0 {
                    ("0".to_string(), 1)
                } else {
                    let pm1 = p - 1;
                    split_exp(&format!("{ax:.pm1$e}"))
                };
                let mut b = render(&d, dp, 'g', p, s.alternate, add_dot_0);
                if upper {
                    b = b.to_uppercase();
                }
                b
            }
        }
    };
    if add_pct {
        body.push('%');
    }
    let mut negative = neg;
    if negative
        && s.no_neg_zero
        && ax.is_finite()
        && body.chars().all(|c| !c.is_ascii_digit() || c == '0')
    {
        negative = false;
    }
    let sign = if negative {
        "-"
    } else {
        match s.sign {
            Some('+') => "+",
            Some(' ') => " ",
            _ => "",
        }
    };
    // split integer digits from the rest
    let int_end = body
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(body.len());
    let (digits, rest) = if ax.is_finite() {
        body.split_at(int_end)
    } else {
        ("", body.as_str())
    };
    Ok(finish(s, sign, "", digits, rest, 3))
}

/// Assemble sign/prefix/grouped digits/rest and pad (CPython `fill_number`).
fn finish(
    s: &Spec,
    sign: &str,
    prefix: &str,
    digits: &str,
    rest: &str,
    group_len: usize,
) -> String {
    let width = s.width.unwrap_or(0);
    let align = s.align.unwrap_or('>');
    let zero_pad = s.fill == '0' && align == '=';
    let fixed_len = sign.chars().count() + prefix.chars().count() + rest.chars().count();
    let min_width = if zero_pad || (align == '=' && s.fill == '0') {
        width.saturating_sub(fixed_len)
    } else {
        0
    };
    let grouped = if digits.is_empty() && min_width == 0 {
        String::new()
    } else if let Some(sep) = s.grouping
        && !digits.is_empty()
    {
        group_digits(digits, sep, group_len, min_width as i64, '0')
    } else {
        let n = digits.chars().count();
        let mut g = String::new();
        if zero_pad {
            for _ in n..min_width {
                g.push('0');
            }
        }
        g.push_str(digits);
        g
    };
    let number_len = fixed_len + grouped.chars().count();
    let pad = width.saturating_sub(number_len);
    let fill: String = std::iter::repeat_n(s.fill, pad).collect();
    match align {
        '<' => format!("{sign}{prefix}{grouped}{rest}{fill}"),
        '^' => {
            let l = pad / 2;
            let lf: String = std::iter::repeat_n(s.fill, l).collect();
            let rf: String = std::iter::repeat_n(s.fill, pad - l).collect();
            format!("{lf}{sign}{prefix}{grouped}{rest}{rf}")
        }
        '=' => format!("{sign}{prefix}{fill}{grouped}{rest}"),
        _ => format!("{fill}{sign}{prefix}{grouped}{rest}"),
    }
}

/// CPython `_PyUnicode_InsertThousandsGrouping` with an infinitely repeated group.
fn group_digits(
    digits: &str,
    sep: char,
    group_len: usize,
    mut min_width: i64,
    zero: char,
) -> String {
    let d: Vec<char> = digits.chars().collect();
    let mut remaining = d.len() as i64;
    let mut pos = d.len();
    let mut groups: Vec<String> = Vec::new();
    let gl = group_len as i64;
    loop {
        let l = remaining.max(min_width).max(1).min(gl);
        let n_chars = remaining.min(l).max(0);
        let n_zeros = (l - remaining).max(0);
        let mut g: String = std::iter::repeat_n(zero, n_zeros as usize).collect();
        let start = pos - n_chars as usize;
        g.extend(&d[start..pos]);
        pos = start;
        groups.push(g);
        remaining -= n_chars;
        min_width -= l;
        if remaining <= 0 && min_width <= 0 {
            break;
        }
        min_width -= 1;
    }
    groups.reverse();
    groups.join(&sep.to_string())
}

/// Python `format(n, spec)` for an int: types d n b o x X c, float types (converted
/// with `float(n)`), width/align/sign/#/0/grouping.
pub fn format_int(spec: &str, x: i64) -> String {
    try_format_int(spec, x).unwrap_or_else(|e| format!("ValueError: {e}"))
}

/// Like [`format_int`]; `Err` carries the `ValueError` message.
pub fn try_format_int(spec: &str, x: i64) -> Result<String, String> {
    let s = parse_spec(spec)?;
    match s.typ {
        Some('e' | 'E' | 'f' | 'F' | 'g' | 'G' | '%') => return format_float_spec(&s, x as f64),
        Some('n') | Some('d') | None | Some('b' | 'o' | 'x' | 'X' | 'c') => {}
        Some(t) => {
            return Err(format!(
                "Unknown format code '{t}' for object of type 'int'"
            ));
        }
    }
    if s.precision.is_some() {
        return Err("Precision not allowed in integer format specifier".into());
    }
    let t = s.typ.unwrap_or('d');
    if s.grouping == Some(',') && !matches!(t, 'd') {
        return Err(format!("Cannot specify ',' with '{t}'."));
    }
    if t == 'c' {
        if s.sign.is_some() {
            return Err("Sign not allowed with integer format specifier 'c'".into());
        }
        let ch = u32::try_from(x)
            .ok()
            .and_then(char::from_u32)
            .ok_or("%c arg not in range(0x110000)")?;
        return Ok(finish(&s, "", "", "", &ch.to_string(), 3));
    }
    let neg = x < 0;
    let ux = x.unsigned_abs();
    let (digits, prefix, glen) = match t {
        'b' => (format!("{ux:b}"), "0b", 4),
        'o' => (format!("{ux:o}"), "0o", 4),
        'x' => (format!("{ux:x}"), "0x", 4),
        'X' => (format!("{ux:X}"), "0X", 4),
        _ => (ux.to_string(), "", 3),
    };
    let prefix = if s.alternate { prefix } else { "" };
    let sign = if neg {
        "-"
    } else {
        match s.sign {
            Some('+') => "+",
            Some(' ') => " ",
            _ => "",
        }
    };
    Ok(finish(&s, sign, prefix, &digits, "", glen))
}

/// Python `format(s, spec)` for a str (default alignment left; precision truncates).
pub fn format_str(spec: &str, v: &str) -> String {
    let Ok(s) = parse_spec(spec) else {
        return v.to_string();
    };
    let mut text: String = v.to_string();
    if let Some(p) = s.precision {
        text = text.chars().take(p).collect();
    }
    let n = text.chars().count();
    let width = s.width.unwrap_or(0);
    let pad = width.saturating_sub(n);
    let fill = |k: usize| -> String { std::iter::repeat_n(s.fill, k).collect() };
    match s.align.unwrap_or('<') {
        '>' => format!("{}{text}", fill(pad)),
        '^' => format!("{}{text}{}", fill(pad / 2), fill(pad - pad / 2)),
        _ => format!("{text}{}", fill(pad)),
    }
}

/// Python `round(x, ndigits)` (correctly rounded, ties to even on the exact binary value).
pub fn round_half_even(x: f64, ndigits: i32) -> f64 {
    if !x.is_finite() || x == 0.0 {
        return x;
    }
    if ndigits > 323 {
        return x;
    }
    if ndigits < -308 {
        return 0.0 * x;
    }
    // exact decimal expansion of |x|
    let exact = format!("{:.1100}", x.abs());
    let (ip, fp) = exact.split_once('.').unwrap_or((&exact, ""));
    let mut digits: Vec<u8> = ip.bytes().chain(fp.bytes()).map(|b| b - b'0').collect();
    let point = ip.len() as i64; // digits[..point] is the integer part
    let keep = point + ndigits as i64; // number of leading digits kept
    if keep < 0 {
        return 0.0 * x;
    }
    let keep = keep as usize;
    if keep >= digits.len() {
        return x;
    }
    let rest = &digits[keep..];
    let first = rest[0];
    let tail_nonzero = rest[1..].iter().any(|&d| d != 0);
    let last_kept_odd = if keep == 0 {
        false
    } else {
        digits[keep - 1] % 2 == 1
    };
    let round_up = first > 5 || (first == 5 && (tail_nonzero || last_kept_odd));
    digits.truncate(keep);
    let mut point_adj = point;
    if round_up {
        let mut i = keep;
        loop {
            if i == 0 {
                digits.insert(0, 1);
                point_adj += 1;
                break;
            }
            i -= 1;
            if digits[i] == 9 {
                digits[i] = 0;
            } else {
                digits[i] += 1;
                break;
            }
        }
    }
    let result_digits = digits;
    let result_point = point_adj;
    let mut s = String::new();
    if result_digits.is_empty() {
        s.push('0');
    }
    for d in &result_digits {
        s.push((b'0' + d) as char);
    }
    let exp = result_point - result_digits.len() as i64;
    s.push_str(&format!("e{exp}"));
    let v: f64 = s.parse().unwrap_or(f64::INFINITY);
    if x < 0.0 { -v } else { v }
}

/// Python `str(int)` with arbitrary sign handling (trivial; for symmetry).
pub fn int_str(x: i64) -> String {
    x.to_string()
}
