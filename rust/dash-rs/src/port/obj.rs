//! A small model of the Python values dash.py's functions receive (`dict`, `list`, `str`, ...)
//! with the CPython 3.14 semantics the original relies on: `in`, `[]`, `+`, `-`, `/`,
//! comparisons, truthiness, `str()`, `repr()` and `format()`, each raising the same exception
//! class (and message) as the interpreter.

use num_bigint::BigInt;
use num_traits::{Signed, ToPrimitive, Zero};
use pycompat::fmt as pyfmt;
use serde_json::{Map, Value, json};

/// A Python value.
#[derive(Clone, Debug)]
pub enum P {
    None,
    Bool(bool),
    Int(i128),
    /// An `int` outside the `i128` range (never holds a value that fits `Int`).
    Big(BigInt),
    Float(f64),
    Str(String),
    List(Vec<P>),
    Tuple(Vec<P>),
    Dict(Vec<(P, P)>),
    Set(Vec<P>),
    Bytes(Vec<u8>),
    /// A value of another type, kept as it came (its type name, its recorded form).
    Other(String, Value),
}

pub type R<T> = Result<T, String>;

pub fn type_error(msg: impl std::fmt::Display) -> String {
    format!("TypeError: {msg}")
}

impl P {
    pub fn s(text: &str) -> P {
        P::Str(text.to_string())
    }

    pub fn type_name(&self) -> &str {
        match self {
            P::None => "NoneType",
            P::Bool(_) => "bool",
            P::Int(_) | P::Big(_) => "int",
            P::Float(_) => "float",
            P::Str(_) => "str",
            P::List(_) => "list",
            P::Tuple(_) => "tuple",
            P::Dict(_) => "dict",
            P::Set(_) => "set",
            P::Bytes(_) => "bytes",
            P::Other(name, _) => name,
        }
    }

    /// `bool(x)`.
    pub fn truthy(&self) -> bool {
        match self {
            P::None => false,
            P::Bool(b) => *b,
            P::Int(i) => *i != 0,
            P::Big(_) => true,
            P::Float(x) => *x != 0.0,
            P::Str(s) => !s.is_empty(),
            P::List(v) | P::Tuple(v) | P::Set(v) => !v.is_empty(),
            P::Dict(v) => !v.is_empty(),
            P::Bytes(b) => !b.is_empty(),
            P::Other(..) => true,
        }
    }

    /// The value as a number, if it is one (`bool` counts as `int`).
    pub fn num(&self) -> Option<Num> {
        match self {
            P::Bool(b) => Some(Num::I(i128::from(*b))),
            P::Int(i) => Some(Num::I(*i)),
            P::Big(b) => Some(Num::B(b.clone())),
            P::Float(x) => Some(Num::F(*x)),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            P::Str(s) => Some(s),
            _ => None,
        }
    }

    pub fn from_num(n: Num) -> P {
        match n {
            Num::I(i) => P::Int(i),
            Num::B(b) => P::big(b),
            Num::F(x) => P::Float(x),
        }
    }

    /// An `int` from a big integer (`Int` when it fits).
    pub fn big(b: BigInt) -> P {
        match b.to_i128() {
            Some(i) => P::Int(i),
            None => P::Big(b),
        }
    }

    /// An `int` from normalized decimal text (`-` and ASCII digits).
    pub fn int_text(t: &str) -> P {
        match t.parse::<i128>() {
            Ok(i) => P::Int(i),
            Err(_) => t.parse::<BigInt>().map_or_else(|_| P::Int(0), P::big),
        }
    }

    /// `dict(...)` from string keys.
    pub fn dict<K: Into<String>>(items: impl IntoIterator<Item = (K, P)>) -> P {
        P::Dict(
            items
                .into_iter()
                .map(|(k, v)| (P::Str(k.into()), v))
                .collect(),
        )
    }

    /// A recorded value (rust-anything markers included) as a Python value.
    pub fn from_value(v: &Value) -> P {
        match v {
            Value::Null => P::None,
            Value::Bool(b) => P::Bool(*b),
            Value::Number(n) => {
                if let Some(i) = n.as_i64() {
                    P::Int(i128::from(i))
                } else if let Some(u) = n.as_u64() {
                    P::Int(i128::from(u))
                } else {
                    P::Float(n.as_f64().unwrap_or(f64::NAN))
                }
            }
            Value::String(s) => P::Str(s.clone()),
            Value::Array(items) => P::List(items.iter().map(P::from_value).collect()),
            Value::Object(o) => {
                if o.len() == 1 {
                    let (k, inner) = o
                        .iter()
                        .next()
                        .map_or(("", &Value::Null), |(k, v)| (k.as_str(), v));
                    match (k, inner) {
                        ("$num", Value::String(t)) => {
                            return P::Float(match t.as_str() {
                                "NaN" => f64::NAN,
                                "Infinity" => f64::INFINITY,
                                "-Infinity" => f64::NEG_INFINITY,
                                "-0" => -0.0,
                                other => other.parse().unwrap_or(f64::NAN),
                            });
                        }
                        ("$float", Value::String(t)) => {
                            return P::Float(parse_float(t).unwrap_or(f64::NAN));
                        }
                        ("$int", Value::String(t)) => {
                            if let Ok(i) = t.parse::<i128>() {
                                return P::Int(i);
                            }
                            if let Ok(b) = t.parse::<BigInt>() {
                                return P::big(b);
                            }
                            return P::Other("int".into(), v.clone());
                        }
                        ("$tuple", Value::Array(items)) => {
                            return P::Tuple(items.iter().map(P::from_value).collect());
                        }
                        ("$set", Value::Array(items)) => {
                            return P::Set(items.iter().map(P::from_value).collect());
                        }
                        ("$dict", Value::Array(pairs)) => {
                            return P::Dict(
                                pairs
                                    .iter()
                                    .map(|pair| match pair {
                                        Value::Array(kv) if kv.len() == 2 => {
                                            (P::from_value(&kv[0]), P::from_value(&kv[1]))
                                        }
                                        other => (P::from_value(other), P::None),
                                    })
                                    .collect(),
                            );
                        }
                        ("$bytes", Value::Array(items)) => {
                            return P::Bytes(
                                items
                                    .iter()
                                    .map(|b| b.as_u64().unwrap_or(0) as u8)
                                    .collect(),
                            );
                        }
                        ("$object", Value::Object(inner)) => {
                            return P::Dict(
                                inner
                                    .iter()
                                    .map(|(k, v)| (P::Str(k.clone()), P::from_value(v)))
                                    .collect(),
                            );
                        }
                        ("$utf16", Value::Array(units)) => {
                            let units: Vec<u16> = units
                                .iter()
                                .map(|u| u.as_u64().unwrap_or(0) as u16)
                                .collect();
                            return P::Str(pycompat::pystr::from_code_points(
                                char::decode_utf16(units.iter().copied()).map(|r| {
                                    r.map_or_else(|e| u32::from(e.unpaired_surrogate()), u32::from)
                                }),
                            ));
                        }
                        ("$undefined", _) => return P::None,
                        (k, _) if k.starts_with('$') => {
                            return P::Other(k.trim_start_matches('$').to_string(), v.clone());
                        }
                        _ => {}
                    }
                }
                P::Dict(
                    o.iter()
                        .map(|(k, v)| (P::Str(k.clone()), P::from_value(v)))
                        .collect(),
                )
            }
        }
    }

