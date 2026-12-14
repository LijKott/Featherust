//! Python `json.dumps` / `json.loads` (CPython 3.14, C accelerator semantics).
//!
//! Two value models:
//! * `serde_json::Value` ([`dumps`], [`dumps_with`], [`loads`]): what most callers want.
//!   serde_json cannot hold NaN/Infinity, so [`loads`] rejects documents containing them.
//! * [`PyJson`] ([`dumps_py`], [`loads_py`]): a Python-shaped value that can hold
//!   non-finite floats, used when a document may contain `NaN`/`Infinity`.
//!
//! Python ints of any size load as [`PyJson::Int`] or, past `i128`, [`PyJson::BigInt`]
//! (decimal text). Lone surrogates in `\uXXXX` escapes load as their `pystr` stand-in
//! chars and dump back as `\udXXX`. The parser keeps its own stack (no recursion), so a
//! deep document fails with CPython's `RecursionError` text instead of overflowing.

use crate::fmt::float_repr;
use serde_json::Value;

/// A JSON value as Python's `json` module sees it (int vs float kept apart,
/// non-finite floats allowed, dict order = insertion order).
#[derive(Clone, Debug, PartialEq)]
pub enum PyJson {
    Null,
    Bool(bool),
    Int(i128),
    /// An int outside the `i128` range, as its decimal text (`-` and digits). Never holds a
    /// value that fits [`PyJson::Int`].
    BigInt(String),
    Float(f64),
    Str(String),
    List(Vec<PyJson>),
    Dict(Vec<(String, PyJson)>),
}

