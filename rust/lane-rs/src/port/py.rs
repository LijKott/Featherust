//! Python semantics lane.py reaches on the values the bridge hands over (JSON plus markers):
//! type names, truthiness, `repr`/`str`, `dict.get`, `x[k]`, `os.fspath`, `os.path.join`,
//! `isfile`/`isdir`, and OSError texts.

use pycompat::json::PyJson;
use serde_json::{Map, Value};

/// An error as Python raises it: `"Class: message"`.
pub type PyResult<T> = Result<T, String>;

/// `SystemExit(msg)`.
pub fn system_exit(msg: impl std::fmt::Display) -> String {
    format!("SystemExit: {msg}")
}

fn marker(v: &Value) -> Option<(&str, &Value)> {
    match v {
        Value::Object(m) if m.len() == 1 => m
            .iter()
            .next()
            .filter(|(k, _)| k.starts_with('$'))
            .map(|(k, v)| (k.as_str(), v)),
        _ => None,
    }
}

/// `type(v).__name__`.
pub fn tname(v: &Value) -> &'static str {
    match v {
        Value::Null => "NoneType",
        Value::Bool(_) => "bool",
        Value::Number(n) if n.is_f64() => "float",
        Value::Number(_) => "int",
        Value::String(_) => "str",
        Value::Array(_) => "list",
        Value::Object(_) => match marker(v) {
            Some(("$num", _)) => "float",
            Some(("$int", _)) => "int",
            Some(("$tuple", _)) => "tuple",
            Some(("$set", _)) => "set",
            Some(("$bytes", _)) => "bytes",
            Some(("$undefined", _)) => "NoneType",
            _ => "dict",
        },
    }
}

pub fn is_dict(v: &Value) -> bool {
    tname(v) == "dict"
}

/// `bool(v)`.
pub fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(m) => match marker(v) {
            Some(("$num", Value::String(s))) => s != "-0",
            Some(("$int", Value::String(s))) => !s.trim_start_matches(['-', '0']).is_empty(),
            Some(("$undefined", _)) => false,
            Some((_, Value::Array(a))) => !a.is_empty(),
            _ => !m.is_empty(),
        },
    }
}

/// `repr(v)`.
pub fn repr(v: &Value) -> String {
    match v {
        Value::Null => "None".into(),
        Value::Bool(true) => "True".into(),
        Value::Bool(false) => "False".into(),
        Value::Number(n) => match n
            .as_i64()
            .map(|i| i.to_string())
            .or_else(|| n.as_u64().map(|u| u.to_string()))
        {
            Some(s) if !n.is_f64() => s,
            _ => pycompat::fmt::float_repr(n.as_f64().unwrap_or(f64::NAN)),
        },
        Value::String(s) => pycompat::str_repr(s),
        Value::Array(a) => format!("[{}]", a.iter().map(repr).collect::<Vec<_>>().join(", ")),
        Value::Object(m) => match marker(v) {
            Some(("$num", Value::String(s))) => match s.as_str() {
                "NaN" => "nan".into(),
                "Infinity" => "inf".into(),
                "-Infinity" => "-inf".into(),
                "-0" => "-0.0".into(),
                other => other.into(),
            },
            Some(("$int", Value::String(s))) => s.clone(),
            Some(("$tuple", Value::Array(a))) if a.len() == 1 => format!("({},)", repr(&a[0])),
            Some(("$tuple", Value::Array(a))) => {
                format!("({})", a.iter().map(repr).collect::<Vec<_>>().join(", "))
            }
            _ => format!(
                "{{{}}}",
                m.iter()
                    .map(|(k, v)| format!("{}: {}", pycompat::str_repr(k), repr(v)))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        },
    }
}

/// `str(v)`.
pub fn str(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        other => repr(other),
    }
}

/// `v.get(key)` (None when missing); AttributeError when `v` is not a dict.
pub fn get<'a>(v: &'a Value, key: &str) -> PyResult<Option<&'a Value>> {
    if !is_dict(v) {
        return Err(format!(
            "AttributeError: '{}' object has no attribute 'get'",
            tname(v)
        ));
    }
    Ok(v.as_object().and_then(|m| m.get(key)))
}

