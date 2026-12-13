//! Python bindings for `weightless/scripts/dash.py`: generated from the signatures in `port.rs` by rust-anything.
//! Regenerate with `rust-anything refresh` after changing them.

#![allow(clippy::too_many_arguments)]
// Without the module (a front door links the crate as a plain library) nothing calls these.
#![cfg_attr(not(feature = "python-module"), allow(dead_code, unused_imports))]

use pyo3::prelude::*;

pub mod js;
pub mod port;

/// mimalloc: faster than the system allocator per call, and batches on all cores do not
/// serialize on it.
#[cfg(feature = "global-allocator")]
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

pub mod pyconv;
pub mod pynum;

#[allow(unused_imports)]
use pynum::Num;

fn encoded_error(message: &str) -> Option<PyErr> {
    let value: serde_json::Value = serde_json::from_str(message).ok()?;
    let error = value.get("$error")?;
    let kind = error.get("type")?.as_str()?;
    let encoded = error.get("message")?;
    Python::attach(|py| {
        use pyo3::types::{PyList, PyString, PyType};

        const ORIGINAL_PACKAGES: &[&str] = &["dash"];
        let (marker, inner) = encoded.as_object()?.iter().next()?;
        let points = match marker.as_str() {
            "$utf16" => inner
                .as_array()?
                .iter()
                .map(|unit| {
                    let unit = unit.as_u64()?;
                    (unit <= u16::MAX as u64).then_some(unit as u32)
                })
                .collect::<Option<Vec<_>>>()?,
            "$codepoints" => inner
                .as_array()?
                .iter()
                .map(|point| {
                    let point = point.as_u64()?;
                    (point <= 0x10FFFF).then_some(point as u32)
                })
                .collect::<Option<Vec<_>>>()?,
            _ => return None,
        };
        let builtins = py.import("builtins").ok()?;
        let chr = builtins.getattr("chr").ok()?;
        let chars = PyList::empty(py);
        for point in points {
            chars.append(chr.call1((point,)).ok()?).ok()?;
        }
        let text = PyString::new(py, "").call_method1("join", (chars,)).ok()?;
        let (module, name) = kind.rsplit_once('.').unwrap_or(("builtins", kind));
        let target = if module == "builtins" {
            builtins.into_any()
        } else {
            let loaded = py.import("sys").ok()?.getattr("modules").ok()?;
            let top = module.split('.').next().unwrap_or(module);
            match loaded.get_item(module) {
                Ok(module) => module,
                Err(_) if ORIGINAL_PACKAGES.contains(&top) => py.import(module).ok()?.into_any(),
                Err(_) => return None,
            }
        };
        let class = target.getattr(name).ok()?.cast_into::<PyType>().ok()?;
        if !class
            .is_subclass_of::<pyo3::exceptions::PyException>()
            .ok()?
        {
            return None;
        }
        let value = if kind == "KeyError" {
            let key = py
                .import("ast")
                .ok()?
                .call_method1("literal_eval", (&text,))
                .ok()?;
            class.call1((key,)).ok()?
        } else {
            match class.call1((&text,)) {
                Ok(value) if value.is_instance(&class).ok()? => value,
                _ => {
                    let value = class.call_method1("__new__", (&class, &text)).ok()?;
                    if !value.is_instance(&class).ok()? {
                        return None;
                    }
                    py.import("builtins")
                        .ok()?
                        .getattr("BaseException")
                        .ok()?
                        .getattr("args")
                        .ok()?
                        .call_method1("__set__", (&value, (&text,)))
                        .ok()?;
                    value
                }
            }
        };
        Some(PyErr::from_value(value))
    })
}

