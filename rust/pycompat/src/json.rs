//! Python `json.dumps` / `json.loads` (CPython 3.14, C accelerator semantics).
//!
//! Two value models:
//! * `serde_json::Value` ([`dumps`], [`dumps_with`], [`loads`]): what most callers want.
//!   serde_json cannot hold NaN/Infinity, so [`loads`] rejects documents containing them.
//! * [`PyJson`] ([`dumps_py`], [`loads_py`]): a Python-shaped value that can hold
//!   non-finite floats, used when a document may contain `NaN`/`Infinity`.

use crate::fmt::float_repr;
use serde_json::Value;

/// A JSON value as Python's `json` module sees it (int vs float kept apart,
/// non-finite floats allowed, dict order = insertion order).
#[derive(Clone, Debug, PartialEq)]
pub enum PyJson {
    Null,
    Bool(bool),
    Int(i128),
    Float(f64),
    Str(String),
    List(Vec<PyJson>),
    Dict(Vec<(String, PyJson)>),
}

impl PyJson {
    /// Look up a key in a dict.
    pub fn get(&self, key: &str) -> Option<&PyJson> {
        match self {
            PyJson::Dict(items) => items.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    /// Convert from a serde_json value (u64/i64 -> Int, f64 -> Float).
    pub fn from_serde(v: &Value) -> PyJson {
        match v {
            Value::Null => PyJson::Null,
            Value::Bool(b) => PyJson::Bool(*b),
            Value::Number(n) => {
                if let Some(i) = n.as_i64() {
                    PyJson::Int(i as i128)
                } else if let Some(u) = n.as_u64() {
                    PyJson::Int(u as i128)
                } else {
                    PyJson::Float(n.as_f64().unwrap_or(f64::NAN))
                }
            }
            Value::String(s) => PyJson::Str(s.clone()),
            Value::Array(a) => PyJson::List(a.iter().map(PyJson::from_serde).collect()),
            Value::Object(m) => PyJson::Dict(
                m.iter()
                    .map(|(k, v)| (k.clone(), PyJson::from_serde(v)))
                    .collect(),
            ),
        }
    }

    /// Convert to serde_json; `Err` if a float is non-finite or an int does not fit 64 bits.
    pub fn to_serde(&self) -> Result<Value, String> {
        Ok(match self {
            PyJson::Null => Value::Null,
            PyJson::Bool(b) => Value::Bool(*b),
            PyJson::Int(i) => {
                if let Ok(v) = i64::try_from(*i) {
                    Value::from(v)
                } else if let Ok(v) = u64::try_from(*i) {
                    Value::from(v)
                } else {
                    return Err(format!("integer {i} does not fit in serde_json::Value"));
                }
            }
            PyJson::Float(f) => {
                Value::Number(serde_json::Number::from_f64(*f).ok_or_else(|| {
                    format!(
                        "{} is not representable in serde_json::Value",
                        float_repr(*f)
                    )
                })?)
            }
            PyJson::Str(s) => Value::String(s.clone()),
            PyJson::List(a) => {
                Value::Array(a.iter().map(|x| x.to_serde()).collect::<Result<_, _>>()?)
            }
            PyJson::Dict(items) => {
                let mut m = serde_json::Map::new();
                for (k, v) in items {
                    m.insert(k.clone(), v.to_serde()?);
                }
                Value::Object(m)
            }
        })
    }
}

/// `json.dumps(v)` / `json.dumps(v, indent=n)` with Python's defaults
/// (ensure_ascii=True, separators (', ', ': ') or (',', ': ') with indent).
pub fn dumps(v: &Value, indent: Option<usize>) -> String {
    dumps_with(v, indent, true, false, None)
}

/// `json.dumps(v, indent=, ensure_ascii=, sort_keys=, separators=)`.
pub fn dumps_with(
    v: &Value,
    indent: Option<usize>,
    ensure_ascii: bool,
    sort_keys: bool,
    separators: Option<(&str, &str)>,
) -> String {
    dumps_py_with(
        &PyJson::from_serde(v),
        indent,
        ensure_ascii,
        sort_keys,
        separators,
    )
}

/// `json.dumps` of a [`PyJson`] with defaults.
pub fn dumps_py(v: &PyJson, indent: Option<usize>) -> String {
    dumps_py_with(v, indent, true, false, None)
}

/// `json.dumps` of a [`PyJson`] with options (allow_nan=True: NaN, Infinity, -Infinity).
pub fn dumps_py_with(
    v: &PyJson,
    indent: Option<usize>,
    ensure_ascii: bool,
    sort_keys: bool,
    separators: Option<(&str, &str)>,
) -> String {
    let (item_sep, key_sep) = match separators {
        Some((a, b)) => (a.to_string(), b.to_string()),
        None if indent.is_some() => (",".to_string(), ": ".to_string()),
        None => (", ".to_string(), ": ".to_string()),
    };
    let enc = Encoder {
        indent,
        ensure_ascii,
        sort_keys,
        item_sep,
        key_sep,
    };
    let mut out = String::new();
    enc.encode(v, 0, &mut out);
    out
}

struct Encoder {
    indent: Option<usize>,
    ensure_ascii: bool,
    sort_keys: bool,
    item_sep: String,
    key_sep: String,
}

impl Encoder {
    fn newline(&self, level: usize, out: &mut String) {
        if let Some(n) = self.indent {
            out.push('\n');
            for _ in 0..n * level {
                out.push(' ');
            }
        }
    }

    fn encode(&self, v: &PyJson, level: usize, out: &mut String) {
        match v {
            PyJson::Null => out.push_str("null"),
            PyJson::Bool(true) => out.push_str("true"),
            PyJson::Bool(false) => out.push_str("false"),
            PyJson::Int(i) => out.push_str(&i.to_string()),
            PyJson::Float(f) => out.push_str(&float_str(*f)),
            PyJson::Str(s) => encode_str(s, self.ensure_ascii, out),
            PyJson::List(items) => {
                if items.is_empty() {
                    out.push_str("[]");
                    return;
                }
                out.push('[');
                for (i, x) in items.iter().enumerate() {
                    if i > 0 {
                        out.push_str(&self.item_sep);
                    }
                    self.newline(level + 1, out);
                    self.encode(x, level + 1, out);
                }
                self.newline(level, out);
                out.push(']');
            }
            PyJson::Dict(items) => {
                if items.is_empty() {
                    out.push_str("{}");
                    return;
                }
                out.push('{');
                let mut refs: Vec<&(String, PyJson)> = items.iter().collect();
                if self.sort_keys {
                    refs.sort_by(|a, b| a.0.cmp(&b.0));
                }
                for (i, (k, x)) in refs.into_iter().map(|p| (&p.0, &p.1)).enumerate() {
                    if i > 0 {
                        out.push_str(&self.item_sep);
                    }
                    self.newline(level + 1, out);
                    encode_str(k, self.ensure_ascii, out);
                    out.push_str(&self.key_sep);
                    self.encode(x, level + 1, out);
                }
                self.newline(level, out);
                out.push('}');
            }
        }
    }
}

/// `json` float text: repr, or NaN / Infinity / -Infinity.
pub fn float_str(f: f64) -> String {
    if f.is_nan() {
        "NaN".into()
    } else if f.is_infinite() {
        if f > 0.0 {
            "Infinity".into()
        } else {
            "-Infinity".into()
        }
    } else {
        float_repr(f)
    }
}

/// Encode a JSON string literal (`encode_basestring_ascii` / `encode_basestring`).
pub fn encode_str(s: &str, ensure_ascii: bool, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\x08' => out.push_str("\\b"),
            '\x0c' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c if ensure_ascii && (c as u32) > 0x7e => {
                let mut buf = [0u16; 2];
                for u in c.encode_utf16(&mut buf) {
                    out.push_str(&format!("\\u{:04x}", u));
                }
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

/// `json.loads(s)` into serde_json. Error text equals `str(json.JSONDecodeError)`.
/// Documents containing NaN/Infinity (valid for Python) are rejected here because
/// serde_json cannot hold them; use [`loads_py`] for those.
pub fn loads(s: &str) -> Result<Value, String> {
    loads_py(s)?.to_serde()
}

/// `json.loads(s)` into a [`PyJson`]. Error text equals `str(json.JSONDecodeError)`.
pub fn loads_py(s: &str) -> Result<PyJson, String> {
    let chars: Vec<char> = s.chars().collect();
    let p = Parser { s: &chars };
    if chars.first() == Some(&'\u{feff}') {
        return Err(p.err("Unexpected UTF-8 BOM (decode using utf-8-sig)", 0));
    }
    let idx = p.ws(0);
    let (v, end) = match p.scan_once(idx) {
        Ok(x) => x,
        Err(Fail::Stop(i)) => return Err(p.err("Expecting value", i)),
        Err(Fail::Msg(m)) => return Err(m),
    };
    let end = p.ws(end);
    if end != chars.len() {
        return Err(p.err("Extra data", end));
    }
    Ok(v)
}

enum Fail {
    Stop(usize),
    Msg(String),
}

struct Parser<'a> {
    s: &'a [char],
}

fn is_ws(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r')
}

impl Parser<'_> {
    fn err(&self, msg: &str, pos: usize) -> String {
        let before = &self.s[..pos.min(self.s.len())];
        let lineno = before.iter().filter(|&&c| c == '\n').count() + 1;
        let colno = match before.iter().rposition(|&c| c == '\n') {
            Some(i) => pos - i,
            None => pos + 1,
        };
        format!("{msg}: line {lineno} column {colno} (char {pos})")
    }

    fn fail(&self, msg: &str, pos: usize) -> Fail {
        Fail::Msg(self.err(msg, pos))
    }

    fn ws(&self, mut i: usize) -> usize {
        while i < self.s.len() && is_ws(self.s[i]) {
            i += 1;
        }
        i
    }

    fn starts(&self, i: usize, lit: &str) -> bool {
        let l: Vec<char> = lit.chars().collect();
        self.s.len() >= i + l.len() && self.s[i..i + l.len()] == l[..]
    }

    fn scan_once(&self, idx: usize) -> Result<(PyJson, usize), Fail> {
        let s = self.s;
        let Some(&c) = s.get(idx) else {
            return Err(Fail::Stop(idx));
        };
        match c {
            '"' => {
                let (st, end) = self.scanstring(idx + 1)?;
                Ok((PyJson::Str(st), end))
            }
            '{' => self.object(idx + 1),
            '[' => self.array(idx + 1),
            'n' if self.starts(idx, "null") => Ok((PyJson::Null, idx + 4)),
            't' if self.starts(idx, "true") => Ok((PyJson::Bool(true), idx + 4)),
            'f' if self.starts(idx, "false") => Ok((PyJson::Bool(false), idx + 5)),
            'N' if self.starts(idx, "NaN") => Ok((PyJson::Float(f64::NAN), idx + 3)),
            'I' if self.starts(idx, "Infinity") => Ok((PyJson::Float(f64::INFINITY), idx + 8)),
            '-' if self.starts(idx, "-Infinity") => Ok((PyJson::Float(f64::NEG_INFINITY), idx + 9)),
            _ => self.number(idx),
        }
    }

    fn number(&self, start: usize) -> Result<(PyJson, usize), Fail> {
        let s = self.s;
        let n = s.len();
        let dig = |i: usize| i < n && s[i].is_ascii_digit();
        let mut idx = start;
        if s[idx] == '-' {
            idx += 1;
            if idx >= n {
                return Err(Fail::Stop(start));
            }
        }
        if ('1'..='9').contains(&s[idx]) {
            idx += 1;
            while dig(idx) {
                idx += 1;
            }
        } else if s[idx] == '0' {
            idx += 1;
        } else {
            return Err(Fail::Stop(start));
        }
        let mut is_float = false;
        if idx + 1 < n && s[idx] == '.' && dig(idx + 1) {
            is_float = true;
            idx += 2;
            while dig(idx) {
                idx += 1;
            }
        }
        if idx + 1 < n && (s[idx] == 'e' || s[idx] == 'E') {
            let e_start = idx;
            idx += 1;
            if idx + 1 < n && (s[idx] == '-' || s[idx] == '+') {
                idx += 1;
            }
            while dig(idx) {
                idx += 1;
            }
            if s[idx - 1].is_ascii_digit() {
                is_float = true;
            } else {
                idx = e_start;
            }
        }
        let text: String = s[start..idx].iter().collect();
        if is_float {
            let f: f64 = text.parse().map_err(|_| Fail::Stop(start))?;
            Ok((PyJson::Float(f), idx))
        } else {
            let i: i128 = text
                .parse()
                .map_err(|_| self.fail("integer too large for this port", start))?;
            Ok((PyJson::Int(i), idx))
        }
    }

    fn scanstring(&self, mut end: usize) -> Result<(String, usize), Fail> {
        let s = self.s;
        let len = s.len();
        let begin = end - 1;
        let mut out = String::new();
        loop {
            let mut next = end;
            let mut c = '\0';
            while next < len {
                c = s[next];
                if c == '"' || c == '\\' {
                    break;
                } else if (c as u32) <= 0x1f {
                    return Err(self.fail("Invalid control character at", next));
                }
                out.push(c);
                next += 1;
            }
            if next == len {
                return Err(self.fail("Unterminated string starting at", begin));
            }
            if c == '"' {
                return Ok((out, next + 1));
            }
            next += 1; // skip backslash
            if next == len {
                return Err(self.fail("Unterminated string starting at", begin));
            }
            let c = s[next];
            if c != 'u' {
                end = next + 1;
                let r = match c {
                    '"' => '"',
                    '\\' => '\\',
                    '/' => '/',
                    'b' => '\x08',
                    'f' => '\x0c',
                    'n' => '\n',
                    'r' => '\r',
                    't' => '\t',
                    _ => return Err(self.fail("Invalid \\escape", end - 2)),
                };
                out.push(r);
            } else {
                next += 1;
                end = next + 4;
                if end > len {
                    return Err(self.fail("Invalid \\uXXXX escape", next - 1));
                }
                let mut u: u32 = 0;
                while next < end {
                    let Some(d) = s[next].to_digit(16) else {
                        return Err(self.fail("Invalid \\uXXXX escape", end - 5));
                    };
                    u = (u << 4) | d;
                    next += 1;
                }
                if (0xd800..=0xdbff).contains(&u)
                    && next + 1 < len
                    && s[next] == '\\'
                    && s[next + 1] == 'u'
                {
                    next += 2;
                    end += 6;
                    if end > len {
                        return Err(self.fail("Invalid \\uXXXX escape", end - 5));
                    }
                    let mut u2: u32 = 0;
                    while next < end {
                        let Some(d) = s[next].to_digit(16) else {
                            return Err(self.fail("Invalid \\uXXXX escape", end - 5));
                        };
                        u2 = (u2 << 4) | d;
                        next += 1;
                    }
                    if (0xdc00..=0xdfff).contains(&u2) {
                        u = 0x10000 + (((u - 0xd800) << 10) | (u2 - 0xdc00));
                    } else {
                        end -= 6;
                    }
                }
                // Lone surrogates cannot live in a Rust String: U+FFFD stands in.
                out.push(char::from_u32(u).unwrap_or('\u{fffd}'));
            }
        }
    }

    fn object(&self, mut idx: usize) -> Result<(PyJson, usize), Fail> {
        let s = self.s;
        let n = s.len();
        let mut pairs: Vec<(String, PyJson)> = Vec::new();
        idx = self.ws(idx);
        if idx >= n || s[idx] != '}' {
            loop {
                if idx >= n || s[idx] != '"' {
                    return Err(self.fail("Expecting property name enclosed in double quotes", idx));
                }
                let (key, next) = self.scanstring(idx + 1)?;
                idx = self.ws(next);
                if idx >= n || s[idx] != ':' {
                    return Err(self.fail("Expecting ':' delimiter", idx));
                }
                idx = self.ws(idx + 1);
                let (val, next) = self.scan_once(idx)?;
                if let Some(slot) = pairs.iter_mut().find(|(k, _)| *k == key) {
                    slot.1 = val;
                } else {
                    pairs.push((key, val));
                }
                idx = self.ws(next);
                if idx < n && s[idx] == '}' {
                    break;
                }
                if idx >= n || s[idx] != ',' {
                    return Err(self.fail("Expecting ',' delimiter", idx));
                }
                let comma = idx;
                idx = self.ws(idx + 1);
                if idx < n && s[idx] == '}' {
                    return Err(self.fail("Illegal trailing comma before end of object", comma));
                }
            }
        }
        Ok((PyJson::Dict(pairs), idx + 1))
    }

    fn array(&self, mut idx: usize) -> Result<(PyJson, usize), Fail> {
        let s = self.s;
        let n = s.len();
        let mut items = Vec::new();
        idx = self.ws(idx);
        if idx >= n || s[idx] != ']' {
            loop {
                let (val, next) = self.scan_once(idx)?;
                items.push(val);
                idx = self.ws(next);
                if idx < n && s[idx] == ']' {
                    break;
                }
                if idx >= n || s[idx] != ',' {
                    return Err(self.fail("Expecting ',' delimiter", idx));
                }
                let comma = idx;
                idx = self.ws(idx + 1);
                if idx < n && s[idx] == ']' {
                    return Err(self.fail("Illegal trailing comma before end of array", comma));
                }
            }
        }
        Ok((PyJson::List(items), idx + 1))
    }
}
