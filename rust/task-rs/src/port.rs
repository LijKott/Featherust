//! The Rust port of `weightless/scripts/task.py`.
//!
//! Replace each `unimplemented!` with the port of the source function. Return `Err` where
//! the source throws or raises: the caller gets an error there too. After changing a
//! signature, run `rust-anything refresh` to regenerate the bindings. `rust-anything diff` checks
//! behavior against what the source recorded.

#![forbid(unsafe_code)]

pub mod cli;
pub mod dt;
pub mod front;
pub mod py;

use py::Py;
use serde_json::{Map, Value, json};

/// `CTX_WINDOW` (glm53-flash-tp4 lane; purely cosmetic for the % line).
pub(crate) const CTX_WINDOW: i64 = 1_048_576;

/// `human` over a Python value: `abs`, the scale comparisons, then `.1f`/`.0f`.
fn human_py(n: &Py) -> Result<String, String> {
    let a = py::abs_f(n)?;
    for (scale, suf) in [(1e9, "B"), (1e6, "M"), (1e3, "k")] {
        if a >= scale {
            return Ok(format!(
                "{}{suf}",
                pycompat::fmt::format(".1f", py::truediv(n, scale, "float")?)
            ));
        }
    }
    py::format_f(n, 0)
}

/// Port of `human` (`weightless/scripts/task.py:31`).
pub fn human(n: f64) -> Result<String, String> {
    human_py(&Py::Float(n))
}

/// Port of `parse_ts` (`weightless/scripts/task.py:39`).
pub fn parse_ts(value: String) -> Result<Option<serde_json::Value>, String> {
    Ok(parse_dt(&value).map(|d| json!({"$datetime": d.isoformat('T')})))
}

/// `parse_ts` for a `str`: `fromisoformat` after replacing every `Z` with `+00:00`.
fn parse_dt(value: &str) -> Option<dt::DateTime> {
    dt::fromisoformat(&value.replace('Z', "+00:00")).ok()
}

/// A running sum (`inp += ...`) with Python's int/float/bool rules.
#[derive(Clone, Copy)]
enum Sum {
    Int(i128),
    Float(f64),
}

impl Sum {
    fn add(self, v: &Value) -> Result<Sum, String> {
        let rhs = Py::from_value(v);
        let r = match (self, &rhs) {
            (Sum::Int(a), Py::Int(b)) => Sum::Int(a + b),
            (Sum::Int(a), Py::Bool(b)) => Sum::Int(a + i128::from(*b)),
            (Sum::Int(a), Py::Float(b)) => Sum::Float(a as f64 + b),
            (Sum::Float(a), Py::Int(b)) => Sum::Float(a + *b as f64),
            (Sum::Float(a), Py::Bool(b)) => Sum::Float(a + f64::from(u8::from(*b))),
            (Sum::Float(a), Py::Float(b)) => Sum::Float(a + b),
            (lhs, _) => {
                return Err(format!(
                    "TypeError: unsupported operand type(s) for +=: '{}' and '{}'",
                    match lhs {
                        Sum::Int(_) => "int",
                        Sum::Float(_) => "float",
                    },
                    rhs.type_name()
                ));
            }
        };
        Ok(r)
    }

    fn value(self) -> Value {
        match self {
            Sum::Int(i) => int_value(i),
            Sum::Float(f) => float_value(f),
        }
    }
}

fn int_value(i: i128) -> Value {
    if let Ok(v) = i64::try_from(i) {
        Value::from(v)
    } else if let Ok(v) = u64::try_from(i) {
        Value::from(v)
    } else {
        json!({"$int": i.to_string()})
    }
}

fn float_value(f: f64) -> Value {
    if f.is_nan() {
        json!({"$num": "NaN"})
    } else if f == f64::INFINITY {
        json!({"$num": "Infinity"})
    } else if f == f64::NEG_INFINITY {
        json!({"$num": "-Infinity"})
    } else if f == 0.0 && f.is_sign_negative() {
        json!({"$num": "-0"})
    } else {
        serde_json::Number::from_f64(f).map_or(Value::Null, Value::Number)
    }
}