    /// The value in the recording's form (markers for what JSON cannot hold).
    pub fn to_value(&self) -> Value {
        match self {
            P::None => Value::Null,
            P::Bool(b) => Value::Bool(*b),
            P::Int(i) => match i64::try_from(*i) {
                Ok(i) => json!(i),
                Err(_) => json!({"$int": i.to_string()}),
            },
            P::Big(b) => json!({"$int": b.to_string()}),
            P::Float(x) => float_value(*x),
            P::Str(s) => Value::String(s.clone()),
            P::List(items) => Value::Array(items.iter().map(P::to_value).collect()),
            P::Tuple(items) => json!({"$tuple": items.iter().map(P::to_value).collect::<Vec<_>>()}),
            P::Set(items) => json!({"$set": items.iter().map(P::to_value).collect::<Vec<_>>()}),
            P::Bytes(b) => json!({"$bytes": b}),
            P::Dict(items) => {
                if items.iter().all(|(k, _)| matches!(k, P::Str(_))) {
                    let map: Map<String, Value> = items
                        .iter()
                        .map(|(k, v)| (k.as_str().unwrap_or_default().to_string(), v.to_value()))
                        .collect();
                    let marker_like = map.len() == 1 && map.keys().all(|k| k.starts_with('$'));
                    if marker_like {
                        json!({"$object": map})
                    } else {
                        Value::Object(map)
                    }
                } else {
                    json!({"$dict": items.iter().map(|(k, v)| json!([k.to_value(), v.to_value()])).collect::<Vec<_>>()})
                }
            }
            P::Other(_, v) => v.clone(),
        }
    }

    /// `x[key]`.
    pub fn getitem(&self, key: &P) -> R<P> {
        match self {
            P::Dict(items) => items
                .iter()
                .find(|(k, _)| py_eq(k, key))
                .map(|(_, v)| v.clone())
                .ok_or_else(|| format!("KeyError: {}", key.repr())),
            P::List(items) | P::Tuple(items) => {
                let kind = self.type_name();
                let Some(Num::I(i)) = key.num() else {
                    return Err(type_error(format!(
                        "{kind} indices must be integers or slices, not {}",
                        key.type_name()
                    )));
                };
                let n = items.len() as i128;
                let j = if i < 0 { i + n } else { i };
                if j < 0 || j >= n {
                    return Err(format!("IndexError: {kind} index out of range"));
                }
                Ok(items[j as usize].clone())
            }
            P::Str(s) => {
                let Some(Num::I(i)) = key.num() else {
                    return Err(type_error(format!(
                        "string indices must be integers, not '{}'",
                        key.type_name()
                    )));
                };
                let chars: Vec<u32> = pycompat::pystr::code_points(s).collect();
                let n = chars.len() as i128;
                let j = if i < 0 { i + n } else { i };
                if j < 0 || j >= n {
                    return Err("IndexError: string index out of range".into());
                }
                Ok(P::Str(pycompat::pystr::from_code_points([
                    chars[j as usize]
                ])))
            }
            P::Bytes(b) => {
                let Some(Num::I(i)) = key.num() else {
                    return Err(type_error(format!(
                        "byte indices must be integers or slices, not {}",
                        key.type_name()
                    )));
                };
                let n = b.len() as i128;
                let j = if i < 0 { i + n } else { i };
                if j < 0 || j >= n {
                    return Err("IndexError: index out of range".into());
                }
                Ok(P::Int(i128::from(b[j as usize])))
            }
            other => Err(type_error(format!(
                "'{}' object is not subscriptable",
                other.type_name()
            ))),
        }
    }

    /// `x[key]` for a string key.
    pub fn at(&self, key: &str) -> R<P> {
        self.getitem(&P::s(key))
    }

    /// `x.get(key, default)` (only dicts have it).
    pub fn get(&self, key: &P, default: P) -> R<P> {
        match self {
            P::Dict(items) => Ok(items
                .iter()
                .find(|(k, _)| py_eq(k, key))
                .map_or(default, |(_, v)| v.clone())),
            other => Err(no_attr(other, "get")),
        }
    }

    pub fn get_str(&self, key: &str) -> R<P> {
        self.get(&P::s(key), P::None)
    }