/// Dropping iterates (a document may nest 52151 levels deep).
impl Drop for PyJson {
    fn drop(&mut self) {
        let mut stack: Vec<PyJson> = Vec::new();
        let take = |v: &mut PyJson, stack: &mut Vec<PyJson>| match v {
            PyJson::List(items) => stack.append(items),
            PyJson::Dict(items) => stack.extend(std::mem::take(items).into_iter().map(|(_, x)| x)),
            _ => {}
        };
        take(self, &mut stack);
        while let Some(mut v) = stack.pop() {
            take(&mut v, &mut stack);
        }
    }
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
            PyJson::BigInt(t) => {
                return Err(format!("integer {t} does not fit in serde_json::Value"));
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
            PyJson::BigInt(t) => out.push_str(t),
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
                    refs.sort_by(|a, b| crate::pystr::cmp(&a.0, &b.0));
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
    for cp in crate::pystr::code_points(s) {
        match cp {
            0x22 => out.push_str("\\\""),
            0x5c => out.push_str("\\\\"),
            0x0a => out.push_str("\\n"),
            0x0d => out.push_str("\\r"),
            0x09 => out.push_str("\\t"),
            0x08 => out.push_str("\\b"),
            0x0c => out.push_str("\\f"),
            cp if cp < 0x20 => out.push_str(&format!("\\u{cp:04x}")),
            cp if ensure_ascii && cp > 0x7e => {
                if cp >= 0x10000 {
                    let v = cp - 0x10000;
                    out.push_str(&format!(
                        "\\u{:04x}\\u{:04x}",
                        0xd800 + (v >> 10),
                        0xdc00 + (v & 0x3ff)
                    ));
                } else {
                    out.push_str(&format!("\\u{cp:04x}"));
                }
            }
            // ensure_ascii=False keeps the str as it is (escapes included).
            cp => crate::pystr::push_code_point(out, cp),
        }
    }
    out.push('"');
}

/// `sys.get_int_max_str_digits()`: the most decimal digits `int(str)` accepts.
pub const INT_MAX_STR_DIGITS: usize = 4300;

/// `json.loads(s)` into serde_json. Error text equals `str(json.JSONDecodeError)`.
/// Documents containing NaN/Infinity (valid for Python) are rejected here because
/// serde_json cannot hold them; use [`loads_py`] for those.
pub fn loads(s: &str) -> Result<Value, String> {
    loads_py(s)?.to_serde()
}

/// `json.loads(s)` into a [`PyJson`]. Error text equals `str(exception)`; see
/// [`loads_exc`] for the exception class.
pub fn loads_py(s: &str) -> Result<PyJson, String> {
    loads_exc(s).map_err(|e| e.msg)
}

/// What `json.loads` raised: the exception class (`json.decoder.JSONDecodeError`,
/// `ValueError` for an int past the 4300-digit limit, `RecursionError` for nesting past
/// the C stack) and `str(exception)`.
#[derive(Clone, Debug, PartialEq)]
pub struct LoadError {
    pub class: &'static str,
    pub msg: String,
}

impl LoadError {
    /// `"Class: message"`.
    pub fn text(&self) -> String {
        format!("{}: {}", self.class, self.msg)
    }
}

pub const DECODE_ERROR: &str = "json.decoder.JSONDecodeError";

/// Nesting depth past which CPython 3.14's C scanner raises `RecursionError`. 3.14 checks
/// the remaining C stack instead of a counter: with the default 8 MiB stack (`ulimit -s
/// 8192`) on Linux x86-64, `json.loads` of 52151 nested arrays or objects succeeds and
/// 52152 fail, reporting 8152 kB used. A different stack size moves the limit.
pub const MAX_DEPTH: usize = 52151;
const STACK_USED_KB: usize = 8152;

/// `json.loads(s)` into a [`PyJson`], with the exception class.
pub fn loads_exc(s: &str) -> Result<PyJson, LoadError> {
    let chars: Vec<char> = s.chars().collect();
    let p = Parser { s: &chars };
    let decode = |msg: String| LoadError {
        class: DECODE_ERROR,
        msg,
    };
    if chars.first() == Some(&'\u{feff}') {
        return Err(decode(
            p.err("Unexpected UTF-8 BOM (decode using utf-8-sig)", 0),
        ));
    }
    let idx = p.ws(0);
    let (v, end) = match p.scan_once(idx) {
        Ok(x) => x,
        Err(Fail::Stop(i)) => return Err(decode(p.err("Expecting value", i))),
        Err(Fail::Msg(m)) => return Err(decode(m)),
        Err(Fail::Other(class, msg)) => return Err(LoadError { class, msg }),
    };
    let end = p.ws(end);
    if end != chars.len() {
        return Err(decode(p.err("Extra data", end)));
    }
    Ok(v)
}

enum Fail {
    /// StopIteration(idx): becomes "Expecting value" at the top.
    Stop(usize),
    /// A JSONDecodeError message.
    Msg(String),
    /// Another exception (class, message).
    Other(&'static str, String),
}

struct Parser<'a> {
    s: &'a [char],
}

fn is_ws(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r')
}

/// A container being parsed (the explicit stack that replaces the C scanner's recursion).
enum Open {
    List(Vec<PyJson>),
    /// Pairs so far and the key whose value is being parsed.
    Dict(Vec<(String, PyJson)>, String),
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

    fn at(&self, i: usize, c: char) -> bool {
        self.s.get(i) == Some(&c)
    }

    /// After `{` and whitespace at `idx` (not `}`): the first or next key and its `:`.
    /// Returns (key, index of the value).
    fn key(&self, idx: usize) -> Result<(String, usize), Fail> {
        if !self.at(idx, '"') {
            return Err(self.fail("Expecting property name enclosed in double quotes", idx));
        }
        let (key, next) = self.scanstring(idx + 1)?;
        let idx = self.ws(next);
        if !self.at(idx, ':') {
            return Err(self.fail("Expecting ':' delimiter", idx));
        }
        Ok((key, self.ws(idx + 1)))
    }

    fn too_deep(kind: &str) -> Fail {
        Fail::Other(
            "RecursionError",
            format!(
                "Stack overflow (used {STACK_USED_KB} kB) while decoding a JSON {kind} from a unicode string"
            ),
        )
    }

