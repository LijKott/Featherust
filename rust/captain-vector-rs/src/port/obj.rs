//! The slice of Python's object model the GLP file tools touch: values read from GGUF
//! metadata or handed over by a caller (`dict`, `list`, `str`, `int`, `float`, ...),
//! with Python's truthiness, `str`/`repr`, `==`, `<`, indexing, `int()`/`float()`
//! parsing, `format()` and the builtins `sum`/`min`/`max`.

pub use num_bigint::BigInt;
use num_traits::{FromPrimitive, Signed, ToPrimitive, Zero};
use pycompat::fmt as pyfmt;
use pycompat::json::PyJson;
use pycompat::traceback::{self as tb, Site};
use serde_json::{Map, Value, json};

/// A Python exception: class name, message, and the traceback frames it has passed
/// through (innermost first, in `pycompat::traceback`'s encoding; empty for none).
#[derive(Clone, Debug, PartialEq)]
pub struct PyErr {
    pub kind: &'static str,
    pub msg: String,
    pub tb: String,
}

/// `captain_vector.py` as `weightless.py` execs it (`os.path.join(HERE, ...)`).
pub fn cv_file() -> String {
    pycompat::root()
        .join("tools/captain-vector/captain_vector.py")
        .to_string_lossy()
        .into_owned()
}

impl PyErr {
    pub fn new(kind: &'static str, msg: impl Into<String>) -> Self {
        PyErr {
            kind,
            msg: msg.into(),
            tb: String::new(),
        }
    }
    pub fn value(msg: impl Into<String>) -> Self {
        Self::new("ValueError", msg)
    }
    pub fn type_(msg: impl Into<String>) -> Self {
        Self::new("TypeError", msg)
    }
    /// `except (ValueError, OSError)` catches it.
    pub fn is_value_or_os(&self) -> bool {
        self.kind == "ValueError" || self.is_os()
    }
    pub fn is_os(&self) -> bool {
        matches!(
            self.kind,
            "OSError"
                | "FileNotFoundError"
                | "IsADirectoryError"
                | "NotADirectoryError"
                | "PermissionError"
                | "FileExistsError"
                | "BlockingIOError"
                | "InterruptedError"
        )
    }
    /// The `Err` string the bindings raise: `"TypeName: message"`.
    pub fn render(&self) -> String {
        format!("{}: {}", self.kind, self.msg)
    }
    /// The error with its frames, as `pycompat::traceback::report` takes it.
    pub fn full(&self) -> String {
        format!("{}{}", self.render(), self.tb)
    }
    /// The exception passes out through the frame `func` of `file` at `site`.
    pub fn at_file(mut self, file: &str, func: &str, site: Site) -> Self {
        let head = self.render();
        let all = tb::at(self.full(), file, func, site);
        self.tb = all[head.len()..].to_string();
        self
    }
    /// The exception passes out through the captain_vector.py function `func` at `site`.
    pub fn at(self, func: &str, site: Site) -> Self {
        self.at_file(&cv_file(), func, site)
    }
}

/// `|e| e.at(func, site)` for `map_err`.
pub fn frame(func: &'static str, site: Site) -> impl FnOnce(PyErr) -> PyErr {
    move |e| e.at(func, site)
}

/// Python's `OSError` for a failed `open()`/read/write on `path`.
pub fn os_error(e: &std::io::Error, path: &str) -> PyErr {
    let Some(code) = e.raw_os_error() else {
        return PyErr::new("OSError", e.to_string());
    };
    let text = std::io::Error::from_raw_os_error(code).to_string();
    let strerror = text
        .strip_suffix(&format!(" (os error {code})"))
        .unwrap_or(&text);
    let kind = match code {
        2 => "FileNotFoundError",
        21 => "IsADirectoryError",
        20 => "NotADirectoryError",
        1 | 13 => "PermissionError",
        17 => "FileExistsError",
        11 => "BlockingIOError",
        4 => "InterruptedError",
        _ => "OSError",
    };
    PyErr::new(
        kind,
        format!("[Errno {code}] {strerror}: {}", pycompat::str_repr(path)),
    )
}

/// A Python value.
#[derive(Clone, Debug)]
pub enum Obj {
    None,
    Bool(bool),
    Int(BigInt),
    Float(f64),
    Str(String),
    List(Vec<Obj>),
    Tuple(Vec<Obj>),
    Dict(Vec<(Obj, Obj)>),
    /// Any other type: its name and truthiness.
    Other(String, bool),
}

pub type R<T> = Result<T, PyErr>;

impl From<String> for Obj {
    fn from(x: String) -> Obj {
        Obj::Str(x)
    }
}

impl From<&str> for Obj {
    fn from(x: &str) -> Obj {
        Obj::Str(x.to_string())
    }
}

pub fn s(x: &str) -> Obj {
    Obj::Str(x.to_string())
}

impl Obj {
    pub fn type_name(&self) -> &str {
        match self {
            Obj::None => "NoneType",
            Obj::Bool(_) => "bool",
            Obj::Int(_) => "int",
            Obj::Float(_) => "float",
            Obj::Str(_) => "str",
            Obj::List(_) => "list",
            Obj::Tuple(_) => "tuple",
            Obj::Dict(_) => "dict",
            Obj::Other(name, _) => name,
        }
    }