    /// `x.items()`.
    pub fn items(&self) -> R<Vec<(P, P)>> {
        match self {
            P::Dict(items) => Ok(items.clone()),
            other => Err(no_attr(other, "items")),
        }
    }

    /// `item in x`.
    pub fn contains(&self, item: &P) -> R<bool> {
        match self {
            P::Dict(items) => {
                hashable(item)?;
                Ok(items.iter().any(|(k, _)| py_eq(k, item)))
            }
            P::Set(items) => {
                hashable(item)?;
                Ok(items.iter().any(|k| py_eq(k, item)))
            }
            P::List(items) | P::Tuple(items) => Ok(items.iter().any(|k| py_eq(k, item))),
            P::Str(s) => match item {
                P::Str(sub) => Ok(s.contains(sub.as_str())),
                other => Err(type_error(format!(
                    "'in <string>' requires string as left operand, not {}",
                    other.type_name()
                ))),
            },
            P::Bytes(_) => Err(type_error(format!(
                "a bytes-like object is required, not '{}'",
                item.type_name()
            ))),
            other => Err(type_error(format!(
                "argument of type '{}' is not a container or iterable",
                other.type_name()
            ))),
        }
    }

    /// `list(x)` / `for v in x`.
    pub fn iter(&self) -> R<Vec<P>> {
        match self {
            P::List(items) | P::Tuple(items) | P::Set(items) => Ok(items.clone()),
            P::Dict(items) => Ok(items.iter().map(|(k, _)| k.clone()).collect()),
            P::Str(s) => Ok(pycompat::pystr::code_points(s)
                .map(|c| P::Str(pycompat::pystr::from_code_points([c])))
                .collect()),
            P::Bytes(b) => Ok(b.iter().map(|&x| P::Int(i128::from(x))).collect()),
            other => Err(type_error(format!(
                "'{}' object is not iterable",
                other.type_name()
            ))),
        }
    }

    /// `str(x)`.
    pub fn str(&self) -> String {
        match self {
            P::Str(s) => s.clone(),
            other => other.repr(),
        }
    }

    /// `repr(x)`.
    pub fn repr(&self) -> String {
        match self {
            P::None => "None".into(),
            P::Bool(true) => "True".into(),
            P::Bool(false) => "False".into(),
            P::Int(i) => i.to_string(),
            P::Big(b) => b.to_string(),
            P::Float(x) => pyfmt::float_repr(*x),
            P::Str(s) => pycompat::str_repr(s),
            P::List(items) => format!("[{}]", join_repr(items)),
            P::Tuple(items) if items.len() == 1 => format!("({},)", items[0].repr()),
            P::Tuple(items) => format!("({})", join_repr(items)),
            P::Set(items) if items.is_empty() => "set()".into(),
            P::Set(items) => format!("{{{}}}", join_repr(items)),
            P::Dict(items) => format!(
                "{{{}}}",
                items
                    .iter()
                    .map(|(k, v)| format!("{}: {}", k.repr(), v.repr()))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            P::Bytes(b) => bytes_repr(b),
            P::Other(name, v) => format!("<{name} {v}>"),
        }
    }

    /// `format(x, spec)`, as an f-string field `{x:spec}` calls it.
    pub fn format(&self, spec: &str) -> R<String> {
        match self {
            P::Float(x) => pyfmt::try_format(spec, *x).map_err(|e| format!("ValueError: {e}")),
            P::Int(i) => format_int(*i, spec),
            P::Big(b) => format_big(b, spec),
            P::Bool(b) if spec.is_empty() => Ok(if *b { "True" } else { "False" }.into()),
            P::Bool(b) => format_int(i128::from(*b), spec),
            P::Str(s) => format_str(s, spec),
            other if spec.is_empty() => Ok(other.str()),
            other => Err(type_error(format!(
                "unsupported format string passed to {}.__format__",
                other.type_name()
            ))),
        }
    }
}

fn join_repr(items: &[P]) -> String {
    items.iter().map(P::repr).collect::<Vec<_>>().join(", ")
}

fn bytes_repr(b: &[u8]) -> String {
    let q = if b.contains(&b'\'') && !b.contains(&b'"') {
        '"'
    } else {
        '\''
    };
    let mut out = format!("b{q}");
    for &c in b {
        match c {
            b'\\' => out.push_str("\\\\"),
            b'\t' => out.push_str("\\t"),
            b'\n' => out.push_str("\\n"),
            b'\r' => out.push_str("\\r"),
            c if c as char == q => {
                out.push('\\');
                out.push(q);
            }
            0x20..=0x7e => out.push(c as char),
            c => out.push_str(&format!("\\x{c:02x}")),
        }
    }
    out.push(q);
    out
}

fn format_int(i: i128, spec: &str) -> R<String> {
    let parsed = pyfmt::parse_spec(spec).map_err(|e| format!("ValueError: {e}"))?;
    match parsed.typ {
        Some('e' | 'E' | 'f' | 'F' | 'g' | 'G' | '%') => {
            pyfmt::try_format(spec, int_to_f64(i)?).map_err(|e| format!("ValueError: {e}"))
        }
        _ => match i64::try_from(i) {
            Ok(small) => pyfmt::try_format_int(spec, small).map_err(|e| format!("ValueError: {e}")),
            Err(_) if spec.is_empty() => Ok(i.to_string()),
            Err(_) => Err(format!(
                "OverflowError: int too large to format with {spec}"
            )),
        },
    }
}

fn format_big(b: &BigInt, spec: &str) -> R<String> {
    if spec.is_empty() || spec == "d" {
        return Ok(b.to_string());
    }
    let parsed = pyfmt::parse_spec(spec).map_err(|e| format!("ValueError: {e}"))?;
    match parsed.typ {
        Some('e' | 'E' | 'f' | 'F' | 'g' | 'G' | '%') => {
            pyfmt::try_format(spec, big_to_f64(b)?).map_err(|e| format!("ValueError: {e}"))
        }
        // Grouping, width and alignment on ints beyond 128 bits: not used by dash.py.
        _ => Err(format!(
            "OverflowError: int too large to format with {spec}"
        )),
    }
}

const TOO_BIG: &str = "OverflowError: int too large to convert to float";

/// `float(n)` for a big int: `OverflowError` past the float range.
pub fn big_to_f64(b: &BigInt) -> R<f64> {
    match b.to_f64() {
        Some(x) if x.is_finite() => Ok(x),
        _ => Err(TOO_BIG.into()),
    }
}

fn format_str(s: &str, spec: &str) -> R<String> {
    if spec.is_empty() {
        return Ok(s.to_string());
    }
    let parsed = pyfmt::parse_spec(spec).map_err(|e| format!("ValueError: {e}"))?;
    if let Some(t) = parsed.typ
        && t != 's'
    {
        return Err(format!(
            "ValueError: Unknown format code '{t}' for object of type 'str'"
        ));
    }
    Ok(pyfmt::format_str(spec, s))
}

/// `float(i)` for an int: correctly rounded; `OverflowError` past the float range.
pub fn int_to_f64(i: i128) -> R<f64> {
    Ok(i as f64)
}

fn no_attr(obj: &P, attr: &str) -> String {
    format!(
        "AttributeError: '{}' object has no attribute '{attr}'",
        obj.type_name()
    )
}

fn hashable(item: &P) -> R<()> {
    match item {
        P::List(_) | P::Dict(_) | P::Set(_) => Err(type_error(format!(
            "unhashable type: '{}'",
            item.type_name()
        ))),
        P::Tuple(items) => items.iter().try_for_each(hashable),
        _ => Ok(()),
    }
}

/// A float in the recording's form.
pub fn float_value(x: f64) -> Value {
    if x.is_nan() {
        json!({"$num": "NaN"})
    } else if x.is_infinite() {
        json!({"$num": if x > 0.0 { "Infinity" } else { "-Infinity" }})
    } else if x == 0.0 && x.is_sign_negative() {
        json!({"$num": "-0"})
    } else {
        json!(x)
    }
}

/// A Python number: `int` (bools included; `B` beyond 128 bits) or `float`.
#[derive(Clone, Debug)]
pub enum Num {
    I(i128),
    B(BigInt),
    F(f64),
}

impl Num {
    /// `float(x)`: `OverflowError` for an int past the float range.
    pub fn f(&self) -> R<f64> {
        match self {
            Num::I(i) => Ok(*i as f64),
            Num::B(b) => big_to_f64(b),
            Num::F(x) => Ok(*x),
        }
    }