    /// `scan_once(s, idx)`, iterative: the same results and errors as the C scanner's
    /// recursive descent, in the same order.
    fn scan_once(&self, start: usize) -> Result<(PyJson, usize), Fail> {
        let mut stack: Vec<Open> = Vec::new();
        let mut idx = start;
        loop {
            // A value starts at idx.
            let (mut val, mut next) = match self.s.get(idx) {
                Some('[') => {
                    if stack.len() >= MAX_DEPTH {
                        return Err(Self::too_deep("array"));
                    }
                    let i = self.ws(idx + 1);
                    if self.at(i, ']') {
                        (PyJson::List(Vec::new()), i + 1)
                    } else {
                        stack.push(Open::List(Vec::new()));
                        idx = i;
                        continue;
                    }
                }
                Some('{') => {
                    if stack.len() >= MAX_DEPTH {
                        return Err(Self::too_deep("object"));
                    }
                    let i = self.ws(idx + 1);
                    if self.at(i, '}') {
                        (PyJson::Dict(Vec::new()), i + 1)
                    } else {
                        let (key, vi) = self.key(i)?;
                        stack.push(Open::Dict(Vec::new(), key));
                        idx = vi;
                        continue;
                    }
                }
                _ => self.scalar(idx)?,
            };
            // Hand the value to the enclosing containers.
            loop {
                match stack.last_mut() {
                    None => return Ok((val, next)),
                    Some(Open::List(items)) => {
                        items.push(val);
                        let i = self.ws(next);
                        if self.at(i, ']') {
                            let Some(Open::List(items)) = stack.pop() else {
                                unreachable!()
                            };
                            val = PyJson::List(items);
                            next = i + 1;
                            continue;
                        }
                        if !self.at(i, ',') {
                            return Err(self.fail("Expecting ',' delimiter", i));
                        }
                        let j = self.ws(i + 1);
                        if self.at(j, ']') {
                            return Err(self.fail("Illegal trailing comma before end of array", i));
                        }
                        idx = j;
                        break;
                    }
                    Some(Open::Dict(pairs, key)) => {
                        let key = std::mem::take(key);
                        if let Some(slot) = pairs.iter_mut().find(|(k, _)| *k == key) {
                            slot.1 = val;
                        } else {
                            pairs.push((key, val));
                        }
                        let i = self.ws(next);
                        if self.at(i, '}') {
                            let Some(Open::Dict(pairs, _)) = stack.pop() else {
                                unreachable!()
                            };
                            val = PyJson::Dict(pairs);
                            next = i + 1;
                            continue;
                        }
                        if !self.at(i, ',') {
                            return Err(self.fail("Expecting ',' delimiter", i));
                        }
                        let j = self.ws(i + 1);
                        if self.at(j, '}') {
                            return Err(self.fail("Illegal trailing comma before end of object", i));
                        }
                        let (k, vi) = self.key(j)?;
                        if let Some(Open::Dict(_, slot)) = stack.last_mut() {
                            *slot = k;
                        }
                        idx = vi;
                        break;
                    }
                }
            }
        }
    }