/// A parsed JSON document as the bridge carries Python values (markers for what JSON
/// cannot hold).
fn from_pyjson(v: &pycompat::json::PyJson) -> Value {
    use pycompat::json::PyJson as J;
    match v {
        J::Null => Value::Null,
        J::Bool(b) => Value::Bool(*b),
        J::Int(i) => int_value(*i),
        J::Float(f) => float_value(*f),
        J::Str(s) => Value::String(s.clone()),
        J::List(a) => Value::Array(a.iter().map(from_pyjson).collect()),
        J::Dict(items) => {
            let mut m = Map::new();
            for (k, v) in items {
                m.insert(k.clone(), from_pyjson(v));
            }
            Value::Object(m)
        }
    }
}

/// `dict.get(key, default)` on a value that must be a dict.
fn get<'a>(obj: &'a Value, key: &str) -> Result<Option<&'a Value>, String> {
    match Py::from_value(obj) {
        Py::Dict(_) => Ok(obj.as_object().and_then(|m| {
            m.get(key)
                .or_else(|| m.get("$object").and_then(|o| o.get(key)))
        })),
        other => Err(format!(
            "AttributeError: '{}' object has no attribute 'get'",
            other.type_name()
        )),
    }
}

/// `os.path.getmtime`: `st_mtime` as CPython builds it, `sec + nsec * 1e-9`.
pub(crate) fn getmtime(path: &str) -> std::io::Result<f64> {
    use std::os::unix::fs::MetadataExt;
    let m = std::fs::metadata(path)?;
    Ok(m.mtime() as f64 + m.mtime_nsec() as f64 * 1e-9)
}

/// Splits text the way a text-mode file iterates it (universal newlines).
fn lines(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let bytes = text.as_bytes();
    let mut start = 0;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\n' => {
                out.push(&text[start..=i]);
                start = i + 1;
            }
            b'\r' => {
                let end = if bytes.get(i + 1) == Some(&b'\n') {
                    i + 1
                } else {
                    i
                };
                out.push(&text[start..=end]);
                i = end;
                start = end + 1;
            }
            _ => {}
        }
        i += 1;
    }
    if start < bytes.len() {
        out.push(&text[start..]);
    }
    out
}

/// What `scan` aggregates, before it becomes the dict.
pub(crate) struct Scan {
    pub path: String,
    pub first: Option<dt::DateTime>,
    pub last: Option<dt::DateTime>,
    calls: i64,
    input: Sum,
    output: Sum,
    cache_read: Sum,
    cache_write: Sum,
    ctx: Value,
    pub mtime: f64,
}

impl Scan {
    pub fn to_value(&self) -> Value {
        let ts = |d: &Option<dt::DateTime>| match d {
            Some(d) => json!({"$datetime": d.isoformat('T')}),
            None => Value::Null,
        };
        let mut m = Map::new();
        m.insert("path".into(), Value::from(self.path.clone()));
        m.insert("first".into(), ts(&self.first));
        m.insert("last".into(), ts(&self.last));
        m.insert("calls".into(), Value::from(self.calls));
        m.insert("input".into(), self.input.value());
        m.insert("output".into(), self.output.value());
        m.insert("cache_read".into(), self.cache_read.value());
        m.insert("cache_write".into(), self.cache_write.value());
        m.insert("ctx".into(), self.ctx.clone());
        m.insert("mtime".into(), float_value(self.mtime));
        Value::Object(m)
    }
}