    fn big(&self) -> Option<BigInt> {
        match self {
            Num::I(i) => Some(BigInt::from(*i)),
            Num::B(b) => Some(b.clone()),
            Num::F(_) => None,
        }
    }

    fn norm(b: BigInt) -> Num {
        match b.to_i128() {
            Some(i) => Num::I(i),
            None => Num::B(b),
        }
    }

    pub fn plus(self, o: Num) -> R<Num> {
        Ok(match (&self, &o) {
            (Num::I(a), Num::I(b)) => match a.checked_add(*b) {
                Some(v) => Num::I(v),
                None => Num::norm(BigInt::from(*a) + BigInt::from(*b)),
            },
            (Num::F(_), _) | (_, Num::F(_)) => Num::F(self.f()? + o.f()?),
            _ => Num::norm(self.big().unwrap_or_default() + o.big().unwrap_or_default()),
        })
    }

    pub fn minus(self, o: Num) -> R<Num> {
        Ok(match (&self, &o) {
            (Num::I(a), Num::I(b)) => match a.checked_sub(*b) {
                Some(v) => Num::I(v),
                None => Num::norm(BigInt::from(*a) - BigInt::from(*b)),
            },
            (Num::F(_), _) | (_, Num::F(_)) => Num::F(self.f()? - o.f()?),
            _ => Num::norm(self.big().unwrap_or_default() - o.big().unwrap_or_default()),
        })
    }

    pub fn times(self, o: Num) -> R<Num> {
        Ok(match (&self, &o) {
            (Num::I(a), Num::I(b)) => match a.checked_mul(*b) {
                Some(v) => Num::I(v),
                None => Num::norm(BigInt::from(*a) * BigInt::from(*b)),
            },
            (Num::F(_), _) | (_, Num::F(_)) => Num::F(self.f()? * o.f()?),
            _ => Num::norm(self.big().unwrap_or_default() * o.big().unwrap_or_default()),
        })
    }

    /// `/`.
    pub fn true_div(self, o: Num) -> R<f64> {
        match (&self, &o) {
            (Num::F(_), _) | (_, Num::F(_)) => {
                let (a, d) = (self.f()?, o.f()?);
                if d == 0.0 {
                    return Err("ZeroDivisionError: float division by zero".into());
                }
                Ok(a / d)
            }
            (Num::I(_), Num::I(0)) => Err("ZeroDivisionError: division by zero".into()),
            (Num::I(a), Num::I(b)) => Ok(int_true_div(*a, *b)),
            _ => big_true_div(
                &self.big().unwrap_or_default(),
                &o.big().unwrap_or_default(),
            ),
        }
    }

    pub fn lt(&self, o: &Num) -> bool {
        cmp_num(self, o) == Some(std::cmp::Ordering::Less)
    }

    pub fn gt(&self, o: &Num) -> bool {
        cmp_num(self, o) == Some(std::cmp::Ordering::Greater)
    }