fn error(message: String) -> PyErr {
    if let Some(error) = encoded_error(&message) {
        return error;
    }
    use pyo3::exceptions as e;
    const ORIGINAL_PACKAGES: &[&str] = &["dash"];
    /// The subclass that prints the message, made once per original class and kept, so every raise
    /// of the class gives the same type. It pickles through `_unpickled_error`, since pickle looks the
    /// name up and finds the original.
    fn printing<'py>(
        py: Python<'py>,
        class: &Bound<'py, pyo3::types::PyType>,
        base_str: &Bound<'py, PyAny>,
    ) -> Option<Bound<'py, pyo3::types::PyType>> {
        static MADE: pyo3::sync::PyOnceLock<Py<pyo3::types::PyDict>> =
            pyo3::sync::PyOnceLock::new();
        let made = MADE
            .get_or_init(py, || pyo3::types::PyDict::new(py).unbind())
            .bind(py);
        if let Ok(Some(found)) = made.get_item(class) {
            return found.cast_into().ok();
        }
        let attrs = pyo3::types::PyDict::new(py);
        attrs.set_item("__str__", base_str).ok()?;
        for key in ["__module__", "__qualname__", "__doc__"] {
            attrs.set_item(key, class.getattr(key).ok()?).ok()?;
        }
        static REDUCE: pyo3::sync::PyOnceLock<Option<Py<PyAny>>> = pyo3::sync::PyOnceLock::new();
        let reduce = REDUCE.get_or_init(py, || {
            let rebuild = NATIVE.get(py)?.bind(py).getattr("_unpickled_error").ok()?;
            let globals = pyo3::types::PyDict::new(py);
            py.run(
                cr"
def make(rebuild):
    def __reduce__(self):
        kind = f'{type(self).__module__}.{type(self).__name__}'
        state = getattr(self, '__dict__', None)
        return (rebuild, (kind, str(self)), state) if state else (rebuild, (kind, str(self)))
    return __reduce__
",
                Some(&globals),
                None,
            )
            .ok()?;
            Some(
                globals
                    .get_item("make")
                    .ok()??
                    .call1((rebuild,))
                    .ok()?
                    .unbind(),
            )
        });
        if let Some(reduce) = reduce {
            attrs.set_item("__reduce__", reduce.bind(py)).ok()?;
        }
        let built = py
            .import("builtins")
            .ok()?
            .getattr("type")
            .ok()?
            .call1((class.name().ok()?, (class,), attrs))
            .ok()?;
        let kept = made
            .call_method1("setdefault", (class, &built))
            .unwrap_or(built);
        kept.cast_into().ok()
    }
    /// The class made without running its `__init__`, for a constructor that takes other arguments
    /// than the message (or none): `__new__` keeps the message as the exception's `args`. A class
    /// whose own `__str__` reads what its `__init__` would have set is raised through a subclass of
    /// the same name and module that prints the message, so `except` on the class still catches it.
    fn without_init<'py>(
        py: Python<'py>,
        class: &Bound<'py, pyo3::types::PyType>,
        text: &str,
    ) -> Option<Bound<'py, PyAny>> {
        let builtins = py.import("builtins").ok()?;
        let base_str = builtins
            .getattr("BaseException")
            .ok()?
            .getattr("__str__")
            .ok()?;
        let target = if class.getattr("__str__").ok()?.is(&base_str) {
            class.clone()
        } else {
            printing(py, class, &base_str)?
        };
        let value = target.call_method1("__new__", (&target, text)).ok()?;
        // A `__new__` of the class's own may hand back another object: leave that one alone.
        if !value.is_instance(class).ok()? {
            return None;
        }
        // It may also drop its arguments: the message goes in `args` either way, through
        // `BaseException.args` itself, since the class may override `__setattr__`.
        builtins
            .getattr("BaseException")
            .ok()?
            .getattr("args")
            .ok()?
            .call_method1("__set__", (&value, (text,)))
            .ok()?;
        Some(value)
    }
    /// `Err("Kind: text")` for a `Kind` the match below does not know: a built-in exception's name or
    /// `package.module.Class`, called with the text, or made without its `__init__` when that takes
    /// other arguments. None when it names no `Exception` subclass or no instance can be made.
    fn named_error(kind: &str, text: &str) -> Option<PyErr> {
        Python::attach(|py| {
            // Each dotted part must be a Python identifier, by Python's own rules (`str.isidentifier`).
            let identifier = |part: &str| {
                pyo3::types::PyString::new(py, part)
                    .call_method0("isidentifier")
                    .and_then(|ok| ok.extract::<bool>())
                    .unwrap_or(false)
            };
            if !kind.split('.').all(identifier) {
                return None;
            }
            let (module, name) = kind.rsplit_once('.').unwrap_or(("builtins", kind));
            let target_mod = if module == "builtins" {
                py.import("builtins").ok()?.into_any()
            } else {
                let sys_modules = py.import("sys").ok()?.getattr("modules").ok()?;
                let top = module.split('.').next().unwrap_or(module);
                match sys_modules.get_item(module) {
                    Ok(loaded) => loaded,
                    Err(_) if ORIGINAL_PACKAGES.contains(&top) => {
                        py.import(module).ok()?.into_any()
                    }
                    Err(_) => return None,
                }
            };
            let class = target_mod.getattr(name).ok()?;
            let class = class.cast_into::<pyo3::types::PyType>().ok()?;
            if !class
                .is_subclass_of::<pyo3::exceptions::PyException>()
                .ok()?
            {
                return None;
            }
            let value = match class.call1((text,)) {
                Ok(value) if value.is_instance(&class).ok()? => value,
                _ => without_init(py, &class, text)?,
            };
            Some(PyErr::from_value(value))
        })
    }
    let (kind, text) = message.split_once(": ").unwrap_or(("", message.as_str()));
    let text = text.to_string();
    match kind {
        "TypeError" => e::PyTypeError::new_err(text),
        "KeyError" => key_error(text),
        "IndexError" => e::PyIndexError::new_err(text),
        "OverflowError" => e::PyOverflowError::new_err(text),
        "ZeroDivisionError" => e::PyZeroDivisionError::new_err(text),
        "AttributeError" => e::PyAttributeError::new_err(text),
        "RuntimeError" => e::PyRuntimeError::new_err(text),
        "NotImplementedError" => e::PyNotImplementedError::new_err(text),
        "LookupError" => e::PyLookupError::new_err(text),
        "ArithmeticError" => e::PyArithmeticError::new_err(text),
        "UnicodeError" => e::PyUnicodeError::new_err(text),
        "ValueError" => e::PyValueError::new_err(text),
        _ => named_error(kind, &text).unwrap_or_else(|| e::PyValueError::new_err(message)),
    }
}