    pub fn truthy(&self) -> bool {
        match self {
            Obj::None => false,
            Obj::Bool(b) => *b,
            Obj::Int(i) => !i.is_zero(),
            Obj::Float(f) => *f != 0.0,
            Obj::Str(x) => !x.is_empty(),
            Obj::List(x) | Obj::Tuple(x) => !x.is_empty(),
            Obj::Dict(x) => !x.is_empty(),
            Obj::Other(_, t) => *t,
        }
    }

    /// Python `repr()`.
    pub fn repr(&self) -> String {
        match self {
            Obj::None => "None".into(),
            Obj::Bool(true) => "True".into(),
            Obj::Bool(false) => "False".into(),
            Obj::Int(i) => i.to_string(),
            Obj::Float(f) => pyfmt::float_repr(*f),
            Obj::Str(x) => pycompat::str_repr(x),
            Obj::List(items) => format!("[{}]", join_repr(items)),
            Obj::Tuple(items) if items.len() == 1 => format!("({},)", items[0].repr()),
            Obj::Tuple(items) => format!("({})", join_repr(items)),
            Obj::Dict(items) => {
                let parts: Vec<String> = items
                    .iter()
                    .map(|(k, v)| format!("{}: {}", k.repr(), v.repr()))
                    .collect();
                format!("{{{}}}", parts.join(", "))
            }
            Obj::Other(name, _) => format!("<{name} object>"),
        }
    }

    /// Python `str()`.
    pub fn str(&self) -> String {
        match self {
            Obj::Str(x) => x.clone(),
            other => other.repr(),
        }
    }

    fn num(&self) -> Option<Num> {
        match self {
            Obj::Bool(b) => Some(Num::I(BigInt::from(u8::from(*b)))),
            Obj::Int(i) => Some(Num::I(i.clone())),
            Obj::Float(f) => Some(Num::F(*f)),
            _ => None,
        }
    }

    /// The `TypeError` a dict raises for an unhashable key.
    pub fn hashable(&self) -> R<()> {
        fn inner(o: &Obj) -> Option<&str> {
            match o {
                Obj::List(_) | Obj::Dict(_) => Some(o.type_name()),
                Obj::Tuple(items) => items.iter().find_map(inner),
                _ => None,
            }
        }
        match inner(self) {
            Some(bad) => Err(PyErr::type_(format!(
                "cannot use '{}' as a dict key (unhashable type: '{bad}')",
                self.type_name()
            ))),
            None => Ok(()),
        }
    }

    /// `obj[key]`.
    pub fn getitem(&self, key: &Obj) -> R<Obj> {
        match self {
            Obj::Dict(items) => {
                key.hashable()?;
                items
                    .iter()
                    .find(|(k, _)| py_eq(k, key))
                    .map(|(_, v)| v.clone())
                    .ok_or_else(|| PyErr::new("KeyError", key.repr()))
            }
            Obj::List(items) | Obj::Tuple(items) => {
                let what = self.type_name();
                let Some(Num::I(i)) = key.num().filter(|_| !matches!(key, Obj::Float(_))) else {
                    return Err(PyErr::type_(format!(
                        "{what} indices must be integers or slices, not {}",
                        key.type_name()
                    )));
                };
                index(items.len(), &i)?
                    .map(|i| items[i].clone())
                    .ok_or_else(|| PyErr::new("IndexError", format!("{what} index out of range")))
            }
            Obj::Str(x) => {
                let Some(Num::I(i)) = key.num().filter(|_| !matches!(key, Obj::Float(_))) else {
                    return Err(PyErr::type_(format!(
                        "string indices must be integers, not '{}'",
                        key.type_name()
                    )));
                };
                let chars: Vec<char> = x.chars().collect();
                index(chars.len(), &i)?
                    .map(|i| Obj::Str(chars[i].to_string()))
                    .ok_or_else(|| PyErr::new("IndexError", "string index out of range"))
            }
            _ => Err(PyErr::type_(format!(
                "'{}' object is not subscriptable",
                self.type_name()
            ))),
        }
    }

    pub fn get(&self, key: &str) -> R<Obj> {
        self.getitem(&s(key))
    }

    /// `dict.get(key, default)`; an `AttributeError` on anything but a dict.
    pub fn dict_get(&self, key: &str) -> R<Option<Obj>> {
        match self {
            Obj::Dict(items) => Ok(items
                .iter()
                .find(|(k, _)| matches!(k, Obj::Str(x) if x == key))
                .map(|(_, v)| v.clone())),
            _ => Err(self.no_attr("get")),
        }
    }

    pub fn no_attr(&self, attr: &str) -> PyErr {
        PyErr::new(
            "AttributeError",
            format!("'{}' object has no attribute '{attr}'", self.type_name()),
        )
    }