    pub fn same(&self, o: &Num) -> bool {
        cmp_num(self, o) == Some(std::cmp::Ordering::Equal)
    }
}

/// Exact comparison of two Python numbers (an int against a float compares exactly).
pub fn cmp_num(a: &Num, b: &Num) -> Option<std::cmp::Ordering> {
    use std::cmp::Ordering;
    match (a, b) {
        (Num::I(x), Num::I(y)) => Some(x.cmp(y)),
        (Num::F(x), Num::F(y)) => x.partial_cmp(y),
        (Num::F(x), i) => cmp_int_float(i, *x).map(Ordering::reverse),
        (i, Num::F(y)) => cmp_int_float(i, *y),
        (x, y) => Some(x.big().cmp(&y.big())),
    }
}

/// `int <=> float`, exactly.
fn cmp_int_float(i: &Num, x: f64) -> Option<std::cmp::Ordering> {
    use std::cmp::Ordering;
    if x.is_nan() {
        return None;
    }
    if x.is_infinite() {
        return Some(if x > 0.0 {
            Ordering::Less
        } else {
            Ordering::Greater
        });
    }
    let t = x.trunc();
    let ti = BigInt::from_f64_exact(t);
    match i.big().unwrap_or_default().cmp(&ti) {
        Ordering::Equal => {
            let frac = x - t;
            if frac > 0.0 {
                Some(Ordering::Less)
            } else if frac < 0.0 {
                Some(Ordering::Greater)
            } else {
                Some(Ordering::Equal)
            }
        }
        other => Some(other),
    }
}

trait FromF64Exact {
    fn from_f64_exact(x: f64) -> BigInt;
}

impl FromF64Exact for BigInt {
    /// The exact integer value of a finite, integral float.
    fn from_f64_exact(x: f64) -> BigInt {
        num_traits::FromPrimitive::from_f64(x).unwrap_or_default()
    }
}

/// `a / b` for two ints, correctly rounded as CPython's `long_true_divide`.
pub fn int_true_div(a: i128, b: i128) -> f64 {
    const EXACT: u128 = 1 << 53;
    if a.unsigned_abs() <= EXACT && b.unsigned_abs() <= EXACT {
        return a as f64 / b as f64;
    }
    big_true_div(&BigInt::from(a), &BigInt::from(b)).unwrap_or(f64::NAN)
}

/// `a / b` for two ints of any size, correctly rounded (round half to even), with
/// CPython's `OverflowError` when the quotient is past the float range.
pub fn big_true_div(a: &BigInt, b: &BigInt) -> R<f64> {
    if b.is_zero() {
        return Err("ZeroDivisionError: division by zero".into());
    }
    if a.is_zero() {
        return Ok(if a.is_negative() != b.is_negative() {
            -0.0
        } else {
            0.0
        });
    }
    let neg = a.is_negative() != b.is_negative();
    let (na, nb) = (a.abs(), b.abs());
    let bits = |x: &BigInt| x.bits() as i64;
    // Scale so the quotient has at least 55 significant bits (2 guard bits for rounding).
    let shift = 55 + bits(&nb) - bits(&na);
    let (num, den) = if shift >= 0 {
        (na << shift as usize, nb)
    } else {
        (na, nb << (-shift) as usize)
    };
    let q = &num / &den;
    let sticky = !(&num % &den).is_zero();
    // value = q * 2^-shift; q has 55 or 56 bits. Keep 53, considering subnormals.
    let qbits = bits(&q);
    let mut exp = qbits - shift; // value in [2^(exp-1), 2^exp)
    let mut keep: i64 = 53;
    if exp < -1021 {
        keep = 53 - (-1021 - exp);
    }
    let drop = qbits - keep;
    let mut mant: BigInt;
    if drop <= 0 {
        mant = q << (-drop) as usize;
    } else {
        mant = &q >> drop as usize;
        let rest = &q - (&mant << drop as usize);
        let half = BigInt::from(1) << (drop - 1) as usize;
        let odd = (&mant % 2u32) == BigInt::from(1);
        if rest > half || (rest == half && (sticky || odd)) {
            mant += 1;
        }
    }
    // value = mant * 2^(drop - shift)
    let e2 = drop - shift;
    let m = mant.to_f64().unwrap_or(f64::INFINITY);
    exp = e2;
    let value = if exp > 0 {
        let mut v = m;
        let mut e = exp;
        while e > 0 && v.is_finite() {
            let step = e.min(1000);
            v *= 2f64.powi(step as i32);
            e -= step;
        }
        v
    } else {
        let mut v = m;
        let mut e = -exp;
        while e > 0 {
            let step = e.min(1000);
            v /= 2f64.powi(step as i32);
            e -= step;
        }
        v
    };
    if value.is_infinite() {
        return Err("OverflowError: integer division result too large for a float".into());
    }
    Ok(if neg { -value } else { value })
}

/// `==` between two values.
pub fn py_eq(a: &P, b: &P) -> bool {
    if let (Some(x), Some(y)) = (a.num(), b.num()) {
        return x.same(&y);
    }
    match (a, b) {
        (P::None, P::None) => true,
        (P::Str(x), P::Str(y)) => x == y,
        (P::Bytes(x), P::Bytes(y)) => x == y,
        (P::List(x), P::List(y)) | (P::Tuple(x), P::Tuple(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(p, q)| py_eq(p, q))
        }
        (P::Set(x), P::Set(y)) => {
            x.len() == y.len() && x.iter().all(|p| y.iter().any(|q| py_eq(p, q)))
        }
        (P::Dict(x), P::Dict(y)) => {
            x.len() == y.len()
                && x.iter()
                    .all(|(k, v)| y.iter().any(|(k2, v2)| py_eq(k, k2) && py_eq(v, v2)))
        }
        (P::Other(n1, v1), P::Other(n2, v2)) => n1 == n2 && v1 == v2,
        _ => false,
    }
}

/// `a OP b` for `<`, `<=`, `>`, `>=`.
pub fn py_cmp(op: &str, a: &P, b: &P) -> R<bool> {
    use std::cmp::Ordering;
    let unsupported = || {
        type_error(format!(
            "'{op}' not supported between instances of '{}' and '{}'",
            a.type_name(),
            b.type_name()
        ))
    };
    let ord: Option<Ordering> = if let (Some(x), Some(y)) = (a.num(), b.num()) {
        cmp_num(&x, &y)
    } else {
        match (a, b) {
            (P::Str(x), P::Str(y)) => Some(pycompat::pystr::cmp(x, y)),
            (P::Bytes(x), P::Bytes(y)) => Some(x.cmp(y)),
            (P::List(x), P::List(y)) | (P::Tuple(x), P::Tuple(y)) => {
                for (p, q) in x.iter().zip(y) {
                    if !py_eq(p, q) {
                        return py_cmp(op, p, q);
                    }
                }
                Some(x.len().cmp(&y.len()))
            }
            (P::Set(x), P::Set(y)) => {
                let sub = x.iter().all(|p| y.iter().any(|q| py_eq(p, q)));
                let sup = y.iter().all(|q| x.iter().any(|p| py_eq(p, q)));
                return Ok(match op {
                    "<" => sub && x.len() < y.len(),
                    "<=" => sub,
                    ">" => sup && x.len() > y.len(),
                    _ => sup,
                });
            }
            _ => return Err(unsupported()),
        }
    };
    Ok(match (op, ord) {
        (_, None) => false,
        ("<", Some(o)) => o == Ordering::Less,
        ("<=", Some(o)) => o != Ordering::Greater,
        (">", Some(o)) => o == Ordering::Greater,
        (_, Some(o)) => o != Ordering::Less,
    })
}

fn binop_error(op: &str, a: &P, b: &P) -> String {
    type_error(format!(
        "unsupported operand type(s) for {op}: '{}' and '{}'",
        a.type_name(),
        b.type_name()
    ))
}

/// `a + b`.
pub fn py_add(a: &P, b: &P) -> R<P> {
    if let (Some(x), Some(y)) = (a.num(), b.num()) {
        return Ok(P::from_num(x.plus(y)?));
    }
    match (a, b) {
        (P::Str(x), P::Str(y)) => Ok(P::Str(format!("{x}{y}"))),
        (P::List(x), P::List(y)) => Ok(P::List(x.iter().chain(y).cloned().collect())),
        (P::Tuple(x), P::Tuple(y)) => Ok(P::Tuple(x.iter().chain(y).cloned().collect())),
        (P::Bytes(x), P::Bytes(y)) => Ok(P::Bytes(x.iter().chain(y).copied().collect())),
        (P::Str(_), other) => Err(type_error(format!(
            "can only concatenate str (not \"{}\") to str",
            other.type_name()
        ))),
        (P::List(_), other) => Err(type_error(format!(
            "can only concatenate list (not \"{}\") to list",
            other.type_name()
        ))),
        (P::Tuple(_), other) => Err(type_error(format!(
            "can only concatenate tuple (not \"{}\") to tuple",
            other.type_name()
        ))),
        _ => Err(binop_error("+", a, b)),
    }
}

/// `a - b`.
pub fn py_sub(a: &P, b: &P) -> R<P> {
    if let (Some(x), Some(y)) = (a.num(), b.num()) {
        return Ok(P::from_num(x.minus(y)?));
    }
    match (a, b) {
        (P::Set(x), P::Set(y)) => Ok(P::Set(
            x.iter()
                .filter(|p| !y.iter().any(|q| py_eq(p, q)))
                .cloned()
                .collect(),
        )),
        _ => Err(binop_error("-", a, b)),
    }
}

/// `a * b` for numbers (sequence repetition is not used by dash.py's arithmetic).
pub fn py_mul(a: &P, b: &P) -> R<P> {
    if let (Some(x), Some(y)) = (a.num(), b.num()) {
        return Ok(P::from_num(x.times(y)?));
    }
    let repeat = |items: &[P], n: Num| -> Option<Vec<P>> {
        match n {
            Num::I(k) if k <= 0 => Some(Vec::new()),
            Num::B(k) if k.is_negative() => Some(Vec::new()),
            Num::I(k) if (k as usize).saturating_mul(items.len()) < 1 << 24 => Some(
                items
                    .iter()
                    .cloned()
                    .cycle()
                    .take(items.len() * k as usize)
                    .collect(),
            ),
            _ => None,
        }
    };
    match (a, b) {
        (P::Str(s), n) | (n, P::Str(s)) if matches!(n, P::Int(_) | P::Bool(_)) => {
            let k = match n.num() {
                Some(Num::I(k)) => k.max(0) as usize,
                _ => 0,
            };
            Ok(P::Str(s.repeat(k)))
        }
        (P::List(items), n) | (n, P::List(items)) if matches!(n, P::Int(_) | P::Bool(_)) => {
            repeat(items, n.num().unwrap_or(Num::I(0)))
                .map(P::List)
                .ok_or_else(|| "MemoryError: ".to_string())
        }
        (P::Tuple(items), n) | (n, P::Tuple(items)) if matches!(n, P::Int(_) | P::Bool(_)) => {
            repeat(items, n.num().unwrap_or(Num::I(0)))
                .map(P::Tuple)
                .ok_or_else(|| "MemoryError: ".to_string())
        }
        _ => Err(binop_error("*", a, b)),
    }
}

/// `a / b`.
pub fn py_div(a: &P, b: &P) -> R<P> {
    match (a.num(), b.num()) {
        (Some(x), Some(y)) => x.true_div(y).map(P::Float),
        _ => Err(binop_error("/", a, b)),
    }
}

/// `int(x)` for a number or a string.
pub fn py_int(x: &P) -> R<P> {
    match x {
        P::Bool(b) => Ok(P::Int(i128::from(*b))),
        P::Int(i) => Ok(P::Int(*i)),
        P::Big(b) => Ok(P::Big(b.clone())),
        P::Float(f) => float_to_int(*f),
        P::Str(s) => int_str(s),
        other => Err(type_error(format!(
            "int() argument must be a string, a bytes-like object or a real number, not '{}'",
            other.type_name()
        ))),
    }
}

/// Python's limit on decimal digits in int <-> str conversions (`sys.get_int_max_str_digits()`).
pub const INT_MAX_STR_DIGITS: usize = 4300;

/// `int(s)` for a str (base 10), with the 4300-digit limit.
pub fn int_str(s: &str) -> R<P> {
    let Some(text) = pycompat::pyint::int_digits(s) else {
        return Err(format!(
            "ValueError: invalid literal for int() with base 10: {}",
            pycompat::str_repr(s)
        ));
    };
    let n = pycompat::pyint::digit_count(&text);
    if n > INT_MAX_STR_DIGITS {
        return Err(format!(
            "ValueError: Exceeds the limit ({INT_MAX_STR_DIGITS} digits) for integer string conversion: value has {n} digits; use sys.set_int_max_str_digits() to increase the limit"
        ));
    }
    Ok(P::int_text(&text))
}

/// `int(f)` for a float (exact, any size).
pub fn float_to_int(f: f64) -> R<P> {
    if f.is_nan() {
        return Err("ValueError: cannot convert float NaN to integer".into());
    }
    if f.is_infinite() {
        return Err("OverflowError: cannot convert float infinity to integer".into());
    }
    let t = f.trunc();
    if t.abs() < 1e38 {
        return Ok(P::Int(t as i128));
    }
    Ok(P::big(BigInt::from_f64_exact(t)))
}

/// Python `int(str)` (base 10): surrounding whitespace, a sign, `_` between digits.
pub fn parse_int(s: &str) -> Option<i128> {
    let t = s.trim_matches(is_py_space);
    let (neg, body) = match t.as_bytes().first() {
        Some(b'-') => (true, &t[1..]),
        Some(b'+') => (false, &t[1..]),
        _ => (false, t),
    };
    if body.is_empty() || body.starts_with('_') || body.ends_with('_') || body.contains("__") {
        return None;
    }
    let mut v: i128 = 0;
    for c in body.chars() {
        if c == '_' {
            continue;
        }
        let d = unicode_digit(c)?;
        v = v.checked_mul(10)?.checked_add(i128::from(d))?;
    }
    Some(if neg { -v } else { v })
}

/// The value of a decimal digit (Unicode category Nd), as `int()` and `float()` accept them.
fn unicode_digit(c: char) -> Option<u32> {
    if c.is_ascii_digit() {
        return c.to_digit(10);
    }
    use unicode_properties::{GeneralCategory, UnicodeGeneralCategory};
    if c.general_category() != GeneralCategory::DecimalNumber {
        return None;
    }
    // Every maximal run of Nd code points is made of whole blocks of ten, each starting at
    // its zero, so the value is the distance from the run's start, modulo ten.
    let mut start = c as u32;
    while let Some(prev) = start.checked_sub(1).and_then(char::from_u32) {
        if prev.general_category() != GeneralCategory::DecimalNumber {
            break;
        }
        start -= 1;
    }
    Some((c as u32 - start) % 10)
}

/// Python `str.isspace()` for one character.
pub fn is_py_space(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n' | '\x0b' | '\x0c' | '\r' | '\x1c'..='\x1f' | ' ' | '\u{85}' | '\u{a0}'
            | '\u{1680}' | '\u{2000}'..='\u{200a}' | '\u{2028}' | '\u{2029}' | '\u{202f}'
            | '\u{205f}' | '\u{3000}'
    )
}