fn key_error(text: String) -> PyErr {
    if text.is_empty() {
        return pyo3::exceptions::PyKeyError::new_err(());
    }
    let key = Python::attach(|py| {
        let literal = py
            .import("ast")
            .ok()?
            .call_method1("literal_eval", (&text,))
            .ok()
            .filter(|key| {
                key.repr()
                    .and_then(|r| r.extract::<String>())
                    .is_ok_and(|r| r == text)
            });
        if let Some(key) = literal {
            return Some(key.unbind());
        }
        static PRINTED: pyo3::sync::PyOnceLock<Option<Py<PyAny>>> = pyo3::sync::PyOnceLock::new();
        let printed = PRINTED.get_or_init(py, || {
            let globals = pyo3::types::PyDict::new(py);
            py.run(
                cr"
class KeyText(str):
    __slots__ = ()
    def __repr__(self):
        return str.__str__(self)
    def __reduce__(self):
        return (str, (str.__str__(self),))
",
                Some(&globals),
                None,
            )
            .ok()?;
            Some(globals.get_item("KeyText").ok()??.unbind())
        });
        Some(printed.as_ref()?.bind(py).call1((&text,)).ok()?.unbind())
    });
    match key {
        Some(key) => pyo3::exceptions::PyKeyError::new_err((key,)),
        None => pyo3::exceptions::PyKeyError::new_err(text),
    }
}

/// The native module, kept so `error()` can name `_unpickled_error` for pickle.
static NATIVE: pyo3::sync::PyOnceLock<Py<PyModule>> = pyo3::sync::PyOnceLock::new();

/// What unpickling (or copying) an error of an original class calls: the error `error()` raises
/// for `kind: text`.
#[pyfunction]
#[pyo3(name = "_unpickled_error")]
fn unpickled_error(py: Python<'_>, kind: &str, text: &str) -> Py<PyAny> {
    error(format!("{kind}: {text}"))
        .value(py)
        .clone()
        .into_any()
        .unbind()
}

mod py_str {
    use pyo3::prelude::*;
    use pyo3::types::PyString;

    fn lone(obj: &Bound<'_, PyAny>) -> bool {
        obj.is_instance_of::<PyString>() && obj.extract::<String>().is_err()
    }

    fn refused(name: &str) -> PyErr {
        pyo3::exceptions::PyTypeError::new_err(format!(
            "argument '{name}': str holds a lone surrogate, which a Rust String cannot hold"
        ))
    }

    #[allow(dead_code)]
    fn one(obj: &Bound<'_, PyAny>, name: &str) -> PyResult<String> {
        obj.extract::<String>()
            .map_err(|e| if lone(obj) { refused(name) } else { e })
    }

    #[allow(dead_code)]
    fn optional(obj: &Bound<'_, PyAny>, name: &str) -> PyResult<Option<String>> {
        if obj.is_none() {
            Ok(None)
        } else {
            one(obj, name).map(Some)
        }
    }

    #[allow(dead_code)]
    fn list(obj: &Bound<'_, PyAny>, name: &str) -> PyResult<Vec<String>> {
        obj.extract::<Vec<String>>().map_err(|e| {
            let holds_lone = !obj.is_instance_of::<PyString>()
                && obj
                    .try_iter()
                    .is_ok_and(|items| items.flatten().any(|x| lone(&x)));
            if holds_lone { refused(name) } else { e }
        })
    }

    pub fn one_base(obj: &Bound<'_, PyAny>) -> PyResult<String> {
        one(obj, "base")
    }

    pub fn one_content(obj: &Bound<'_, PyAny>) -> PyResult<String> {
        one(obj, "content")
    }

    pub fn one_key(obj: &Bound<'_, PyAny>) -> PyResult<String> {
        one(obj, "key")
    }

    pub fn one_label(obj: &Bound<'_, PyAny>) -> PyResult<String> {
        one(obj, "label")
    }

    pub fn one_labels(obj: &Bound<'_, PyAny>) -> PyResult<String> {
        one(obj, "labels")
    }

    pub fn one_line(obj: &Bound<'_, PyAny>) -> PyResult<String> {
        one(obj, "line")
    }

    pub fn one_model(obj: &Bound<'_, PyAny>) -> PyResult<String> {
        one(obj, "model")
    }

    pub fn one_name(obj: &Bound<'_, PyAny>) -> PyResult<String> {
        one(obj, "name")
    }

    pub fn one_nonce(obj: &Bound<'_, PyAny>) -> PyResult<String> {
        one(obj, "nonce")
    }

    pub fn one_path(obj: &Bound<'_, PyAny>) -> PyResult<String> {
        one(obj, "path")
    }

    pub fn one_target(obj: &Bound<'_, PyAny>) -> PyResult<String> {
        one(obj, "target")
    }

    pub fn one_text(obj: &Bound<'_, PyAny>) -> PyResult<String> {
        one(obj, "text")
    }

    pub fn one_url(obj: &Bound<'_, PyAny>) -> PyResult<String> {
        one(obj, "url")
    }

    pub fn optional_error(obj: &Bound<'_, PyAny>) -> PyResult<Option<String>> {
        optional(obj, "error")
    }
}

fn palette_inner(enabled: bool) -> Result<serde_json::Value, String> {
    let out = port::palette(enabled)?;
    Ok(out)
}