/// `v.get(key, default)` returning an owned value.
pub fn get_or(v: &Value, key: &str, default: Value) -> PyResult<Value> {
    Ok(get(v, key)?.cloned().unwrap_or(default))
}

/// `v.get(key)` with a key that is any value (unhashable keys raise TypeError).
pub fn get_any<'a>(v: &'a Value, key: &Value) -> PyResult<Option<&'a Value>> {
    if !is_dict(v) {
        return Err(format!(
            "AttributeError: '{}' object has no attribute 'get'",
            tname(v)
        ));
    }
    match key {
        Value::String(k) => Ok(v.as_object().and_then(|m| m.get(k))),
        Value::Array(_) => Err("TypeError: unhashable type: 'list'".into()),
        k if is_dict(k) => Err("TypeError: unhashable type: 'dict'".into()),
        // JSON objects only have str keys: any other hashable key is absent.
        _ => Ok(None),
    }
}

/// `v[key]` with a str key.
pub fn getitem<'a>(v: &'a Value, key: &str) -> PyResult<&'a Value> {
    match tname(v) {
        "dict" => v
            .as_object()
            .and_then(|m| m.get(key))
            .ok_or_else(|| format!("KeyError: {}", pycompat::str_repr(key))),
        "str" => Err("TypeError: string indices must be integers, not 'str'".into()),
        "list" => Err("TypeError: list indices must be integers or slices, not str".into()),
        "tuple" => Err("TypeError: tuple indices must be integers or slices, not str".into()),
        other => Err(format!("TypeError: '{other}' object is not subscriptable")),
    }
}

/// `os.fspath(v)` for the first argument of `open`/`join`.
pub fn fspath(v: &Value) -> PyResult<&str> {
    match v {
        Value::String(s) => Ok(s),
        other => Err(format!(
            "TypeError: expected str, bytes or os.PathLike object, not {}",
            tname(other)
        )),
    }
}

/// `os.path.join(a, *p)` (posixpath).
pub fn join(a: &Value, p: &[&Value]) -> PyResult<String> {
    let mut path = fspath(a)?.to_string();
    for b in p {
        let Value::String(b) = b else {
            return Err(format!(
                "TypeError: join() argument must be str, bytes, or os.PathLike object, not '{}'",
                tname(b)
            ));
        };
        join_str(&mut path, b);
    }
    Ok(path)
}

/// `os.path.join` on strings.
pub fn join_str(path: &mut String, b: &str) {
    if b.starts_with('/') || path.is_empty() {
        *path = b.to_string();
    } else if path.ends_with('/') {
        path.push_str(b);
    } else {
        path.push('/');
        path.push_str(b);
    }
}

pub fn pjoin(parts: &[&str]) -> String {
    let mut path = parts.first().map(|s| s.to_string()).unwrap_or_default();
    for b in &parts[1..] {
        join_str(&mut path, b);
    }
    path
}

/// `os.path.dirname`.
pub fn dirname(p: &str) -> String {
    let i = p.rfind('/').map_or(0, |i| i + 1);
    let head = &p[..i];
    if !head.is_empty() && head.chars().any(|c| c != '/') {
        head.trim_end_matches('/').to_string()
    } else {
        head.to_string()
    }
}

/// `os.path.basename`.
pub fn basename(p: &str) -> &str {
    p.rfind('/').map_or(p, |i| &p[i + 1..])
}

/// `os.path.isfile` (False on any error, NUL included).
pub fn isfile(p: &str) -> bool {
    !p.contains('\0') && std::fs::metadata(p).is_ok_and(|m| m.is_file())
}

/// `os.path.isdir`.
pub fn isdir(p: &str) -> bool {
    !p.contains('\0') && std::fs::metadata(p).is_ok_and(|m| m.is_dir())
}