/// Python `float(str)`; `None` where it raises `ValueError`.
pub fn parse_float(s: &str) -> Option<f64> {
    let t = s.trim_matches(is_py_space);
    let ascii: String = t
        .chars()
        .map(|c| unicode_digit(c).map_or(c, |d| char::from_digit(d, 10).unwrap_or(c)))
        .collect();
    let lower = ascii.to_ascii_lowercase();
    let (sign, rest) = match lower.as_bytes().first() {
        Some(b'-') => (-1.0, &lower[1..]),
        Some(b'+') => (1.0, &lower[1..]),
        _ => (1.0, lower.as_str()),
    };
    match rest {
        "inf" | "infinity" => return Some(sign * f64::INFINITY),
        "nan" => return Some(f64::NAN.copysign(sign)),
        _ => {}
    }
    // digits with single underscores between digits only
    let b = rest.as_bytes();
    for (i, &ch) in b.iter().enumerate() {
        if ch == b'_' {
            let ok =
                i > 0 && i + 1 < b.len() && b[i - 1].is_ascii_digit() && b[i + 1].is_ascii_digit();
            if !ok {
                return None;
            }
        }
    }
    let plain: String = rest.chars().filter(|&c| c != '_').collect();
    // grammar: digits [. digits] | . digits, then [e [sign] digits]
    let bytes = plain.as_bytes();
    let mut i = 0;
    let int_digits = bytes.iter().take_while(|c| c.is_ascii_digit()).count();
    i += int_digits;
    let mut frac_digits = 0;
    if i < bytes.len() && bytes[i] == b'.' {
        i += 1;
        frac_digits = bytes[i..].iter().take_while(|c| c.is_ascii_digit()).count();
        i += frac_digits;
    }
    if int_digits + frac_digits == 0 {
        return None;
    }
    if i < bytes.len() && bytes[i] == b'e' {
        i += 1;
        if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
            i += 1;
        }
        let exp_digits = bytes[i..].iter().take_while(|c| c.is_ascii_digit()).count();
        if exp_digits == 0 {
            return None;
        }
        i += exp_digits;
    }
    if i != bytes.len() {
        return None;
    }
    let v: f64 = plain.parse().ok()?;
    Some(sign * v)
}

