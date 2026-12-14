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

use num_bigint::BigInt;
use py::{Num, Py};
use pycompat::json::PyJson;
use pycompat::traceback::{self as tb, Kind, Site};
use serde_json::{Map, Value, json};

/// `CTX_WINDOW` (glm53-flash-tp4 lane; purely cosmetic for the % line).
pub(crate) const CTX_WINDOW: i64 = 1_048_576;

/// `human` over a Python value: `abs`, the scale comparisons, then `.1f`/`.0f`. Errors
/// carry the frame of `human`.
fn human_py(n: &Py) -> Result<String, String> {
    let a = py::abs(n).map_err(at(32, "human", "abs(n)", Kind::Call))?;
    for (scale, suf) in [(1e9, "B"), (1e6, "M"), (1e3, "k")] {
        if py::ge_scale(&a, scale) {
            let q = py::truediv(n, scale, "float").map_err(at(
                35,
                "human",
                "n / scale",
                Kind::BinOp(1),
            ))?;
            return Ok(format!("{}{suf}", pycompat::fmt::format(".1f", q)));
        }
    }
    py::format_f(n, 0).map_err(at(36, "human", "f\"{n:.0f}\"", Kind::Plain))
}

/// Port of `human` (`weightless/scripts/task.py:31`).
pub fn human(n: f64) -> Result<String, String> {
    human_py(&Py::Float(n)).map_err(|e| tb::message(&e).to_string())
}

/// Port of `parse_ts` (`weightless/scripts/task.py:39`).
pub fn parse_ts(value: String) -> Result<Option<serde_json::Value>, String> {
    Ok(parse_dt(&value).map(|d| json!({"$datetime": d.isoformat('T')})))
}

/// `parse_ts` for a `str`: `fromisoformat` after replacing every `Z` with `+00:00`.
fn parse_dt(value: &str) -> Option<dt::DateTime> {
    dt::fromisoformat(&value.replace('Z', "+00:00")).ok()
}

/// A running sum (`inp += ...`) with Python's int/float/bool rules (ints unbounded).
#[derive(Clone)]
enum Sum {
    Int(BigInt),
    Float(f64),
}

