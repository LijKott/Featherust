//! The Python value semantics `fmt_row` and `scan` reach: truthiness, `-`, `+`, `/`, `abs`,
//! `str()`, `repr()` and `format(x, ".Nf")` over the values the bridge hands over (JSON with
//! `$datetime`, `$num` and `$int` markers).

use super::dt::{self, DateTime};
use num_bigint::BigInt;
use num_traits::{Signed, ToPrimitive, Zero};
use serde_json::{Map, Value};

#[derive(Debug, Clone)]
pub enum Py {
    None,
    Bool(bool),
    Int(BigInt),
    Float(f64),
    Str(String),
    List(Vec<Value>),
    Dict(Map<String, Value>),
    DateTime(DateTime),
    /// A `timedelta`, in microseconds.
    Delta(i64),
    /// Any other marker (tuple, set, bytes...): only its type name is known.
    Other(&'static str, Value),
}

impl Py {
    pub fn from_value(v: &Value) -> Py {
        match v {
            Value::Null => Py::None,
            Value::Bool(b) => Py::Bool(*b),
            Value::Number(n) => {
                if let Some(i) = n.as_i64() {
                    Py::Int(BigInt::from(i))
                } else if let Some(u) = n.as_u64() {
                    Py::Int(BigInt::from(u))
                } else {
                    Py::Float(n.as_f64().unwrap_or(f64::NAN))
                }
            }
            Value::String(s) => Py::Str(s.clone()),
            Value::Array(a) => Py::List(a.clone()),
            Value::Object(m) => {
                if m.len() == 1 {
                    let (k, inner) = m
                        .iter()
                        .next()
                        .map(|(k, v)| (k.as_str(), v))
                        .unwrap_or(("", v));
                    match (k, inner) {
                        ("$datetime", Value::String(s)) => {
                            if let Ok(d) = dt::fromisoformat(s) {
                                return Py::DateTime(d);
                            }
                        }
                        ("$num", Value::String(s)) => {
                            return Py::Float(match s.as_str() {
                                "NaN" => f64::NAN,
                                "Infinity" => f64::INFINITY,
                                "-Infinity" => f64::NEG_INFINITY,
                                "-0" => -0.0,
                                _ => s.parse().unwrap_or(f64::NAN),
                            });
                        }
                        ("$int", Value::String(s)) => {
                            if let Ok(i) = s.parse::<BigInt>() {
                                return Py::Int(i);
                            }
                            return Py::Float(s.parse().unwrap_or(f64::NAN));
                        }
                        ("$tuple", _) => return Py::Other("tuple", inner.clone()),
                        ("$set", _) => return Py::Other("set", inner.clone()),
                        ("$bytes", _) => return Py::Other("bytes", inner.clone()),
                        ("$object", Value::Object(o)) => return Py::Dict(o.clone()),
                        _ => {}
                    }
                }
                Py::Dict(m.clone())
            }
        }
    }

    pub fn type_name(&self) -> &'static str {
        match self {
            Py::None => "NoneType",
            Py::Bool(_) => "bool",
            Py::Int(_) => "int",
            Py::Float(_) => "float",
            Py::Str(_) => "str",
            Py::List(_) => "list",
            Py::Dict(_) => "dict",
            Py::DateTime(_) => "datetime.datetime",
            Py::Delta(_) => "datetime.timedelta",
            Py::Other(n, _) => n,
        }
    }

    pub fn truthy(&self) -> bool {
        match self {
            Py::None => false,
            Py::Bool(b) => *b,
            Py::Int(i) => !i.is_zero(),
            Py::Float(f) => *f != 0.0,
            Py::Str(s) => !s.is_empty(),
            Py::List(a) => !a.is_empty(),
            Py::Dict(m) => !m.is_empty(),
            Py::DateTime(_) => true,
            Py::Delta(d) => *d != 0,
            Py::Other(_, v) => match v {
                Value::Array(a) => !a.is_empty(),
                Value::Object(m) => !m.is_empty(),
                Value::String(s) => !s.is_empty(),
                _ => true,
            },
        }
    }

    /// The number this value is to arithmetic (`bool` is an `int`), if it is one.
    pub fn num(&self) -> Option<Num> {
        match self {
            Py::Bool(b) => Some(Num::Int(BigInt::from(u8::from(*b)))),
            Py::Int(i) => Some(Num::Int(i.clone())),
            Py::Float(f) => Some(Num::Float(*f)),
            _ => None,
        }
    }