/// `sum(values)` with CPython's algorithm: an int fast path, then (once a float is seen)
/// Neumaier-compensated float addition, then plain `+`.
pub fn py_sum(values: &[P]) -> R<P> {
    let mut i = 0;
    // int fast path
    let mut acc_int: i128 = 0;
    let mut acc: Option<P> = None;
    while i < values.len() {
        let item = &values[i];
        if let P::Int(_) | P::Bool(_) = item {
            let Some(Num::I(b)) = item.num() else { break };
            if let Some(s) = acc_int.checked_add(b)
                && i64::try_from(s).is_ok()
                && i64::try_from(b).is_ok()
            {
                acc_int = s;
                i += 1;
                continue;
            }
        }
        acc = Some(py_add(&P::Int(acc_int), item)?);
        i += 1;
        break;
    }
    let Some(mut result) = acc else {
        return Ok(P::Int(acc_int));
    };
    if let P::Float(start) = result {
        let mut f = start;
        let mut c = 0.0f64;
        loop {
            if i == values.len() {
                if c != 0.0 && c.is_finite() {
                    f += c;
                }
                return Ok(P::Float(f));
            }
            match &values[i] {
                P::Float(x) => {
                    let x = *x;
                    let t = f + x;
                    if f.abs() >= x.abs() {
                        c += (f - t) + x;
                    } else {
                        c += (x - t) + f;
                    }
                    f = t;
                    i += 1;
                }
                item @ (P::Int(_) | P::Bool(_)) => {
                    let Some(n) = item.num() else { break };
                    f += n.f()?;
                    i += 1;
                }
                _ => {
                    if c != 0.0 && c.is_finite() {
                        f += c;
                    }
                    result = P::Float(f);
                    break;
                }
            }
        }
    }
    while i < values.len() {
        result = py_add(&result, &values[i])?;
        i += 1;
    }
    Ok(result)
}