    /// `item in self`.
    pub fn contains(&self, item: &Obj) -> R<bool> {
        match self {
            Obj::Dict(items) => {
                item.hashable()?;
                Ok(items.iter().any(|(k, _)| py_eq(k, item)))
            }
            Obj::List(items) | Obj::Tuple(items) => Ok(items.iter().any(|x| py_eq(x, item))),
            Obj::Str(x) => match item {
                Obj::Str(sub) => Ok(x.contains(sub.as_str())),
                _ => Err(PyErr::type_(format!(
                    "'in <string>' requires string as left operand, not {}",
                    item.type_name()
                ))),
            },
            _ => Err(PyErr::type_(format!(
                "argument of type '{}' is not a container or iterable",
                self.type_name()
            ))),
        }
    }

    /// `list(iter(self))`.
    pub fn iter(&self) -> R<Vec<Obj>> {
        match self {
            Obj::List(items) | Obj::Tuple(items) => Ok(items.clone()),
            Obj::Dict(items) => Ok(items.iter().map(|(k, _)| k.clone()).collect()),
            Obj::Str(x) => Ok(x.chars().map(|c| Obj::Str(c.to_string())).collect()),
            _ => Err(PyErr::type_(format!(
                "'{}' object is not iterable",
                self.type_name()
            ))),
        }
    }

    /// `a, b, ... = self` with `n` targets.
    pub fn unpack(&self, n: usize) -> R<Vec<Obj>> {
        let items = match self {
            Obj::List(_) | Obj::Tuple(_) | Obj::Dict(_) | Obj::Str(_) => self.iter()?,
            _ => {
                return Err(PyErr::type_(format!(
                    "cannot unpack non-iterable {} object",
                    self.type_name()
                )));
            }
        };
        if items.len() > n {
            return Err(PyErr::value(format!(
                "too many values to unpack (expected {n}, got {})",
                items.len()
            )));
        }
        if items.len() < n {
            return Err(PyErr::value(format!(
                "not enough values to unpack (expected {n}, got {})",
                items.len()
            )));
        }
        Ok(items)
    }

    pub fn is_empty(&self) -> R<bool> {
        self.len().map(|n| n == 0)
    }

    pub fn len(&self) -> R<usize> {
        match self {
            Obj::List(x) | Obj::Tuple(x) => Ok(x.len()),
            Obj::Dict(x) => Ok(x.len()),
            Obj::Str(x) => Ok(x.chars().count()),
            _ => Err(PyErr::type_(format!(
                "object of type '{}' has no len()",
                self.type_name()
            ))),
        }
    }

    /// `dict.items()`.
    pub fn items(&self) -> R<Vec<(Obj, Obj)>> {
        match self {
            Obj::Dict(items) => Ok(items.clone()),
            _ => Err(self.no_attr("items")),
        }
    }

    /// `format(self, spec)`.
    pub fn format(&self, spec: &str) -> R<String> {
        match self {
            Obj::Float(f) => pyfmt::try_format(spec, *f).map_err(PyErr::value),
            Obj::Bool(_) if spec.is_empty() => Ok(self.str()),
            Obj::Bool(b) => fmt_int(spec, &BigInt::from(u8::from(*b))),
            Obj::Int(i) => fmt_int(spec, i),
            Obj::Str(x) => pycompat_format_str(spec, x),
            _ if spec.is_empty() => Ok(self.str()),
            _ => Err(PyErr::type_(format!(
                "unsupported format string passed to {}.__format__",
                self.type_name()
            ))),
        }
    }

    /// Python `float(self)`.
    pub fn to_float(&self) -> R<f64> {
        match self {
            Obj::Bool(b) => Ok(f64::from(u8::from(*b))),
            Obj::Int(i) => int_to_float(i),
            Obj::Float(f) => Ok(*f),
            Obj::Str(x) => parse_float(x),
            _ => Err(PyErr::type_(format!(
                "float() argument must be a string or a real number, not '{}'",
                self.type_name()
            ))),
        }
    }

    /// Python `int(self)`.
    pub fn to_int(&self) -> R<BigInt> {
        match self {
            Obj::Bool(b) => Ok(BigInt::from(u8::from(*b))),
            Obj::Int(i) => Ok(i.clone()),
            Obj::Float(f) if f.is_nan() => Err(PyErr::value("cannot convert float NaN to integer")),
            Obj::Float(f) if f.is_infinite() => Err(PyErr::new(
                "OverflowError",
                "cannot convert float infinity to integer",
            )),
            Obj::Float(f) => Ok(BigInt::from_f64(f.trunc()).unwrap_or_default()),
            Obj::Str(x) => parse_int(x),
            _ => Err(PyErr::type_(format!(
                "int() argument must be a string, a bytes-like object or a real number, not '{}'",
                self.type_name()
            ))),
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Obj::Str(x) => Some(x),
            _ => None,
        }
    }

    /// `self.split(sep)` on a str.
    pub fn split(&self, sep: &str) -> R<Vec<String>> {
        match self {
            Obj::Str(x) => Ok(x.split(sep).map(str::to_string).collect()),
            _ => Err(self.no_attr("split")),
        }
    }