/// `palette`.
#[pyfunction]
#[pyo3(name = "palette", signature = (enabled))]
fn palette_py(py: Python<'_>, enabled: bool) -> PyResult<Py<PyAny>> {
    palette_inner(enabled)
        .map_err(crate::error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn gauge_inner(c: Bound<'_, PyAny>, pct: f64) -> Result<String, String> {
    let c: serde_json::Value = crate::pyconv::FromPy::from_py(&c)?;
    let out = port::gauge(c, pct)?;
    Ok(out)
}

/// `gauge`.
#[pyfunction]
#[pyo3(name = "gauge", signature = (c, pct))]
fn gauge_py(c: Bound<'_, PyAny>, pct: f64) -> PyResult<String> {
    gauge_inner(c, pct).map_err(crate::error)
}

fn fetch_inner(url: String, timeout: f64) -> Result<String, String> {
    let out = port::fetch(url, timeout)?;
    Ok(out)
}

/// `fetch`.
#[pyfunction]
#[pyo3(name = "fetch", signature = (url, timeout=5.0))]
fn fetch_py(
    #[pyo3(from_py_with = crate::py_str::one_url)] url: String,
    timeout: f64,
) -> PyResult<String> {
    fetch_inner(url, timeout).map_err(crate::error)
}

fn parse_metrics_inner(text: String) -> Result<serde_json::Value, String> {
    let out = port::parse_metrics(text)?;
    Ok(out)
}

/// `parse_metrics`.
#[pyfunction]
#[pyo3(name = "parse_metrics", signature = (text))]
fn parse_metrics_py(
    py: Python<'_>,
    #[pyo3(from_py_with = crate::py_str::one_text)] text: String,
) -> PyResult<Py<PyAny>> {
    parse_metrics_inner(text)
        .map_err(crate::error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn series_inner(m: Bound<'_, PyAny>, name: String) -> Result<Vec<serde_json::Value>, String> {
    let m: serde_json::Value = crate::pyconv::FromPy::from_py(&m)?;
    let out = port::series(m, name)?;
    Ok(out)
}

/// `series`.
#[pyfunction]
#[pyo3(name = "series", signature = (m, name))]
fn series_py(
    py: Python<'_>,
    m: Bound<'_, PyAny>,
    #[pyo3(from_py_with = crate::py_str::one_name)] name: String,
) -> PyResult<Py<PyAny>> {
    series_inner(m, name)
        .map_err(crate::error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn has_inner(m: Bound<'_, PyAny>, name: String) -> Result<bool, String> {
    let m: serde_json::Value = crate::pyconv::FromPy::from_py(&m)?;
    let out = port::has(m, name)?;
    Ok(out)
}

/// `has`.
#[pyfunction]
#[pyo3(name = "has", signature = (m, name))]
fn has_py(
    m: Bound<'_, PyAny>,
    #[pyo3(from_py_with = crate::py_str::one_name)] name: String,
) -> PyResult<bool> {
    has_inner(m, name).map_err(crate::error)
}

fn g_inner(m: Bound<'_, PyAny>, name: String, default: f64) -> Result<serde_json::Value, String> {
    let m: serde_json::Value = crate::pyconv::FromPy::from_py(&m)?;
    let out = port::g(m, name, default)?;
    Ok(out)
}

/// `g`.
#[pyfunction]
#[pyo3(name = "g", signature = (m, name, default=0.0))]
fn g_py(
    py: Python<'_>,
    m: Bound<'_, PyAny>,
    #[pyo3(from_py_with = crate::py_str::one_name)] name: String,
    default: f64,
) -> PyResult<Py<PyAny>> {
    g_inner(m, name, default)
        .map_err(crate::error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn gmean_inner(
    m: Bound<'_, PyAny>,
    name: String,
    default: f64,
) -> Result<serde_json::Value, String> {
    let m: serde_json::Value = crate::pyconv::FromPy::from_py(&m)?;
    let out = port::gmean(m, name, default)?;
    Ok(out)
}

/// `gmean`.
#[pyfunction]
#[pyo3(name = "gmean", signature = (m, name, default=0.0))]
fn gmean_py(
    py: Python<'_>,
    m: Bound<'_, PyAny>,
    #[pyo3(from_py_with = crate::py_str::one_name)] name: String,
    default: f64,
) -> PyResult<Py<PyAny>> {
    gmean_inner(m, name, default)
        .map_err(crate::error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn label_inner(labels: String, key: String) -> Result<Option<String>, String> {
    let out = port::label(labels, key)?;
    Ok(out)
}

/// `label`.
#[pyfunction]
#[pyo3(name = "label", signature = (labels, key))]
fn label_py(
    #[pyo3(from_py_with = crate::py_str::one_labels)] labels: String,
    #[pyo3(from_py_with = crate::py_str::one_key)] key: String,
) -> PyResult<Option<String>> {
    label_inner(labels, key).map_err(crate::error)
}

fn buckets_inner(m: Bound<'_, PyAny>, name: String) -> Result<serde_json::Value, String> {
    let m: serde_json::Value = crate::pyconv::FromPy::from_py(&m)?;
    let out = port::buckets(m, name)?;
    Ok(out)
}

/// `buckets`.
#[pyfunction]
#[pyo3(name = "buckets", signature = (m, name))]
fn buckets_py(
    py: Python<'_>,
    m: Bound<'_, PyAny>,
    #[pyo3(from_py_with = crate::py_str::one_name)] name: String,
) -> PyResult<Py<PyAny>> {
    buckets_inner(m, name)
        .map_err(crate::error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn spark_inner(vals: Bound<'_, PyAny>, width: Option<i64>) -> Result<String, String> {
    let vals: serde_json::Value = crate::pyconv::FromPy::from_py(&vals)?;
    let out = port::spark(vals, width)?;
    Ok(out)
}

/// `spark`.
#[pyfunction]
#[pyo3(name = "spark", signature = (vals, width=None))]
fn spark_py(vals: Bound<'_, PyAny>, width: Option<i64>) -> PyResult<String> {
    spark_inner(vals, width).map_err(crate::error)
}

fn visible_inner(line: String) -> Result<i64, String> {
    let out = port::visible(line)?;
    Ok(out)
}

/// `visible`.
#[pyfunction]
#[pyo3(name = "visible", signature = (line))]
fn visible_py(#[pyo3(from_py_with = crate::py_str::one_line)] line: String) -> PyResult<i64> {
    visible_inner(line).map_err(crate::error)
}

fn clip_inner(line: String, width: Option<i64>) -> Result<String, String> {
    let out = port::clip(line, width)?;
    Ok(out)
}

/// `clip`.
#[pyfunction]
#[pyo3(name = "clip", signature = (line, width))]
fn clip_py(
    #[pyo3(from_py_with = crate::py_str::one_line)] line: String,
    width: Option<i64>,
) -> PyResult<String> {
    clip_inner(line, width).map_err(crate::error)
}

fn human_inner(n: f64) -> Result<String, String> {
    let out = port::human(n)?;
    Ok(out)
}

/// `human`.
#[pyfunction]
#[pyo3(name = "human", signature = (n))]
fn human_py(n: f64) -> PyResult<String> {
    human_inner(n).map_err(crate::error)
}

fn fmt_rate_inner(n: Option<f64>) -> Result<String, String> {
    let out = port::fmt_rate(n)?;
    Ok(out)
}

/// `fmt_rate`.
#[pyfunction]
#[pyo3(name = "fmt_rate", signature = (n))]
fn fmt_rate_py(n: Option<f64>) -> PyResult<String> {
    fmt_rate_inner(n).map_err(crate::error)
}

fn fmt_secs_inner(s: Option<f64>) -> Result<String, String> {
    let out = port::fmt_secs(s)?;
    Ok(out)
}

/// `fmt_secs`.
#[pyfunction]
#[pyo3(name = "fmt_secs", signature = (s))]
fn fmt_secs_py(s: Option<f64>) -> PyResult<String> {
    fmt_secs_inner(s).map_err(crate::error)
}

fn fmt_pct_inner(p: Option<f64>) -> Result<String, String> {
    let out = port::fmt_pct(p)?;
    Ok(out)
}

/// `fmt_pct`.
#[pyfunction]
#[pyo3(name = "fmt_pct", signature = (p))]
fn fmt_pct_py(p: Option<f64>) -> PyResult<String> {
    fmt_pct_inner(p).map_err(crate::error)
}

fn fmt_ctx_inner(n: i64) -> Result<String, String> {
    let out = port::fmt_ctx(n)?;
    Ok(out)
}

/// `fmt_ctx`.
#[pyfunction]
#[pyo3(name = "fmt_ctx", signature = (n))]
fn fmt_ctx_py(n: i64) -> PyResult<String> {
    fmt_ctx_inner(n).map_err(crate::error)
}

fn fmt_dur_inner(seconds: Bound<'_, PyAny>) -> Result<String, String> {
    let seconds: serde_json::Value = crate::pyconv::FromPy::from_py(&seconds)?;
    let out = port::fmt_dur(seconds)?;
    Ok(out)
}

/// `fmt_dur`.
#[pyfunction]
#[pyo3(name = "fmt_dur", signature = (seconds))]
fn fmt_dur_py(seconds: Bound<'_, PyAny>) -> PyResult<String> {
    fmt_dur_inner(seconds).map_err(crate::error)
}

fn fetch_json_inner(base: String, path: String, timeout: f64) -> Result<serde_json::Value, String> {
    let out = port::fetch_json(base, path, timeout)?;
    Ok(out)
}

/// `fetch_json`.
#[pyfunction]
#[pyo3(name = "fetch_json", signature = (base, path, timeout))]
fn fetch_json_py(
    py: Python<'_>,
    #[pyo3(from_py_with = crate::py_str::one_base)] base: String,
    #[pyo3(from_py_with = crate::py_str::one_path)] path: String,
    timeout: f64,
) -> PyResult<Py<PyAny>> {
    fetch_json_inner(base, path, timeout)
        .map_err(crate::error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn lane_info_inner(base: String, timeout: f64) -> Result<serde_json::Value, String> {
    let out = port::lane_info(base, timeout)?;
    Ok(out)
}

/// `lane_info`.
#[pyfunction]
#[pyo3(name = "lane_info", signature = (base, timeout))]
fn lane_info_py(
    py: Python<'_>,
    #[pyo3(from_py_with = crate::py_str::one_base)] base: String,
    timeout: f64,
) -> PyResult<Py<PyAny>> {
    lane_info_inner(base, timeout)
        .map_err(crate::error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn ratio_txt_inner(
    c: Bound<'_, PyAny>,
    current: Option<f64>,
    base: Option<f64>,
) -> Result<String, String> {
    let c: serde_json::Value = crate::pyconv::FromPy::from_py(&c)?;
    let out = port::ratio_txt(c, current, base)?;
    Ok(out)
}

/// `ratio_txt`.
#[pyfunction]
#[pyo3(name = "ratio_txt", signature = (c, current, base))]
fn ratio_txt_py(c: Bound<'_, PyAny>, current: Option<f64>, base: Option<f64>) -> PyResult<String> {
    ratio_txt_inner(c, current, base).map_err(crate::error)
}

fn render_inner(
    target: String,
    s: Bound<'_, PyAny>,
    c: Bound<'_, PyAny>,
    info: Option<Bound<'_, PyAny>>,
    width: Option<i64>,
    error: Option<String>,
    paused: bool,
    baseline: Option<Bound<'_, PyAny>>,
) -> Result<String, String> {
    let s: serde_json::Value = crate::pyconv::FromPy::from_py(&s)?;
    let c: serde_json::Value = crate::pyconv::FromPy::from_py(&c)?;
    let info: Option<serde_json::Value> = match &info {
        None => None,
        Some(v) => Some(crate::pyconv::FromPy::from_py(v)?),
    };
    let baseline: Option<serde_json::Value> = match &baseline {
        None => None,
        Some(v) => Some(crate::pyconv::FromPy::from_py(v)?),
    };
    let out = port::render(target, s, c, info, width, error, paused, baseline)?;
    Ok(out)
}

/// `render`.
#[pyfunction]
#[pyo3(name = "render", signature = (target, s, c, info=None, width=None, error=None, paused=false, baseline=None))]
fn render_py(
    #[pyo3(from_py_with = crate::py_str::one_target)] target: String,
    s: Bound<'_, PyAny>,
    c: Bound<'_, PyAny>,
    info: Option<Bound<'_, PyAny>>,
    width: Option<i64>,
    #[pyo3(from_py_with = crate::py_str::optional_error)] error: Option<String>,
    paused: bool,
    baseline: Option<Bound<'_, PyAny>>,
) -> PyResult<String> {
    render_inner(target, s, c, info, width, error, paused, baseline).map_err(crate::error)
}

fn baseline_key_inner(info: Bound<'_, PyAny>) -> Result<Option<String>, String> {
    let info: serde_json::Value = crate::pyconv::FromPy::from_py(&info)?;
    let out = port::baseline_key(info)?;
    Ok(out)
}

/// `baseline_key`.
#[pyfunction]
#[pyo3(name = "baseline_key", signature = (info))]
fn baseline_key_py(info: Bound<'_, PyAny>) -> PyResult<Option<String>> {
    baseline_key_inner(info).map_err(crate::error)
}

fn load_baselines_inner() -> Result<serde_json::Value, String> {
    let out = port::load_baselines()?;
    Ok(out)
}

/// `load_baselines`.
#[pyfunction]
#[pyo3(name = "load_baselines", signature = ())]
fn load_baselines_py(py: Python<'_>) -> PyResult<Py<PyAny>> {
    load_baselines_inner()
        .map_err(crate::error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn load_baseline_inner(info: Bound<'_, PyAny>) -> Result<Option<serde_json::Value>, String> {
    let info: serde_json::Value = crate::pyconv::FromPy::from_py(&info)?;
    let out = port::load_baseline(info)?;
    Ok(out)
}

/// `load_baseline`.
#[pyfunction]
#[pyo3(name = "load_baseline", signature = (info))]
fn load_baseline_py(py: Python<'_>, info: Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
    load_baseline_inner(info)
        .map_err(crate::error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn save_baseline_inner(info: Bound<'_, PyAny>, fields: Bound<'_, PyAny>) -> Result<String, String> {
    let info: serde_json::Value = crate::pyconv::FromPy::from_py(&info)?;
    let fields: serde_json::Value = crate::pyconv::FromPy::from_py(&fields)?;
    let out = port::save_baseline(info, fields)?;
    Ok(out)
}

/// `save_baseline`.
#[pyfunction]
#[pyo3(name = "save_baseline", signature = (info, fields))]
fn save_baseline_py(info: Bound<'_, PyAny>, fields: Bound<'_, PyAny>) -> PyResult<String> {
    save_baseline_inner(info, fields).map_err(crate::error)
}

fn bench_passage_inner() -> Result<String, String> {
    let out = port::bench_passage()?;
    Ok(out)
}

/// `bench_passage`.
#[pyfunction]
#[pyo3(name = "bench_passage", signature = ())]
fn bench_passage_py() -> PyResult<String> {
    bench_passage_inner().map_err(crate::error)
}

fn bench_cases_inner() -> Result<Vec<serde_json::Value>, String> {
    let out = port::bench_cases()?;
    Ok(out)
}

/// `bench_cases`.
#[pyfunction]
#[pyo3(name = "bench_cases", signature = ())]
fn bench_cases_py(py: Python<'_>) -> PyResult<Py<PyAny>> {
    bench_cases_inner()
        .map_err(crate::error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn counter_snapshot_inner(m: Bound<'_, PyAny>) -> Result<serde_json::Value, String> {
    let m: serde_json::Value = crate::pyconv::FromPy::from_py(&m)?;
    let out = port::counter_snapshot(m)?;
    Ok(out)
}

/// `counter_snapshot`.
#[pyfunction]
#[pyo3(name = "counter_snapshot", signature = (m))]
fn counter_snapshot_py(py: Python<'_>, m: Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
    counter_snapshot_inner(m)
        .map_err(crate::error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn wait_idle_inner(
    url: String,
    timeout: f64,
    deadline_s: f64,
) -> Result<serde_json::Value, String> {
    let out = port::wait_idle(url, timeout, deadline_s)?;
    Ok(out)
}

/// `wait_idle`.
#[pyfunction]
#[pyo3(name = "wait_idle", signature = (url, timeout, deadline_s))]
fn wait_idle_py(
    py: Python<'_>,
    #[pyo3(from_py_with = crate::py_str::one_url)] url: String,
    timeout: f64,
    deadline_s: f64,
) -> PyResult<Py<PyAny>> {
    wait_idle_inner(url, timeout, deadline_s)
        .map_err(crate::error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn await_counters_inner(
    url: String,
    timeout: f64,
    before: Bound<'_, PyAny>,
    n: i64,
    tries: i64,
    poll_s: f64,
) -> Result<serde_json::Value, String> {
    let before: serde_json::Value = crate::pyconv::FromPy::from_py(&before)?;
    let out = port::await_counters(url, timeout, before, n, tries, poll_s)?;
    Ok(out)
}

/// `await_counters`.
#[pyfunction]
#[pyo3(name = "await_counters", signature = (url, timeout, before, n, tries=20, poll_s=0.25))]
fn await_counters_py(
    py: Python<'_>,
    #[pyo3(from_py_with = crate::py_str::one_url)] url: String,
    timeout: f64,
    before: Bound<'_, PyAny>,
    n: i64,
    tries: i64,
    poll_s: f64,
) -> PyResult<Py<PyAny>> {
    await_counters_inner(url, timeout, before, n, tries, poll_s)
        .map_err(crate::error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn check_isolation_inner(
    before: Bound<'_, PyAny>,
    after: Bound<'_, PyAny>,
    n: i64,
    gen_tokens: f64,
) -> Result<serde_json::Value, String> {
    let before: serde_json::Value = crate::pyconv::FromPy::from_py(&before)?;
    let after: serde_json::Value = crate::pyconv::FromPy::from_py(&after)?;
    let out = port::check_isolation(before, after, n, gen_tokens)?;
    Ok(out)
}

/// `check_isolation`.
#[pyfunction]
#[pyo3(name = "check_isolation", signature = (before, after, n, gen_tokens))]
fn check_isolation_py(
    py: Python<'_>,
    before: Bound<'_, PyAny>,
    after: Bound<'_, PyAny>,
    n: i64,
    gen_tokens: f64,
) -> PyResult<Py<PyAny>> {
    check_isolation_inner(before, after, n, gen_tokens)
        .map_err(crate::error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn chat_completion_inner(
    base: String,
    model: String,
    content: String,
    max_tokens: i64,
    temperature: f64,
    timeout: f64,
) -> Result<serde_json::Value, String> {
    let out = port::chat_completion(base, model, content, max_tokens, temperature, timeout)?;
    Ok(out)
}

/// `chat_completion`.
#[pyfunction]
#[pyo3(name = "chat_completion", signature = (base, model, content, max_tokens, temperature, timeout))]
fn chat_completion_py(
    py: Python<'_>,
    #[pyo3(from_py_with = crate::py_str::one_base)] base: String,
    #[pyo3(from_py_with = crate::py_str::one_model)] model: String,
    #[pyo3(from_py_with = crate::py_str::one_content)] content: String,
    max_tokens: i64,
    temperature: f64,
    timeout: f64,
) -> PyResult<Py<PyAny>> {
    chat_completion_inner(base, model, content, max_tokens, temperature, timeout)
        .map_err(crate::error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn trial_row_inner(
    label: String,
    usage: Bound<'_, PyAny>,
    wall: f64,
    delta: Bound<'_, PyAny>,
) -> Result<serde_json::Value, String> {
    let usage: serde_json::Value = crate::pyconv::FromPy::from_py(&usage)?;
    let delta: serde_json::Value = crate::pyconv::FromPy::from_py(&delta)?;
    let out = port::trial_row(label, usage, wall, delta)?;
    Ok(out)
}

/// `trial_row`.
#[pyfunction]
#[pyo3(name = "trial_row", signature = (label, usage, wall, delta))]
fn trial_row_py(
    py: Python<'_>,
    #[pyo3(from_py_with = crate::py_str::one_label)] label: String,
    usage: Bound<'_, PyAny>,
    wall: f64,
    delta: Bound<'_, PyAny>,
) -> PyResult<Py<PyAny>> {
    trial_row_inner(label, usage, wall, delta)
        .map_err(crate::error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn run_trial_inner(
    args: Bound<'_, PyAny>,
    model: String,
    label: String,
    content: String,
    max_tokens: i64,
) -> Result<serde_json::Value, String> {
    let args: serde_json::Value = crate::pyconv::FromPy::from_py(&args)?;
    let out = port::run_trial(args, model, label, content, max_tokens)?;
    Ok(out)
}

/// `run_trial`.
#[pyfunction]
#[pyo3(name = "run_trial", signature = (args, model, label, content, max_tokens))]
fn run_trial_py(
    py: Python<'_>,
    args: Bound<'_, PyAny>,
    #[pyo3(from_py_with = crate::py_str::one_model)] model: String,
    #[pyo3(from_py_with = crate::py_str::one_label)] label: String,
    #[pyo3(from_py_with = crate::py_str::one_content)] content: String,
    max_tokens: i64,
) -> PyResult<Py<PyAny>> {
    run_trial_inner(args, model, label, content, max_tokens)
        .map_err(crate::error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn run_wave_inner(
    args: Bound<'_, PyAny>,
    model: String,
    nonce: String,
) -> Result<serde_json::Value, String> {
    let args: serde_json::Value = crate::pyconv::FromPy::from_py(&args)?;
    let out = port::run_wave(args, model, nonce)?;
    Ok(out)
}

/// `run_wave`.
#[pyfunction]
#[pyo3(name = "run_wave", signature = (args, model, nonce))]
fn run_wave_py(
    py: Python<'_>,
    args: Bound<'_, PyAny>,
    #[pyo3(from_py_with = crate::py_str::one_model)] model: String,
    #[pyo3(from_py_with = crate::py_str::one_nonce)] nonce: String,
) -> PyResult<Py<PyAny>> {
    run_wave_inner(args, model, nonce)
        .map_err(crate::error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn script_sha256_inner() -> Result<Option<String>, String> {
    let out = port::script_sha256()?;
    Ok(out)
}

/// `script_sha256`.
#[pyfunction]
#[pyo3(name = "script_sha256", signature = ())]
fn script_sha256_py() -> PyResult<Option<String>> {
    script_sha256_inner().map_err(crate::error)
}

fn positive_seconds_inner(value: Bound<'_, PyAny>) -> Result<serde_json::Value, String> {
    let value: serde_json::Value = crate::pyconv::FromPy::from_py(&value)?;
    let out = port::positive_seconds(value)?;
    Ok(out)
}

/// `positive_seconds`.
#[pyfunction]
#[pyo3(name = "positive_seconds", signature = (value))]
fn positive_seconds_py(py: Python<'_>, value: Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
    positive_seconds_inner(value)
        .map_err(crate::error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn metrics_base_inner(value: Bound<'_, PyAny>) -> Result<serde_json::Value, String> {
    let value: serde_json::Value = crate::pyconv::FromPy::from_py(&value)?;
    let out = port::metrics_base(value)?;
    Ok(out)
}

/// `metrics_base`.
#[pyfunction]
#[pyo3(name = "metrics_base", signature = (value))]
fn metrics_base_py(py: Python<'_>, value: Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
    metrics_base_inner(value)
        .map_err(crate::error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn sample_inner(url: String, timeout: f64) -> Result<serde_json::Value, String> {
    let out = port::sample(url, timeout)?;
    Ok(out)
}

/// `sample`.
#[pyfunction]
#[pyo3(name = "sample", signature = (url, timeout))]
fn sample_py(
    py: Python<'_>,
    #[pyo3(from_py_with = crate::py_str::one_url)] url: String,
    timeout: f64,
) -> PyResult<Py<PyAny>> {
    sample_inner(url, timeout)
        .map_err(crate::error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

#[cfg(feature = "python-module")]
#[pymodule]
#[pyo3(name = "_native")]
fn native_module(m: &Bound<'_, PyModule>) -> PyResult<()> {
    let _ = crate::NATIVE.set(m.py(), m.clone().unbind());
    m.add_function(wrap_pyfunction!(crate::unpickled_error, m)?)?;
    m.add_function(wrap_pyfunction!(crate::palette_py, m)?)?;
    m.add_function(wrap_pyfunction!(crate::gauge_py, m)?)?;
    m.add_function(wrap_pyfunction!(crate::fetch_py, m)?)?;
    m.add_function(wrap_pyfunction!(crate::parse_metrics_py, m)?)?;
    m.add_function(wrap_pyfunction!(crate::series_py, m)?)?;
    m.add_function(wrap_pyfunction!(crate::has_py, m)?)?;
    m.add_function(wrap_pyfunction!(crate::g_py, m)?)?;
    m.add_function(wrap_pyfunction!(crate::gmean_py, m)?)?;
    m.add_function(wrap_pyfunction!(crate::label_py, m)?)?;
    m.add_function(wrap_pyfunction!(crate::buckets_py, m)?)?;
    m.add_function(wrap_pyfunction!(crate::spark_py, m)?)?;
    m.add_function(wrap_pyfunction!(crate::visible_py, m)?)?;
    m.add_function(wrap_pyfunction!(crate::clip_py, m)?)?;
    m.add_function(wrap_pyfunction!(crate::human_py, m)?)?;
    m.add_function(wrap_pyfunction!(crate::fmt_rate_py, m)?)?;
    m.add_function(wrap_pyfunction!(crate::fmt_secs_py, m)?)?;
    m.add_function(wrap_pyfunction!(crate::fmt_pct_py, m)?)?;
    m.add_function(wrap_pyfunction!(crate::fmt_ctx_py, m)?)?;
    m.add_function(wrap_pyfunction!(crate::fmt_dur_py, m)?)?;
    m.add_function(wrap_pyfunction!(crate::fetch_json_py, m)?)?;
    m.add_function(wrap_pyfunction!(crate::lane_info_py, m)?)?;
    m.add_function(wrap_pyfunction!(crate::ratio_txt_py, m)?)?;
    m.add_function(wrap_pyfunction!(crate::render_py, m)?)?;
    m.add_function(wrap_pyfunction!(crate::baseline_key_py, m)?)?;
    m.add_function(wrap_pyfunction!(crate::load_baselines_py, m)?)?;
    m.add_function(wrap_pyfunction!(crate::load_baseline_py, m)?)?;
    m.add_function(wrap_pyfunction!(crate::save_baseline_py, m)?)?;
    m.add_function(wrap_pyfunction!(crate::bench_passage_py, m)?)?;
    m.add_function(wrap_pyfunction!(crate::bench_cases_py, m)?)?;
    m.add_function(wrap_pyfunction!(crate::counter_snapshot_py, m)?)?;
    m.add_function(wrap_pyfunction!(crate::wait_idle_py, m)?)?;
    m.add_function(wrap_pyfunction!(crate::await_counters_py, m)?)?;
    m.add_function(wrap_pyfunction!(crate::check_isolation_py, m)?)?;
    m.add_function(wrap_pyfunction!(crate::chat_completion_py, m)?)?;
    m.add_function(wrap_pyfunction!(crate::trial_row_py, m)?)?;
    m.add_function(wrap_pyfunction!(crate::run_trial_py, m)?)?;
    m.add_function(wrap_pyfunction!(crate::run_wave_py, m)?)?;
    m.add_function(wrap_pyfunction!(crate::script_sha256_py, m)?)?;
    m.add_function(wrap_pyfunction!(crate::positive_seconds_py, m)?)?;
    m.add_function(wrap_pyfunction!(crate::metrics_base_py, m)?)?;
    m.add_function(wrap_pyfunction!(crate::sample_py, m)?)?;
    Ok(())
}