/// The OSError subclass CPython raises for an errno.
pub fn os_error_class(errno: i32) -> &'static str {
    match errno {
        1 | 13 => "PermissionError",
        2 => "FileNotFoundError",
        3 => "ProcessLookupError",
        4 => "InterruptedError",
        10 => "ChildProcessError",
        11 | 114 | 115 => "BlockingIOError",
        17 => "FileExistsError",
        20 => "NotADirectoryError",
        21 => "IsADirectoryError",
        32 | 108 => "BrokenPipeError",
        104 => "ConnectionResetError",
        110 => "TimeoutError",
        111 => "ConnectionRefusedError",
        _ => "OSError",
    }
}

/// `strerror(errno)` as Python prints it.
pub fn strerror(errno: i32) -> String {
    let s = std::io::Error::from_raw_os_error(errno).to_string();
    match s.rfind(" (os error ") {
        Some(i) => s[..i].to_string(),
        None => s,
    }
}

/// `str(OSError(errno, strerror, filename))` with its class.
pub fn os_error(e: &std::io::Error, filename: Option<&str>) -> String {
    let errno = e.raw_os_error().unwrap_or(0);
    let mut msg = format!(
        "{}: [Errno {errno}] {}",
        os_error_class(errno),
        strerror(errno)
    );
    if let Some(f) = filename {
        msg.push_str(": ");
        msg.push_str(&pycompat::str_repr(f));
    }
    msg
}

/// `open(path)` + read, as text (UTF-8), with Python's errors.
pub fn read_text(path: &str) -> PyResult<String> {
    let bytes = read_bytes(path)?;
    String::from_utf8(bytes).map_err(|e| {
        let pos = e.utf8_error().valid_up_to();
        format!("UnicodeDecodeError: 'utf-8' codec can't decode byte at position {pos}")
    })
}

/// `open(path, "rb").read()` with Python's errors.
pub fn read_bytes(path: &str) -> PyResult<Vec<u8>> {
    if path.contains('\0') {
        return Err("ValueError: embedded null byte".into());
    }
    if std::fs::metadata(path).is_ok_and(|m| m.is_dir()) {
        return Err(format!(
            "IsADirectoryError: [Errno 21] Is a directory: {}",
            pycompat::str_repr(path)
        ));
    }
    std::fs::read(path).map_err(|e| os_error(&e, Some(path)))
}

/// `json.load(open(path))` as bridge values.
pub fn json_load(path: &str) -> PyResult<Value> {
    let text = read_text(path)?;
    pycompat::json::loads_py(&text)
        .map(|j| from_pyjson(&j))
        .map_err(|e| format!("json.decoder.JSONDecodeError: {e}"))
}

pub fn from_pyjson(v: &PyJson) -> Value {
    match v {
        PyJson::Null => Value::Null,
        PyJson::Bool(b) => Value::Bool(*b),
        PyJson::Int(i) => {
            if let Ok(v) = i64::try_from(*i) {
                Value::from(v)
            } else if let Ok(v) = u64::try_from(*i) {
                Value::from(v)
            } else {
                serde_json::json!({"$int": i.to_string()})
            }
        }
        PyJson::Float(f) => float_value(*f),
        PyJson::Str(s) => Value::String(s.clone()),
        PyJson::List(a) => Value::Array(a.iter().map(from_pyjson).collect()),
        PyJson::Dict(items) => {
            let mut m = Map::new();
            for (k, v) in items {
                m.insert(k.clone(), from_pyjson(v));
            }
            Value::Object(m)
        }
    }
}