    /// The value as `PyJson` for `json.dumps` (keys go through `str`, as
    /// Python's encoder does for int/float/bool/None keys).
    pub fn to_pyjson(&self) -> R<PyJson> {
        Ok(match self {
            Obj::None => PyJson::Null,
            Obj::Bool(b) => PyJson::Bool(*b),
            Obj::Int(i) => match i.to_i128() {
                Some(v) => PyJson::Int(v),
                None => PyJson::BigInt(i.to_string()),
            },
            Obj::Float(f) => PyJson::Float(*f),
            Obj::Str(x) => PyJson::Str(x.clone()),
            Obj::List(items) | Obj::Tuple(items) => {
                PyJson::List(items.iter().map(Obj::to_pyjson).collect::<R<_>>()?)
            }
            Obj::Dict(items) => {
                let mut out = Vec::with_capacity(items.len());
                for (k, v) in items {
                    let key = match k {
                        Obj::Str(x) => x.clone(),
                        Obj::Float(f) => pycompat::json::float_str(*f),
                        Obj::Int(_) | Obj::Bool(_) => {
                            k.repr().replace("True", "true").replace("False", "false")
                        }
                        Obj::None => "null".into(),
                        _ => {
                            return Err(PyErr::type_(format!(
                                "keys must be str, int, float, bool or None, not {}",
                                k.type_name()
                            )));
                        }
                    };
                    out.push((key, v.to_pyjson()?));
                }
                PyJson::Dict(out)
            }
            Obj::Other(name, _) => {
                return Err(PyErr::type_(format!(
                    "Object of type {name} is not JSON serializable"
                )));
            }
        })
    }

    /// The value as the bindings' JSON (markers for what JSON cannot hold).
    pub fn to_value(&self) -> Value {
        match self {
            Obj::None => Value::Null,
            Obj::Bool(b) => Value::Bool(*b),
            Obj::Int(i) => match i.to_i64() {
                Some(v) => json!(v),
                None => json!({"$int": i.to_string()}),
            },
            Obj::Float(f) => float_value(*f),
            Obj::Str(x) => Value::String(x.clone()),
            Obj::List(items) => Value::Array(items.iter().map(Obj::to_value).collect()),
            Obj::Tuple(items) => {
                json!({"$tuple": items.iter().map(Obj::to_value).collect::<Vec<_>>()})
            }
            Obj::Dict(items) => {
                if items.iter().all(|(k, _)| matches!(k, Obj::Str(_))) {
                    let map: Map<String, Value> =
                        items.iter().map(|(k, v)| (k.str(), v.to_value())).collect();
                    let marker_shaped =
                        map.len() == 1 && map.keys().next().is_some_and(|k| k.starts_with('$'));
                    if marker_shaped {
                        json!({"$object": map})
                    } else {
                        Value::Object(map)
                    }
                } else {
                    let pairs: Vec<Value> = items
                        .iter()
                        .map(|(k, v)| json!([k.to_value(), v.to_value()]))
                        .collect();
                    json!({ "$dict": pairs })
                }
            }
            Obj::Other(name, _) => json!({"$repr": {"text": name}}),
        }
    }

    /// A value from the bindings' JSON.
    pub fn from_value(v: &Value) -> Obj {
        match v {
            Value::Null => Obj::None,
            Value::Bool(b) => Obj::Bool(*b),
            Value::Number(n) => match (n.as_i64(), n.as_u64()) {
                (Some(i), _) => Obj::Int(BigInt::from(i)),
                (_, Some(u)) => Obj::Int(BigInt::from(u)),
                _ => Obj::Float(n.as_f64().unwrap_or(f64::NAN)),
            },
            Value::String(x) => Obj::Str(x.clone()),
            Value::Array(items) => Obj::List(items.iter().map(Obj::from_value).collect()),
            Value::Object(map) => {
                if map.len() == 1 {
                    let (k, inner) = map
                        .iter()
                        .next()
                        .map(|(k, v)| (k.as_str(), v))
                        .unwrap_or(("", v));
                    let items = || {
                        inner
                            .as_array()
                            .map(|a| a.iter().map(Obj::from_value).collect())
                            .unwrap_or_default()
                    };
                    match k {
                        "$num" => {
                            return Obj::Float(match inner.as_str() {
                                Some("Infinity") => f64::INFINITY,
                                Some("-Infinity") => f64::NEG_INFINITY,
                                Some("-0") => -0.0,
                                _ => f64::NAN,
                            });
                        }
                        "$int" => {
                            let text = inner.as_str().unwrap_or("0");
                            return match text.parse::<BigInt>() {
                                Ok(i) => Obj::Int(i),
                                Err(_) => Obj::Other("int".into(), true),
                            };
                        }
                        "$float" => {
                            return Obj::Float(
                                inner
                                    .as_str()
                                    .and_then(|x| x.parse().ok())
                                    .unwrap_or(f64::NAN),
                            );
                        }
                        "$tuple" => return Obj::Tuple(items()),
                        "$set" => return Obj::Other("set".into(), !items().is_empty()),
                        "$bytes" => return Obj::Other("bytes".into(), !items().is_empty()),
                        "$dict" => {
                            let pairs = inner.as_array().cloned().unwrap_or_default();
                            let mut out: Vec<(Obj, Obj)> = Vec::new();
                            for pair in pairs {
                                if let Some([k, v]) = pair.as_array().map(Vec::as_slice) {
                                    dict_set(&mut out, Obj::from_value(k), Obj::from_value(v));
                                }
                            }
                            return Obj::Dict(out);
                        }
                        "$object" if inner.is_object() => {
                            if let Value::Object(m) = inner {
                                return Obj::Dict(
                                    m.iter().map(|(k, v)| (s(k), Obj::from_value(v))).collect(),
                                );
                            }
                        }
                        "$utf16" | "$codepoints" => return Obj::Other("str".into(), true),
                        "$path" => return Obj::Other("PosixPath".into(), true),
                        _ => {}
                    }
                }
                Obj::Dict(
                    map.iter()
                        .map(|(k, v)| (s(k), Obj::from_value(v)))
                        .collect(),
                )
            }
        }
    }
}