    /// `self[key]` with a string key.
    pub fn getitem<'a>(s: &'a Value, key: &str) -> Result<&'a Value, String> {
        match Py::from_value(s) {
            Py::Dict(_) => match s {
                Value::Object(m) => m
                    .get(key)
                    .or_else(|| m.get("$object").and_then(|o| o.get(key)))
                    .ok_or_else(|| format!("KeyError: {}", repr_str(key))),
                _ => Err(format!("KeyError: {}", repr_str(key))),
            },
            Py::Str(_) => Err("TypeError: string indices must be integers, not 'str'".into()),
            Py::List(_) => {
                Err("TypeError: list indices must be integers or slices, not str".into())
            }
            Py::Other("tuple", _) => {
                Err("TypeError: tuple indices must be integers or slices, not str".into())
            }
            other => Err(format!(
                "TypeError: '{}' object is not subscriptable",
                other.type_name()
            )),
        }
    }

    /// `self - other`.
    pub fn sub(&self, other: &Py) -> Result<Py, String> {
        if let (Some(a), Some(b)) = (self.num(), other.num()) {
            return Ok(match (a, b) {
                (Num::Int(x), Num::Int(y)) => Py::Int(x - y),
                (x, y) => Py::Float(x.f()? - y.f()?),
            });
        }
        match (self, other) {
            (Py::DateTime(a), Py::DateTime(b)) => a
                .sub(b)
                .map(Py::Delta)
                .map_err(|e| format!("TypeError: {e}")),
            (Py::Delta(a), Py::Delta(b)) => Ok(Py::Delta(a - b)),
            _ => Err(format!(
                "TypeError: unsupported operand type(s) for -: '{}' and '{}'",
                self.type_name(),
                other.type_name()
            )),
        }
    }

    /// `str(self)`.
    pub fn str(&self) -> String {
        match self {
            Py::Str(s) => s.clone(),
            Py::DateTime(d) => d.isoformat(' '),
            Py::Delta(d) => dt::timedelta_str(*d),
            other => other.repr(),
        }
    }

    /// `repr(self)`.
    pub fn repr(&self) -> String {
        match self {
            Py::None => "None".into(),
            Py::Bool(true) => "True".into(),
            Py::Bool(false) => "False".into(),
            Py::Int(i) => i.to_string(),
            Py::Float(f) => pycompat::fmt::float_repr(*f),
            Py::Str(s) => repr_str(s),
            Py::List(a) => format!(
                "[{}]",
                a.iter()
                    .map(|v| Py::from_value(v).repr())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            Py::Dict(m) => format!(
                "{{{}}}",
                m.iter()
                    .map(|(k, v)| format!("{}: {}", repr_str(k), Py::from_value(v).repr()))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            Py::DateTime(d) => d.repr(),
            Py::Delta(d) => dt::timedelta_repr(*d),
            Py::Other(name, v) => match (*name, v) {
                ("tuple", Value::Array(a)) => {
                    let items: Vec<String> = a.iter().map(|v| Py::from_value(v).repr()).collect();
                    if items.len() == 1 {
                        format!("({},)", items[0])
                    } else {
                        format!("({})", items.join(", "))
                    }
                }
                ("set", Value::Array(a)) if a.is_empty() => "set()".into(),
                ("set", Value::Array(a)) => format!(
                    "{{{}}}",
                    a.iter()
                        .map(|v| Py::from_value(v).repr())
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
                _ => format!("<{name}>"),
            },
        }
    }
}

#[derive(Clone)]
pub enum Num {
    Int(BigInt),
    Float(f64),
}

/// `float(i)`: correctly rounded, OverflowError past the float range.
pub fn int_to_f64(i: &BigInt) -> Result<f64, String> {
    match i.to_f64() {
        Some(f) if f.is_finite() => Ok(f),
        _ => Err("OverflowError: int too large to convert to float".into()),
    }
}

impl Num {
    pub fn f(&self) -> Result<f64, String> {
        match self {
            Num::Int(i) => int_to_f64(i),
            Num::Float(f) => Ok(*f),
        }
    }
}

/// `abs(x)`; TypeError for a non-number.
pub fn abs(x: &Py) -> Result<Num, String> {
    match x.num() {
        Some(Num::Int(i)) => Ok(Num::Int(i.abs())),
        Some(Num::Float(f)) => Ok(Num::Float(f.abs())),
        None => Err(format!(
            "TypeError: bad operand type for abs(): '{}'",
            x.type_name()
        )),
    }
}

/// `a >= scale` for a number and a float that holds an integer (exact for big ints).
pub fn ge_scale(a: &Num, scale: f64) -> bool {
    match a {
        Num::Float(f) => *f >= scale,
        Num::Int(i) => BigInt::from(scale as i64) <= *i,
    }
}

/// `x / d` (true division by a float or int), for numbers only.
pub fn truediv(x: &Py, d: f64, d_name: &str) -> Result<f64, String> {
    match x.num() {
        Some(n) => Ok(n.f()? / d),
        None => Err(format!(
            "TypeError: unsupported operand type(s) for /: '{}' and '{d_name}'",
            x.type_name()
        )),
    }
}

/// `format(x, ".{prec}f")` for a number (an `int` formats as its float).
pub fn format_f(x: &Py, prec: usize) -> Result<String, String> {
    let spec = format!(".{prec}f");
    match x.num() {
        Some(n) => Ok(pycompat::fmt::format(&spec, n.f()?)),
        None => Err(format!(
            "ValueError: Unknown format code 'f' for object of type '{}'",
            x.type_name()
        )),
    }
}

/// `repr(str)`.
pub fn repr_str(s: &str) -> String {
    pycompat::str_repr(s)
}