/// `max(values)`: the first value no later value is greater than.
pub fn py_max(values: &[P]) -> R<P> {
    let Some(first) = values.first() else {
        return Err("ValueError: max() iterable argument is empty".into());
    };
    let mut best = first.clone();
    for item in &values[1..] {
        if py_cmp(">", item, &best)? {
            best = item.clone();
        }
    }
    Ok(best)
}

/// `str.splitlines()`.
pub fn splitlines(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut iter = text.char_indices().peekable();
    while let Some((i, c)) = iter.next() {
        let sep = matches!(
            c,
            '\n' | '\r'
                | '\x0b'
                | '\x0c'
                | '\x1c'
                | '\x1d'
                | '\x1e'
                | '\u{85}'
                | '\u{2028}'
                | '\u{2029}'
        );
        if sep {
            out.push(&text[start..i]);
            let mut end = i + c.len_utf8();
            if c == '\r'
                && let Some(&(j, '\n')) = iter.peek()
            {
                iter.next();
                end = j + 1;
            }
            start = end;
        }
    }
    if start < text.len() {
        out.push(&text[start..]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sum_is_compensated() {
        let v = vec![P::Float(0.1); 10];
        let Ok(P::Float(x)) = py_sum(&v) else {
            panic!("float")
        };
        assert_eq!(x, 1.0);
        let Ok(P::Int(3)) = py_sum(&[P::Int(1), P::Bool(true), P::Int(1)]) else {
            panic!("int")
        };
    }

    #[test]
    fn int_division_is_correctly_rounded() {
        assert_eq!(int_true_div(1, 3), 1.0 / 3.0);
        assert_eq!(int_true_div(i128::from(i64::MAX), 3), 3.0744573456182584e18);
    }

    #[test]
    fn big_ints_follow_python() {
        let big = |t: &str| t.parse::<BigInt>().unwrap_or_default();
        let Ok(P::Big(b)) = float_to_int(1e300) else {
            panic!("big")
        };
        let Ok(P::Big(sq)) = py_mul(&P::Big(b.clone()), &P::Big(b)) else {
            panic!("product")
        };
        assert_eq!(
            (sq / big(&format!("1{}", "0".repeat(590)))).to_string(),
            "10000000000"
        );
        let r = big_true_div(
            &((BigInt::from(1) << 200usize) + 3),
            &big("717897987691852588770249"),
        );
        assert_eq!(r, Ok(2.238393297946874e36));
        assert_eq!(
            big_to_f64(&big("18446744073709553664")),
            Ok(18446744073709551616.0)
        );
        assert_eq!(
            big_to_f64(&big("18446744073709553665")),
            Ok(18446744073709555712.0)
        );
        let ten = |n: usize| big(&format!("1{}", "0".repeat(n)));
        assert_eq!(big_true_div(&ten(400), &(ten(399) + 7)), Ok(10.0));
        assert_eq!(
            big_true_div(&ten(400), &BigInt::from(1)),
            Err("OverflowError: integer division result too large for a float".into())
        );
        assert_eq!(
            py_div(&P::Float(1.0), &P::big(ten(400))).err().as_deref(),
            Some("OverflowError: int too large to convert to float")
        );
        assert!(py_cmp(">", &P::big(ten(309)), &P::Float(1e308)).unwrap_or(false));
        assert!(!py_eq(&P::big(ten(30)), &P::Float(1e30)));
        assert_eq!(P::int_text(&"9".repeat(40)).str(), "9".repeat(40));
    }

    #[test]
    fn float_parsing_follows_python() {
        assert_eq!(parse_float(" 1_0.5 "), Some(10.5));
        assert_eq!(parse_float("1e"), None);
        assert_eq!(parse_float("+Inf"), Some(f64::INFINITY));
        assert_eq!(parse_float("1.e5"), Some(1e5));
        assert_eq!(parse_float("."), None);
    }

    #[test]
    fn splitlines_like_python() {
        assert_eq!(splitlines("a\r\nb\rc\n"), vec!["a", "b", "c"]);
        assert_eq!(splitlines("a\x1fb"), vec!["a\x1fb"]);
    }
}