fn pycompat_format_str(spec: &str, x: &str) -> R<String> {
    let parsed = pyfmt::parse_spec(spec).map_err(PyErr::value)?;
    match parsed.typ {
        None | Some('s') => Ok(pyfmt::format_str(spec, x)),
        Some(c) => Err(PyErr::value(format!(
            "Unknown format code '{c}' for object of type 'str'"
        ))),
    }
}

fn fmt_int(spec: &str, i: &BigInt) -> R<String> {
    match i.to_i64() {
        Some(v) => pyfmt::try_format_int(spec, v).map_err(PyErr::value),
        None => fmt_bigint(spec, i),
    }
}

/// `int(x)` to `float` (`OverflowError` beyond the float range).
pub fn int_to_float(i: &BigInt) -> R<f64> {
    match i.to_f64() {
        Some(f) if f.is_finite() => Ok(f),
        _ => Err(PyErr::new(
            "OverflowError",
            "int too large to convert to float",
        )),
    }
}

/// `format(i, spec)` for an int outside the `i64` range (CPython's
/// `format_long_internal`).
fn fmt_bigint(spec: &str, i: &BigInt) -> R<String> {
    let s = pyfmt::parse_spec(spec).map_err(PyErr::value)?;
    match s.typ {
        Some('e' | 'E' | 'f' | 'F' | 'g' | 'G' | '%') => {
            return pyfmt::try_format(spec, int_to_float(i)?).map_err(PyErr::value);
        }
        Some('n' | 'd' | 'b' | 'o' | 'x' | 'X' | 'c') | None => {}
        Some(t) => {
            return Err(PyErr::value(format!(
                "Unknown format code '{t}' for object of type 'int'"
            )));
        }
    }
    if s.precision.is_some() {
        return Err(PyErr::value(
            "Precision not allowed in integer format specifier",
        ));
    }
    let t = s.typ.unwrap_or('d');
    if s.grouping == Some(',') && t != 'd' {
        return Err(PyErr::value(format!("Cannot specify ',' with '{t}'.")));
    }
    if t == 'c' {
        if s.sign.is_some() {
            return Err(PyErr::value(
                "Sign not allowed with integer format specifier 'c'",
            ));
        }
        return Err(PyErr::new("OverflowError", "%c arg not in range(0x110000)"));
    }
    let mag = i.abs();
    let (digits, prefix, glen) = match t {
        'b' => (mag.to_str_radix(2), "0b", 4),
        'o' => (mag.to_str_radix(8), "0o", 4),
        'x' => (mag.to_str_radix(16), "0x", 4),
        'X' => (mag.to_str_radix(16).to_uppercase(), "0X", 4),
        _ => (mag.to_string(), "", 3),
    };
    let prefix = if s.alternate { prefix } else { "" };
    let sign = if i.is_negative() {
        "-"
    } else {
        match s.sign {
            Some('+') => "+",
            Some(' ') => " ",
            _ => "",
        }
    };
    let width = s.width.unwrap_or(0);
    let group = |d: &str, min: usize| -> String {
        let Some(sep) = s.grouping else {
            return d.to_string();
        };
        let mut chars: Vec<char> = d.chars().collect();
        // zero padding inside the grouping (the `0` flag with `=` alignment)
        loop {
            let n = chars.len();
            let len = n + (n.max(1) - 1) / glen;
            if len >= min {
                break;
            }
            chars.insert(0, '0');
        }
        let mut out: Vec<char> = Vec::new();
        for (k, c) in chars.iter().rev().enumerate() {
            if k > 0 && k % glen == 0 {
                out.push(sep);
            }
            out.push(*c);
        }
        out.reverse();
        let text: String = out.into_iter().collect();
        if text.chars().count() > min && text.starts_with(sep) {
            text[sep.len_utf8()..].to_string()
        } else {
            text
        }
    };
    let zero_pad = s.align == Some('=') && s.fill == '0' && s.grouping.is_some();
    let lead = sign.len() + prefix.len();
    let body = if zero_pad {
        group(&digits, width.saturating_sub(lead))
    } else {
        group(&digits, 0)
    };
    let text_len = lead + body.chars().count();
    let pad = width.saturating_sub(text_len);
    let fill = |k: usize| -> String { std::iter::repeat_n(s.fill, k).collect() };
    Ok(match s.align.unwrap_or('>') {
        '<' => format!("{sign}{prefix}{body}{}", fill(pad)),
        '^' => format!(
            "{}{sign}{prefix}{body}{}",
            fill(pad / 2),
            fill(pad - pad / 2)
        ),
        '=' => format!("{sign}{prefix}{}{body}", fill(pad)),
        _ => format!("{}{sign}{prefix}{body}", fill(pad)),
    })
}