/// `scan` returning the aggregate itself.
pub(crate) fn scan_journal(path: &str) -> Result<Option<Scan>, String> {
    if path.contains('\0') {
        return Err("ValueError: embedded null byte".into());
    }
    let Ok(file) = std::fs::File::open(path) else {
        return Ok(None);
    };
    match file.metadata() {
        Ok(m) if m.is_dir() => return Ok(None),
        Ok(_) => {}
        Err(_) => return Ok(None),
    }
    let bytes = std::fs::read(path).map_err(|e| format!("OSError: {e}"))?;
    let text = String::from_utf8_lossy(&bytes);
    let mut s = Scan {
        path: path.to_string(),
        first: None,
        last: None,
        calls: 0,
        input: Sum::Int(0),
        output: Sum::Int(0),
        cache_read: Sum::Int(0),
        cache_write: Sum::Int(0),
        ctx: Value::from(0),
        mtime: 0.0,
    };
    for line in lines(&text) {
        let Ok(rec) = pycompat::json::loads_py(line) else {
            continue;
        };
        let rec = from_pyjson(&rec);
        let ts = match get(&rec, "timestamp")? {
            Some(Value::String(t)) => parse_dt(t),
            None => parse_dt(""),
            Some(_) => None,
        };
        if let Some(ts) = ts {
            if s.first.is_none() {
                s.first = Some(ts);
            }
            s.last = Some(ts);
        }
        let empty = Value::Object(Map::new());
        let msg = match get(&rec, "message")? {
            Some(m) if Py::from_value(m).truthy() => m,
            _ => &empty,
        };
        if get(msg, "role")?.and_then(Value::as_str) != Some("assistant") {
            continue;
        }
        let u = match get(msg, "usage")? {
            Some(u) if Py::from_value(u).truthy() => u,
            _ => continue,
        };
        // `u.get` on a truthy non-dict raises before anything is counted.
        get(u, "input")?;
        s.calls += 1;
        let zero = Value::from(0);
        s.input = s.input.add(get(u, "input")?.unwrap_or(&zero))?;
        s.output = s.output.add(get(u, "output")?.unwrap_or(&zero))?;
        s.cache_read = s.cache_read.add(get(u, "cacheRead")?.unwrap_or(&zero))?;
        s.cache_write = s.cache_write.add(get(u, "cacheWrite")?.unwrap_or(&zero))?;
        if let Some(t) = get(u, "totalTokens")? {
            s.ctx = t.clone();
        }
    }
    if s.calls == 0 {
        return Ok(None);
    }
    s.mtime = getmtime(path).map_err(|e| format!("OSError: {e}"))?;
    Ok(Some(s))
}

/// Port of `scan` (`weightless/scripts/task.py:46`).
pub fn scan(path: String) -> Result<Option<serde_json::Value>, String> {
    Ok(scan_journal(&path)?.map(|s| s.to_value()))
}

/// Port of `fmt_row` (`weightless/scripts/task.py:88`).
pub fn fmt_row(s: serde_json::Value) -> Result<String, String> {
    // The bridge hands Python a plain dict for a `$datetime` marker: keep it one.
    fmt_row_value(&escape_datetimes(s))
}

fn escape_datetimes(v: Value) -> Value {
    match v {
        Value::Object(m) if m.len() == 1 && m.contains_key("$datetime") => {
            json!({"$object": Value::Object(m)})
        }
        Value::Object(m) => Value::Object(
            m.into_iter()
                .map(|(k, v)| (k, escape_datetimes(v)))
                .collect(),
        ),
        Value::Array(a) => Value::Array(a.into_iter().map(escape_datetimes).collect()),
        other => other,
    }
}

/// `fmt_row` on a scan dict (its `$datetime` markers are datetimes).
pub(crate) fn fmt_row_value(s: &Value) -> Result<String, String> {
    let s = s.clone();
    let item = |k: &str| Py::getitem(&s, k).map(Py::from_value);
    let first = item("first")?;
    let dur = if first.truthy() {
        let last = item("last")?;
        if last.truthy() {
            Some(last.sub(&first)?)
        } else {
            None
        }
    } else {
        None
    };
    let dur_s = match &dur {
        Some(d) if d.truthy() => d.str().split('.').next().unwrap_or("").to_string(),
        _ => "?".to_string(),
    };
    let line1 = format!("elapsed {dur_s}   {} model calls", item("calls")?.str());
    let line2 = format!(
        "input    {} fresh   output {}",
        human_py(&item("input")?)?,
        human_py(&item("output")?)?
    );
    let line3 = format!(
        "cache    {} read   {} written",
        human_py(&item("cache_read")?)?,
        human_py(&item("cache_write")?)?
    );
    let ctx = item("ctx")?;
    let ctx_h = human_py(&ctx)?;
    let pct = py::truediv(&ctx, CTX_WINDOW as f64, "int")? * 100.0;
    let line4 = format!(
        "context  {ctx_h} tok ({} of {})",
        pycompat::fmt::format(".0f", pct) + "%",
        human_py(&Py::Int(i128::from(CTX_WINDOW)))?
    );
    Ok([line1, line2, line3, line4].join("\n  "))
}