impl Sum {
    fn add(self, rhs: &Py) -> Result<Sum, String> {
        let r = match (self, rhs.num()) {
            (Sum::Int(a), Some(Num::Int(b))) => Sum::Int(a + b),
            (Sum::Int(a), Some(Num::Float(b))) => Sum::Float(py::int_to_f64(&a)? + b),
            (Sum::Float(a), Some(Num::Int(b))) => Sum::Float(a + py::int_to_f64(&b)?),
            (Sum::Float(a), Some(Num::Float(b))) => Sum::Float(a + b),
            (lhs, None) => {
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

    fn py(&self) -> Py {
        match self {
            Sum::Int(i) => Py::Int(i.clone()),
            Sum::Float(f) => Py::Float(*f),
        }
    }

    fn value(&self) -> Value {
        match self {
            Sum::Int(i) => big_value(i),
            Sum::Float(f) => float_value(*f),
        }
    }
}

fn big_value(i: &BigInt) -> Value {
    use num_traits::ToPrimitive;
    if let Some(v) = i.to_i64() {
        Value::from(v)
    } else if let Some(v) = i.to_u64() {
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

/// A JSON value as Python holds it after `json.loads`: no marker is interpreted (a dict
/// with a `$int` key is a dict).
fn py_of(v: &PyJson) -> Py {
    match v {
        PyJson::Null => Py::None,
        PyJson::Bool(b) => Py::Bool(*b),
        PyJson::Int(i) => Py::Int(BigInt::from(*i)),
        PyJson::BigInt(t) => Py::Int(t.parse().unwrap_or_default()),
        PyJson::Float(f) => Py::Float(*f),
        PyJson::Str(s) => Py::Str(s.clone()),
        PyJson::List(a) => Py::List(vec![Value::Null; a.len()]),
        PyJson::Dict(items) => Py::Dict(
            items
                .iter()
                .map(|(k, _)| (k.clone(), Value::Null))
                .collect(),
        ),
    }
}

fn tname(v: &PyJson) -> &'static str {
    py_of(v).type_name()
}

fn truthy(v: &PyJson) -> bool {
    match v {
        PyJson::List(a) => !a.is_empty(),
        PyJson::Dict(d) => !d.is_empty(),
        other => py_of(other).truthy(),
    }
}

/// `obj.get(key)` on a JSON value: AttributeError unless it is a dict.
fn jget<'a>(obj: &'a PyJson, key: &str) -> Result<Option<&'a PyJson>, String> {
    match obj {
        PyJson::Dict(_) => Ok(obj.get(key)),
        other => Err(format!(
            "AttributeError: '{}' object has no attribute 'get'",
            tname(other)
        )),
    }
}

/// `weightless/scripts/task.py` as its frames name it.
pub(crate) fn task_py() -> String {
    pycompat::root()
        .join("scripts")
        .join("task.py")
        .to_string_lossy()
        .into_owned()
}

/// Adds the frame `name` (task.py line `line`, failing at `seg`) to the error.
pub(crate) fn at(
    line: usize,
    name: &str,
    seg: &str,
    kind: Kind,
) -> impl FnOnce(String) -> String + use<> {
    tb::frame(&task_py(), name, Site::find(line, seg, kind))
}

/// `os.path.getmtime(path)`: `st_mtime` as CPython builds it, `sec + nsec * 1e-9`, or the
/// OSError it raises (with the frame of the frozen `genericpath.getmtime`).
pub(crate) fn getmtime(path: &str) -> Result<f64, String> {
    use std::os::unix::fs::MetadataExt;
    match std::fs::metadata(os_path(path)) {
        Ok(m) => Ok(m.mtime() as f64 + m.mtime_nsec() as f64 * 1e-9),
        Err(e) => {
            let errno = e.raw_os_error().unwrap_or(0);
            let msg = format!(
                "{}: [Errno {errno}] {}: {}",
                pycompat::oserr::exception_class(errno),
                strerror(errno),
                pycompat::str_repr(path)
            );
            Err(tb::at(
                msg,
                "<frozen genericpath>",
                "getmtime",
                Site::find(91, "", Kind::Plain),
            ))
        }
    }
}

/// A str path as the OS gets it (`os.fsencode`).
pub(crate) fn os_path(p: &str) -> std::ffi::OsString {
    pycompat::pystr::to_os(p).unwrap_or_else(|_| p.into())
}

fn strerror(errno: i32) -> String {
    let s = std::io::Error::from_raw_os_error(errno).to_string();
    match s.rfind(" (os error ") {
        Some(i) => s[..i].to_string(),
        None => s,
    }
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
    ctx: Py,
    ctx_json: Value,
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
        m.insert("ctx".into(), self.ctx_json.clone());
        m.insert("mtime".into(), float_value(self.mtime));
        Value::Object(m)
    }

    /// `s[key]` of the dict `scan` returns.
    fn item(&self, key: &str) -> Result<Py, String> {
        let ts = |d: &Option<dt::DateTime>| d.map_or(Py::None, Py::DateTime);
        Ok(match key {
            "first" => ts(&self.first),
            "last" => ts(&self.last),
            "calls" => Py::Int(BigInt::from(self.calls)),
            "input" => self.input.py(),
            "output" => self.output.py(),
            "cache_read" => self.cache_read.py(),
            "cache_write" => self.cache_write.py(),
            "ctx" => self.ctx.clone(),
            _ => return Err(format!("KeyError: {}", pycompat::str_repr(key))),
        })
    }
}

/// The bridge form of a JSON value (markers for what JSON cannot hold).
fn bridge_value(v: &PyJson) -> Value {
    match v {
        PyJson::Null => Value::Null,
        PyJson::Bool(b) => Value::Bool(*b),
        PyJson::Int(i) => big_value(&BigInt::from(*i)),
        PyJson::BigInt(t) => big_value(&t.parse().unwrap_or_default()),
        PyJson::Float(f) => float_value(*f),
        PyJson::Str(s) => Value::String(s.clone()),
        PyJson::List(a) => Value::Array(a.iter().map(bridge_value).collect()),
        PyJson::Dict(items) => {
            let mut m = Map::new();
            for (k, v) in items {
                m.insert(k.clone(), bridge_value(v));
            }
            let obj = Value::Object(m);
            if items.len() == 1 && items[0].0.starts_with('$') {
                json!({"$object": obj})
            } else {
                obj
            }
        }
    }
}

/// `scan` returning the aggregate itself. Errors carry the frames of `scan`.
pub(crate) fn scan_journal(path: &str) -> Result<Option<Scan>, String> {
    let os = os_path(path);
    if path.contains('\0') {
        return Err(at(
            53,
            "scan",
            "open(path, encoding=\"utf-8\", errors=\"replace\")",
            Kind::Call,
        )("ValueError: embedded null byte".into()));
    }
    let Ok(file) = std::fs::File::open(&os) else {
        return Ok(None);
    };
    match file.metadata() {
        Ok(m) if m.is_dir() => return Ok(None),
        Ok(_) => {}
        Err(_) => return Ok(None),
    }
    let bytes = {
        use std::io::Read;
        let mut buf = Vec::new();
        let mut f = file;
        f.read_to_end(&mut buf)
            .map_err(|e| format!("OSError: {e}"))?;
        buf
    };
    let text = String::from_utf8_lossy(&bytes);
    let mut s = Scan {
        path: path.to_string(),
        first: None,
        last: None,
        calls: 0,
        input: Sum::Int(BigInt::from(0)),
        output: Sum::Int(BigInt::from(0)),
        cache_read: Sum::Int(BigInt::from(0)),
        cache_write: Sum::Int(BigInt::from(0)),
        ctx: Py::Int(BigInt::from(0)),
        ctx_json: Value::from(0),
        mtime: 0.0,
    };
    for line in lines(&text) {
        let Ok(rec) = pycompat::json::loads_py(line) else {
            continue;
        };
        let ts = match jget(&rec, "timestamp").map_err(at(62, "scan", "rec.get", Kind::Plain))? {
            Some(PyJson::Str(t)) => parse_dt(t),
            None => parse_dt(""),
            Some(_) => None,
        };
        if let Some(ts) = ts {
            if s.first.is_none() {
                s.first = Some(ts);
            }
            s.last = Some(ts);
        }
        let empty = PyJson::Dict(Vec::new());
        let msg = match jget(&rec, "message")? {
            Some(m) if truthy(m) => m,
            _ => &empty,
        };
        let role = jget(msg, "role").map_err(at(67, "scan", "msg.get", Kind::Plain))?;
        if !matches!(role, Some(PyJson::Str(r)) if r == "assistant") {
            continue;
        }
        let u = match jget(msg, "usage")? {
            Some(u) if truthy(u) => u,
            _ => continue,
        };
        // `u.get` on a truthy non-dict raises before anything is counted.
        jget(u, "input").map_err(at(73, "scan", "u.get", Kind::Plain))?;
        s.calls += 1;
        let zero = Py::Int(BigInt::from(0));
        let field = |k: &str| jget(u, k).map(|v| v.map_or(zero.clone(), py_of));
        s.input = s.input.clone().add(&field("input")?).map_err(at(
            73,
            "scan",
            "inp += u.get(\"input\", 0)",
            Kind::Plain,
        ))?;
        s.output = s.output.clone().add(&field("output")?).map_err(at(
            74,
            "scan",
            "out += u.get(\"output\", 0)",
            Kind::Plain,
        ))?;
        s.cache_read = s.cache_read.clone().add(&field("cacheRead")?).map_err(at(
            75,
            "scan",
            "cache_read += u.get(\"cacheRead\", 0)",
            Kind::Plain,
        ))?;
        s.cache_write = s
            .cache_write
            .clone()
            .add(&field("cacheWrite")?)
            .map_err(at(
                76,
                "scan",
                "cache_write += u.get(\"cacheWrite\", 0)",
                Kind::Plain,
            ))?;
        if let Some(t) = jget(u, "totalTokens")? {
            s.ctx = py_of(t);
            s.ctx_json = bridge_value(t);
        }
    }
    if s.calls == 0 {
        return Ok(None);
    }
    s.mtime = getmtime(path).map_err(at(84, "scan", "os.path.getmtime(path)", Kind::Call))?;
    Ok(Some(s))
}

/// Port of `scan` (`weightless/scripts/task.py:46`).
pub fn scan(path: String) -> Result<Option<serde_json::Value>, String> {
    scan_journal(&path)
        .map(|s| s.map(|s| s.to_value()))
        .map_err(|e| tb::message(&e).to_string())
}

/// Port of `fmt_row` (`weightless/scripts/task.py:88`).
pub fn fmt_row(s: serde_json::Value) -> Result<String, String> {
    // The bridge hands Python a plain dict for a `$datetime` marker: keep it one.
    fmt_row_value(&escape_datetimes(s)).map_err(|e| tb::message(&e).to_string())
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
    fmt_row_items(&|k: &str| Py::getitem(s, k).map(Py::from_value))
}

/// `fmt_row(s)` with `s[key]` given by `item`. Errors carry the frames of `fmt_row`.
pub(crate) fn fmt_row_items(item: &dyn Fn(&str) -> Result<Py, String>) -> Result<String, String> {
    let first = item("first")?;
    let dur = if first.truthy() {
        let last = item("last")?;
        if last.truthy() {
            Some(last.sub(&first).map_err(at(
                89,
                "fmt_row",
                "s[\"last\"] - s[\"first\"]",
                Kind::BinOp(9),
            ))?)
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
    let h = |line: usize, key: &str| -> Result<String, String> {
        human_py(&item(key)?).map_err(at(
            line,
            "fmt_row",
            &format!("human(s['{key}'])"),
            Kind::Call,
        ))
    };
    let line2 = format!(
        "input    {} fresh   output {}",
        h(93, "input")?,
        h(93, "output")?
    );
    let line3 = format!(
        "cache    {} read   {} written",
        h(94, "cache_read")?,
        h(94, "cache_write")?
    );
    let ctx = item("ctx")?;
    let ctx_h = h(95, "ctx")?;
    let pct = py::truediv(&ctx, CTX_WINDOW as f64, "int").map_err(at(
        95,
        "fmt_row",
        "s['ctx'] / CTX_WINDOW",
        Kind::BinOp(8),
    ))? * 100.0;
    let line4 = format!(
        "context  {ctx_h} tok ({} of {})",
        pycompat::fmt::format(".0f", pct) + "%",
        human_py(&Py::Int(BigInt::from(CTX_WINDOW)))?
    );
    Ok([line1, line2, line3, line4].join("\n  "))
}