pub fn float_value(f: f64) -> Value {
    if f.is_nan() {
        json!({"$num": "NaN"})
    } else if f.is_infinite() {
        json!({"$num": if f > 0.0 { "Infinity" } else { "-Infinity" }})
    } else if f == 0.0 && f.is_sign_negative() {
        json!({"$num": "-0"})
    } else {
        json!(f)
    }
}

/// `d[k] = v` on an insertion-ordered dict.
pub fn dict_set(d: &mut Vec<(Obj, Obj)>, k: Obj, v: Obj) {
    match d.iter_mut().find(|(old, _)| py_eq(old, &k)) {
        Some(slot) => slot.1 = v,
        None => d.push((k, v)),
    }
}

fn join_repr(items: &[Obj]) -> String {
    items.iter().map(Obj::repr).collect::<Vec<_>>().join(", ")
}

/// The position `i` in a sequence of `len` items (`IndexError` for an int that does
/// not fit a `Py_ssize_t`).
fn index(len: usize, i: &BigInt) -> R<Option<usize>> {
    let Some(i) = i.to_i64() else {
        return Err(PyErr::new(
            "IndexError",
            "cannot fit 'int' into an index-sized integer",
        ));
    };
    let len = len as i128;
    let i = i128::from(i);
    let i = if i < 0 { i + len } else { i };
    Ok((0..len).contains(&i).then_some(i as usize))
}

#[derive(Clone)]
enum Num {
    I(BigInt),
    F(f64),
}

fn int_float_cmp(i: &BigInt, f: f64) -> Option<std::cmp::Ordering> {
    if f.is_nan() {
        return None;
    }
    if f.is_infinite() {
        return Some(if f > 0.0 {
            std::cmp::Ordering::Less
        } else {
            std::cmp::Ordering::Greater
        });
    }
    let t = f.trunc();
    let ti = BigInt::from_f64(t)?;
    Some(i.cmp(&ti).then(if f > t {
        std::cmp::Ordering::Less
    } else if f < t {
        std::cmp::Ordering::Greater
    } else {
        std::cmp::Ordering::Equal
    }))
}

fn num_cmp(a: &Num, b: &Num) -> Option<std::cmp::Ordering> {
    match (a, b) {
        (Num::I(x), Num::I(y)) => Some(x.cmp(y)),
        (Num::F(x), Num::F(y)) => x.partial_cmp(y),
        (Num::I(x), Num::F(y)) => int_float_cmp(x, *y),
        (Num::F(x), Num::I(y)) => int_float_cmp(y, *x).map(std::cmp::Ordering::reverse),
    }
}

/// Python `a == b`.
pub fn py_eq(a: &Obj, b: &Obj) -> bool {
    if let (Some(x), Some(y)) = (a.num(), b.num()) {
        return num_cmp(&x, &y) == Some(std::cmp::Ordering::Equal);
    }
    match (a, b) {
        (Obj::None, Obj::None) => true,
        (Obj::Str(x), Obj::Str(y)) => x == y,
        (Obj::List(x), Obj::List(y)) | (Obj::Tuple(x), Obj::Tuple(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(p, q)| py_eq(p, q))
        }
        (Obj::Dict(x), Obj::Dict(y)) => {
            x.len() == y.len()
                && x.iter()
                    .all(|(k, v)| y.iter().any(|(k2, v2)| py_eq(k, k2) && py_eq(v, v2)))
        }
        _ => false,
    }
}

/// Python `a > b` where `b` is a number.
pub fn py_gt(a: &Obj, b: &Obj) -> R<bool> {
    match (a.num(), b.num()) {
        (Some(x), Some(y)) => Ok(num_cmp(&x, &y) == Some(std::cmp::Ordering::Greater)),
        _ => Err(PyErr::type_(format!(
            "'>' not supported between instances of '{}' and '{}'",
            a.type_name(),
            b.type_name()
        ))),
    }
}