    /// A value that is not a container.
    fn scalar(&self, idx: usize) -> Result<(PyJson, usize), Fail> {
        let s = self.s;
        let Some(&c) = s.get(idx) else {
            return Err(Fail::Stop(idx));
        };
        match c {
            '"' => {
                let (st, end) = self.scanstring(idx + 1)?;
                Ok((PyJson::Str(st), end))
            }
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
            let digits = text.trim_start_matches('-').len();
            if digits > INT_MAX_STR_DIGITS {
                return Err(Fail::Other(
                    "ValueError",
                    format!(
                        "Exceeds the limit ({INT_MAX_STR_DIGITS} digits) for integer string conversion: value has {digits} digits; use sys.set_int_max_str_digits() to increase the limit"
                    ),
                ));
            }
            match text.parse::<i128>() {
                Ok(i) => Ok((PyJson::Int(i), idx)),
                // "-0..." cannot reach here: it fits.
                Err(_) => Ok((PyJson::BigInt(text), idx)),
            }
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
                if c == crate::pystr::ESC {
                    crate::pystr::push_code_point(&mut out, c as u32);
                } else {
                    out.push(c);
                }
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
                // A lone surrogate: carried as its stand-in char (see `pystr`).
                crate::pystr::push_code_point(&mut out, u);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn big_ints_round_trip() {
        let t = "1000000000000000000000000000000000000000";
        let v = loads_py(&format!("[{t}, -{t}, 5]")).unwrap_or(PyJson::Null);
        assert_eq!(dumps_py(&v, None), format!("[{t}, -{t}, 5]"));
        let long = "1".repeat(4301);
        let e = loads_exc(&long).unwrap_err();
        assert_eq!(e.class, "ValueError");
        assert_eq!(
            e.msg,
            "Exceeds the limit (4300 digits) for integer string conversion: value has 4301 digits; use sys.set_int_max_str_digits() to increase the limit"
        );
        assert!(loads_py(&"9".repeat(4300)).is_ok());
    }

    #[test]
    fn private_use_chars_stay_themselves() {
        // json.dumps('\U0010fffd \U0010f800 \U0010ffff') and the round trip through loads
        let v = PyJson::Str("\u{10FFFD} \u{10F800}".to_string());
        assert_eq!(dumps_py(&v, None), r#""\udbff\udffd \udbfe\udc00""#);
        assert_eq!(
            dumps_py_with(&v, None, false, false, None),
            "\"\u{10FFFD} \u{10F800}\""
        );
        let back =
            loads_py("\"\u{10FFFD}\u{10FFFF}\\udbff\\udfff\\ud800\"").unwrap_or(PyJson::Null);
        assert_eq!(
            dumps_py(&back, None),
            r#""\udbff\udffd\udbff\udfff\udbff\udfff\ud800""#
        );
    }

    #[test]
    fn lone_surrogates_survive() {
        let v = loads_py(r#"{"id": "m\ud800x", "p": "\ud83d\ude00", "q": "\udc00\ud800"}"#)
            .unwrap_or(PyJson::Null);
        assert_eq!(
            dumps_py(&v, None),
            r#"{"id": "m\ud800x", "p": "\ud83d\ude00", "q": "\udc00\ud800"}"#
        );
    }

    #[test]
    fn deep_nesting_does_not_overflow() {
        let e = loads_exc(&"[".repeat(200_000)).unwrap_err();
        assert_eq!(e.class, "RecursionError");
        assert_eq!(
            e.msg,
            "Stack overflow (used 8152 kB) while decoding a JSON array from a unicode string"
        );
        let n = MAX_DEPTH;
        let doc = format!("{}{}", "[".repeat(n), "]".repeat(n));
        assert!(loads_py(&doc).is_ok());
        let e = loads_exc(&format!("{}{}", "{\"a\":".repeat(n + 1), "1")).unwrap_err();
        assert_eq!(e.class, "RecursionError");
        assert!(e.msg.ends_with("JSON object from a unicode string"));
        assert_eq!(
            loads_py("[[1,]]").unwrap_err(),
            "Illegal trailing comma before end of array: line 1 column 4 (char 3)"
        );
        assert_eq!(
            loads_py("[[[").unwrap_err(),
            "Expecting value: line 1 column 4 (char 3)"
        );
        assert_eq!(
            loads_py(r#"{"a": {"b" 1}}"#).unwrap_err(),
            "Expecting ':' delimiter: line 1 column 12 (char 11)"
        );
        // dropping a deep value must not overflow either
        let deep = loads_py(&doc).unwrap_or(PyJson::Null);
        drop(deep);
    }
}