pub fn to_pyjson(v: &Value) -> PyJson {
    match v {
        Value::Null => PyJson::Null,
        Value::Bool(b) => PyJson::Bool(*b),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                PyJson::Int(i128::from(i))
            } else if let Some(u) = n.as_u64() {
                PyJson::Int(i128::from(u))
            } else {
                PyJson::Float(n.as_f64().unwrap_or(f64::NAN))
            }
        }
        Value::String(s) => PyJson::Str(s.clone()),
        Value::Array(a) => PyJson::List(a.iter().map(to_pyjson).collect()),
        Value::Object(m) => match marker(v) {
            Some(("$num", Value::String(s))) => PyJson::Float(match s.as_str() {
                "NaN" => f64::NAN,
                "Infinity" => f64::INFINITY,
                "-Infinity" => f64::NEG_INFINITY,
                _ => -0.0,
            }),
            Some(("$int", Value::String(s))) => PyJson::Int(s.parse().unwrap_or(0)),
            _ => PyJson::Dict(m.iter().map(|(k, v)| (k.clone(), to_pyjson(v))).collect()),
        },
    }
}

pub fn float_value(f: f64) -> Value {
    if f.is_nan() {
        serde_json::json!({"$num": "NaN"})
    } else if f == f64::INFINITY {
        serde_json::json!({"$num": "Infinity"})
    } else if f == f64::NEG_INFINITY {
        serde_json::json!({"$num": "-Infinity"})
    } else if f == 0.0 && f.is_sign_negative() {
        serde_json::json!({"$num": "-0"})
    } else {
        serde_json::Number::from_f64(f).map_or(Value::Null, Value::Number)
    }
}

/// `list(v)` / iteration: str yields characters, dict its keys.
pub fn iterate(v: &Value) -> PyResult<Vec<Value>> {
    match tname(v) {
        "str" => Ok(v
            .as_str()
            .unwrap_or("")
            .chars()
            .map(|c| Value::String(c.to_string()))
            .collect()),
        "list" => Ok(v.as_array().cloned().unwrap_or_default()),
        "tuple" | "set" => Ok(marker(v)
            .and_then(|(_, a)| a.as_array().cloned())
            .unwrap_or_default()),
        "dict" => Ok(v
            .as_object()
            .map(|m| m.keys().map(|k| Value::String(k.clone())).collect())
            .unwrap_or_default()),
        other => Err(format!("TypeError: '{other}' object is not iterable")),
    }
}

/// `shlex.join(argv)`.
pub fn shlex_join(argv: &Value) -> PyResult<(Vec<String>, String)> {
    let items = iterate(argv)?;
    let mut words = Vec::with_capacity(items.len());
    for it in &items {
        match it {
            Value::String(s) => words.push(s.clone()),
            other => {
                return Err(format!(
                    "TypeError: expected string or bytes-like object, got '{}'",
                    tname(other)
                ));
            }
        }
    }
    let joined = pycompat::shlex::join(&words);
    Ok((words, joined))
}

/// The last `n` characters of `s` (`s[-n:]`).
pub fn tail_chars(s: &str, n: usize) -> &str {
    let count = s.chars().count();
    if count <= n {
        return s;
    }
    let skip = count - n;
    let idx = s.char_indices().nth(skip).map_or(s.len(), |(i, _)| i);
    &s[idx..]
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn path_helpers_follow_posixpath() {
        assert_eq!(pjoin(&["a/", "b"]), "a/b");
        assert_eq!(pjoin(&["a", "/b"]), "/b");
        assert_eq!(pjoin(&["", "b"]), "b");
        assert_eq!(pjoin(&["a", ""]), "a/");
        assert_eq!(dirname("a//b"), "a");
        assert_eq!(dirname("/b"), "/");
        assert_eq!(dirname("b"), "");
        assert_eq!(basename("dir/"), "");
        assert_eq!(basename("a//b"), "b");
    }

    #[test]
    fn python_values() {
        assert_eq!(
            repr(&json!({"a": [1, 2.5, null, true]})),
            "{'a': [1, 2.5, None, True]}"
        );
        assert!(!truthy(&json!({"$num": "-0"})));
        assert_eq!(tname(&json!({"$tuple": [1]})), "tuple");
        assert_eq!(shlex_join(&json!("ab")).map(|r| r.1), Ok("a b".to_string()));
        assert!(shlex_join(&json!(["a", 1])).is_err());
        assert_eq!(tail_chars("héllo", 3), "llo");
    }
}