/// Python `a * b`.
pub fn py_mul(a: &Obj, b: &Obj) -> R<Obj> {
    match (a.num(), b.num()) {
        (Some(Num::I(x)), Some(Num::I(y))) => return Ok(Obj::Int(x * y)),
        (Some(x), Some(y)) => {
            let f = |n: Num| match n {
                Num::I(i) => int_to_float(&i),
                Num::F(v) => Ok(v),
            };
            return Ok(Obj::Float(f(x)? * f(y)?));
        }
        _ => {}
    }
    let repeat = |seq: &Obj, n: &Obj| -> Option<Obj> {
        let Some(Num::I(times)) = n.num().filter(|_| !matches!(n, Obj::Float(_))) else {
            return None;
        };
        let times = if times.is_negative() {
            0
        } else {
            times.to_usize()?
        };
        Some(match seq {
            Obj::Str(x) => Obj::Str(x.repeat(times)),
            Obj::List(x) => Obj::List(x.iter().cloned().cycle().take(x.len() * times).collect()),
            Obj::Tuple(x) => Obj::Tuple(x.iter().cloned().cycle().take(x.len() * times).collect()),
            _ => return None,
        })
    };
    if let Some(r) = repeat(a, b).or_else(|| repeat(b, a)) {
        return Ok(r);
    }
    let seq = |o: &Obj| matches!(o, Obj::Str(_) | Obj::List(_) | Obj::Tuple(_));
    if seq(a) || seq(b) {
        let other = if seq(a) { b } else { a };
        return Err(PyErr::type_(format!(
            "can't multiply sequence by non-int of type '{}'",
            other.type_name()
        )));
    }
    Err(PyErr::type_(format!(
        "unsupported operand type(s) for *: '{}' and '{}'",
        a.type_name(),
        b.type_name()
    )))
}

/// CPython's compensated float sum (Neumaier), as `sum()` uses for floats.
#[derive(Clone, Copy, Default)]
pub struct FSum {
    hi: f64,
    lo: f64,
}

impl FSum {
    /// `sum()` starts from the int 0: the first float is added plainly.
    pub fn start(x: f64) -> Self {
        FSum {
            hi: 0.0 + x,
            lo: 0.0,
        }
    }
    pub fn add(&mut self, x: f64) {
        let t = self.hi + x;
        if self.hi.abs() >= x.abs() {
            self.lo += (self.hi - t) + x;
        } else {
            self.lo += (x - t) + self.hi;
        }
        self.hi = t;
    }
    pub fn value(self) -> f64 {
        if self.lo != 0.0 && self.lo.is_finite() {
            self.hi + self.lo
        } else {
            self.hi
        }
    }
}

/// `sum(xs)` over floats (`0` for an empty iterable, which callers treat as the int 0).
pub fn fsum(xs: impl IntoIterator<Item = f64>) -> f64 {
    let mut it = xs.into_iter();
    let Some(first) = it.next() else {
        return 0.0;
    };
    let mut acc = FSum::start(first);
    for x in it {
        acc.add(x);
    }
    acc.value()
}

/// `sum(gen)` with Python's int/float/other paths, consuming lazily.
pub fn py_sum_lazy(items: impl Iterator<Item = R<Obj>>) -> R<Obj> {
    let mut acc_i = BigInt::zero();
    let mut rest = items;
    let first_float = loop {
        match rest.next().transpose()? {
            None => return Ok(Obj::Int(acc_i)),
            Some(Obj::Int(x)) => acc_i += x,
            Some(Obj::Bool(b)) => acc_i += u8::from(b),
            Some(Obj::Float(f)) => break f,
            Some(other) => {
                return Err(PyErr::type_(format!(
                    "unsupported operand type(s) for +: 'int' and '{}'",
                    other.type_name()
                )));
            }
        }
    };
    let mut acc = FSum {
        hi: int_to_float(&acc_i)? + first_float,
        lo: 0.0,
    };
    for item in rest {
        match item? {
            Obj::Float(f) => acc.add(f),
            Obj::Int(x) => acc.add(int_to_float(&x)?),
            Obj::Bool(b) => acc.add(f64::from(u8::from(b))),
            other => {
                return Err(PyErr::type_(format!(
                    "unsupported operand type(s) for +: 'float' and '{}'",
                    other.type_name()
                )));
            }
        }
    }
    Ok(Obj::Float(acc.value()))
}

/// Builtin `max(xs)`: the first item, replaced by each later one that compares greater.
pub fn fmax(xs: &[f64]) -> f64 {
    let mut cur = xs[0];
    for &x in &xs[1..] {
        if x > cur {
            cur = x;
        }
    }
    cur
}

/// Builtin `min(xs)`.
pub fn fmin(xs: &[f64]) -> f64 {
    let mut cur = xs[0];
    for &x in &xs[1..] {
        if x < cur {
            cur = x;
        }
    }
    cur
}

// --- str -> int / float, as int() and float() parse them ----------------------

/// Python `str.isspace()` for one character.
pub fn is_space(c: char) -> bool {
    matches!(c as u32,
        0x09..=0x0D | 0x1C..=0x1F | 0x20 | 0x85 | 0xA0 | 0x1680 | 0x2000..=0x200A
        | 0x2028 | 0x2029 | 0x202F | 0x205F | 0x3000)
}

/// The decimal value of a Unicode `Nd` character (digits come in runs of ten from 0).
pub fn decimal_value(c: char) -> Option<u32> {
    use unicode_properties::{GeneralCategory, UnicodeGeneralCategory};
    if c.is_ascii_digit() {
        return Some(c as u32 - '0' as u32);
    }
    if c.general_category() != GeneralCategory::DecimalNumber {
        return None;
    }
    let mut cp = c as u32;
    let mut k = 0;
    while let Some(prev) = cp.checked_sub(1).and_then(char::from_u32) {
        if prev.general_category() != GeneralCategory::DecimalNumber {
            break;
        }
        cp -= 1;
        k += 1;
    }
    Some(k % 10)
}

/// CPython `_PyUnicode_TransformDecimalAndSpaceToASCII`, then strip.
fn ascii_digits(x: &str) -> String {
    let t: String = x
        .chars()
        .map(|c| {
            if c.is_ascii() {
                c
            } else if is_space(c) {
                ' '
            } else if let Some(d) = decimal_value(c) {
                char::from_digit(d, 10).unwrap_or('?')
            } else {
                '?'
            }
        })
        .collect();
    t.trim_matches(|c: char| is_space(c)).to_string()
}

/// Digits with single underscores between them; returns the digits.
fn digits_us(x: &str) -> Option<String> {
    if x.is_empty() || x.starts_with('_') || x.ends_with('_') || x.contains("__") {
        return None;
    }
    x.chars()
        .all(|c| c.is_ascii_digit() || c == '_')
        .then(|| x.replace('_', ""))
}

/// Python `int(x)` for a str.
pub fn parse_int(x: &str) -> R<BigInt> {
    let err = || {
        PyErr::value(format!(
            "invalid literal for int() with base 10: {}", // recorded-literal: CPython's int() text
            pycompat::str_repr(x)
        ))
    };
    let t = ascii_digits(x);
    let (neg, body) = match t.strip_prefix('-') {
        Some(b) => (true, b),
        None => (false, t.strip_prefix('+').unwrap_or(&t)),
    };
    let digits = digits_us(body).ok_or_else(err)?;
    if digits.len() > 4300 {
        return Err(PyErr::value(format!(
            "Exceeds the limit (4300 digits) for integer string conversion: value has {} digits; use sys.set_int_max_str_digits() to increase the limit",
            digits.len()
        )));
    }
    let v: BigInt = digits.parse().map_err(|_| err())?;
    Ok(if neg { -v } else { v })
}

/// Python `float(x)` for a str.
pub fn parse_float(x: &str) -> R<f64> {
    let err = || {
        PyErr::value(format!(
            "could not convert string to float: {}", // recorded-literal: CPython's float() text
            pycompat::str_repr(x)
        ))
    };
    let t = ascii_digits(x);
    let (neg, body) = match t.strip_prefix('-') {
        Some(b) => (true, b),
        None => (false, t.strip_prefix('+').unwrap_or(&t)),
    };
    let lower = body.to_ascii_lowercase();
    let v = match lower.as_str() {
        "inf" | "infinity" => f64::INFINITY,
        "nan" => f64::NAN,
        _ => {
            let (mant, exp) = match lower.find('e') {
                Some(i) => (&lower[..i], Some(&lower[i + 1..])),
                None => (lower.as_str(), None),
            };
            let (int_part, frac) = match mant.find('.') {
                Some(i) => (&mant[..i], Some(&mant[i + 1..])),
                None => (mant, None),
            };
            let ip = if int_part.is_empty() {
                Some(String::new())
            } else {
                digits_us(int_part)
            };
            let fp = match frac {
                None | Some("") => Some(String::new()),
                Some(f) => digits_us(f),
            };
            let (Some(ip), Some(fp)) = (ip, fp) else {
                return Err(err());
            };
            if ip.is_empty() && fp.is_empty() {
                return Err(err());
            }
            let mut clean = format!(
                "{}.{}",
                if ip.is_empty() { "0" } else { &ip },
                if fp.is_empty() { "0" } else { &fp }
            );
            if let Some(e) = exp {
                let (es, eb) = match e.strip_prefix('-') {
                    Some(b) => ("-", b),
                    None => ("", e.strip_prefix('+').unwrap_or(e)),
                };
                let ed = digits_us(eb).ok_or_else(err)?;
                clean.push('e');
                clean.push_str(es);
                clean.push_str(&ed);
            }
            clean.parse::<f64>().map_err(|_| err())?
        }
    };
    Ok(if neg { -v } else { v })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_like_python() {
        assert_eq!(parse_int(" 1_0 ").ok(), Some(BigInt::from(10)));
        assert_eq!(parse_int("\u{0663}").ok(), Some(BigInt::from(3)));
        assert!(parse_int(&"1".repeat(4300)).is_ok());
        assert!(parse_int(&"0".repeat(4301)).is_err());
        assert!(parse_int("1__0").is_err());
        assert_eq!(parse_float(" 1_0.5 ").ok(), Some(10.5));
        assert_eq!(parse_float("-Infinity").ok(), Some(f64::NEG_INFINITY));
        assert_eq!(parse_float(".5").ok(), Some(0.5));
        assert_eq!(parse_float("5.").ok(), Some(5.0));
        assert!(parse_float(".").is_err());
        assert!(parse_float("1e").is_err());
        assert!(parse_float("nan").is_ok_and(f64::is_nan));
    }

    #[test]
    fn sums_like_python() {
        assert_eq!(fsum([0.1; 10]), 1.0);
        assert!(fsum([-0.0]).is_sign_positive());
        assert_eq!(fsum([1e308, 1e308, -1e308]), f64::INFINITY);
    }
}
