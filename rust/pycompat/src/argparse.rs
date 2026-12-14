//! A port of CPython 3.14 `argparse` for the subset the weightless scripts use:
//! positionals and options, store / store_const / store_true / store_false /
//! append / append_const / count / extend / help / version / BooleanOptional
//! actions, nargs (None, N, ?, *, +, REMAINDER, PARSER), type (str, int, float,
//! custom callables), choices, required, defaults (incl. string defaults run
//! through `type`), metavar (str or tuple), argument groups, subparsers (aliases,
//! required, dest), allow_abbrev, prefix matching, `--`, negative numbers,
//! `-xVAL` / `-x=VAL` / `--opt=VAL`, combined short flags, help and usage
//! formatting (HelpFormatter, RawDescriptionHelpFormatter, RawTextHelpFormatter)
//! including 3.14 colors, and the exact error texts.
//!
//! Not ported: mutually exclusive groups, parents, fromfile_prefix_chars,
//! prefix_chars other than '-', intermixed parsing, deprecated=True warnings,
//! conflict_handler='resolve', exit_on_error=False.

use crate::fmt::float_repr;
use crate::str_repr;
use crate::textwrap;
use std::collections::HashSet;
use std::sync::Arc;

// ===================================================================== values

/// A parsed value, shaped like the Python object argparse would store.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    None,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    List(Vec<Value>),
}

impl Value {
    /// Python `str(value)`.
    pub fn py_str(&self) -> String {
        match self {
            Value::None => "None".into(),
            Value::Bool(true) => "True".into(),
            Value::Bool(false) => "False".into(),
            Value::Int(i) => i.to_string(),
            Value::Float(f) => float_repr(*f),
            Value::Str(s) => s.clone(),
            Value::List(items) => format!(
                "[{}]",
                items
                    .iter()
                    .map(|v| v.py_repr())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        }
    }

    /// Python `repr(value)`.
    pub fn py_repr(&self) -> String {
        match self {
            Value::Str(s) => str_repr(s),
            other => other.py_str(),
        }
    }

    /// Python truthiness.
    pub fn truthy(&self) -> bool {
        match self {
            Value::None => false,
            Value::Bool(b) => *b,
            Value::Int(i) => *i != 0,
            Value::Float(f) => *f != 0.0,
            Value::Str(s) => !s.is_empty(),
            Value::List(l) => !l.is_empty(),
        }
    }

    /// Python `==` (1 == 1.0 == True).
    pub fn py_eq(&self, other: &Value) -> bool {
        let num = |v: &Value| -> Option<f64> {
            match v {
                Value::Bool(b) => Some(*b as i64 as f64),
                Value::Int(i) => Some(*i as f64),
                Value::Float(f) => Some(*f),
                _ => None,
            }
        };
        match (self, other) {
            (Value::Int(a), Value::Int(b)) => a == b,
            (Value::List(a), Value::List(b)) => {
                a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.py_eq(y))
            }
            _ => match (num(self), num(other)) {
                (Some(a), Some(b)) => a == b,
                _ => self == other,
            },
        }
    }
}

impl From<&str> for Value {
    fn from(s: &str) -> Self {
        Value::Str(s.to_string())
    }
}
impl From<String> for Value {
    fn from(s: String) -> Self {
        Value::Str(s)
    }
}
impl From<i64> for Value {
    fn from(i: i64) -> Self {
        Value::Int(i)
    }
}
impl From<f64> for Value {
    fn from(f: f64) -> Self {
        Value::Float(f)
    }
}
impl From<bool> for Value {
    fn from(b: bool) -> Self {
        Value::Bool(b)
    }
}

// ===================================================================== types

/// What a type callable can raise.
#[derive(Clone, Debug, PartialEq)]
pub enum TypeError {
    /// `raise argparse.ArgumentTypeError(msg)`: the error text is `msg`.
    ArgumentType(String),
    /// `ValueError` / `TypeError`: the error text is `invalid <name> value: '<arg>'`.
    Value,
}

/// A custom type callable.
pub type TypeFn = Arc<dyn Fn(&str) -> Result<Value, TypeError> + Send + Sync>;

/// `type=` for an argument.
#[derive(Clone)]
pub enum Type {
    /// `type=str` (or no type).
    Str,
    /// `type=int` (Python `int(s)`; values beyond i64 are rejected as invalid).
    Int,
    /// `type=float` (Python `float(s)`).
    Float,
    /// A user function; `name` is its `__name__`, used in "invalid NAME value" errors.
    Custom(String, TypeFn),
}

impl Type {
    /// Build a custom type from a closure.
    pub fn custom<F>(name: &str, f: F) -> Type
    where
        F: Fn(&str) -> Result<Value, TypeError> + Send + Sync + 'static,
    {
        Type::Custom(name.to_string(), Arc::new(f))
    }

    fn name(&self) -> &str {
        match self {
            Type::Str => "str",
            Type::Int => "int",
            Type::Float => "float",
            Type::Custom(n, _) => n,
        }
    }

    fn call(&self, s: &str) -> Result<Value, TypeError> {
        match self {
            Type::Str => Ok(Value::Str(s.to_string())),
            Type::Int => py_int(s).map(Value::Int).ok_or(TypeError::Value),
            Type::Float => py_float(s).map(Value::Float).ok_or(TypeError::Value),
            Type::Custom(_, f) => f(s),
        }
    }
}

impl std::fmt::Debug for Type {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Type({})", self.name())
    }
}

fn strip_py_ws(s: &str) -> &str {
    s.trim_matches(textwrap::is_py_space)
}

/// Remove single underscores between digits (Python numeric literal rules);
/// `None` if underscores are misplaced.
fn strip_underscores(s: &str, is_digit: impl Fn(char) -> bool) -> Option<String> {
    let c: Vec<char> = s.chars().collect();
    let mut out = String::new();
    for (i, &ch) in c.iter().enumerate() {
        if ch == '_' {
            let ok = i > 0 && is_digit(c[i - 1]) && i + 1 < c.len() && is_digit(c[i + 1]);
            if !ok {
                return None;
            }
        } else {
            out.push(ch);
        }
    }
    Some(out)
}

/// Python `int(s)` for base 10 (whitespace, sign, underscores, Unicode digits).
pub fn py_int(s: &str) -> Option<i64> {
    let t = strip_py_ws(s);
    let (neg, body) = match t.chars().next() {
        Some('-') => (true, &t[1..]),
        Some('+') => (false, &t[1..]),
        _ => (false, t),
    };
    if body.is_empty() {
        return None;
    }
    let digits = strip_underscores(body, textwrap::is_digit)?;
    let mut v: i128 = 0;
    for ch in digits.chars() {
        let d = decimal_value(ch)?;
        v = v * 10 + d as i128;
        if v > i64::MAX as i128 + 1 {
            return None;
        }
    }
    let v = if neg { -v } else { v };
    i64::try_from(v).ok()
}

fn decimal_value(c: char) -> Option<u32> {
    if c.is_ascii_digit() {
        return c.to_digit(10);
    }
    if !textwrap::is_digit(c) {
        return None;
    }
    // Unicode Nd digits come in contiguous runs of ten starting at a zero.
    let mut z = c as u32;
    for _ in 0..10 {
        let ch = char::from_u32(z)?;
        if !textwrap::is_digit(ch) {
            return None;
        }
        let prev = char::from_u32(z.wrapping_sub(1));
        if prev.is_none_or(|p| !textwrap::is_digit(p)) || (c as u32 - z) == 9 {
            break;
        }
        z -= 1;
    }
    let d = c as u32 - z;
    if d <= 9 { Some(d) } else { None }
}

/// Python `float(s)` for a str: non-ASCII Unicode whitespace and decimal digits are first
/// mapped to ASCII (any other non-ASCII char fails), underscores are allowed only between
/// digits, surrounding whitespace is stripped, then `inf`/`infinity`/`nan` (any case,
/// optional sign) or a decimal literal with optional exponent.
pub fn py_float(s: &str) -> Option<f64> {
    let mut t = String::with_capacity(s.len());
    for c in s.chars() {
        // _PyUnicode_TransformDecimalAndSpaceToASCII: ASCII (below DEL) is kept as is.
        if (c as u32) < 127 {
            t.push(c);
        } else if crate::pyint::is_space(c) {
            t.push(' ');
        } else {
            let d = crate::pyint::decimal_value(c)?;
            t.push(char::from(b'0' + d as u8));
        }
    }
    if t.contains('_') {
        let mut out = String::with_capacity(t.len());
        let mut prev = '\0';
        for c in t.chars() {
            if c == '_' {
                if !prev.is_ascii_digit() {
                    return None;
                }
            } else {
                if prev == '_' && !c.is_ascii_digit() {
                    return None;
                }
                out.push(c);
            }
            prev = c;
        }
        if prev == '_' {
            return None;
        }
        t = out;
    }
    let t = t.trim_matches(|c| matches!(c, ' ' | '\t' | '\n' | '\x0b' | '\x0c' | '\r'));
    let (neg, body) = match t.as_bytes().first() {
        Some(b'-') => (true, &t[1..]),
        Some(b'+') => (false, &t[1..]),
        _ => (false, t),
    };
    let lower = body.to_ascii_lowercase();
    let v = if lower == "inf" || lower == "infinity" {
        f64::INFINITY
    } else if lower == "nan" {
        f64::NAN
    } else {
        let bytes = body.as_bytes();
        let n = bytes.len();
        let mut i = 0;
        while i < n && bytes[i].is_ascii_digit() {
            i += 1;
        }
        let int_part = &body[..i];
        let mut frac_part = "";
        if i < n && bytes[i] == b'.' {
            i += 1;
            let fs = i;
            while i < n && bytes[i].is_ascii_digit() {
                i += 1;
            }
            frac_part = &body[fs..i];
        }
        if int_part.is_empty() && frac_part.is_empty() {
            return None;
        }
        let mut exp = String::new();
        if i < n && (bytes[i] == b'e' || bytes[i] == b'E') {
            i += 1;
            let es = i;
            if i < n && (bytes[i] == b'+' || bytes[i] == b'-') {
                i += 1;
            }
            let ds = i;
            while i < n && bytes[i].is_ascii_digit() {
                i += 1;
            }
            if i == ds {
                return None;
            }
            exp = format!("e{}", &body[es..i]);
        }
        if i != n {
            return None;
        }
        let int_part = if int_part.is_empty() { "0" } else { int_part };
        let text = if frac_part.is_empty() {
            format!("{int_part}{exp}")
        } else {
            format!("{int_part}.{frac_part}{exp}")
        };
        text.parse::<f64>().ok()?
    };
    Some(if neg { -v } else { v })
}

// ===================================================================== args

/// `nargs=` values other than the default (None).
#[derive(Clone, Debug, PartialEq)]
pub enum Nargs {
    /// `'?'`
    Optional,
    /// `'*'`
    ZeroOrMore,
    /// `'+'`
    OneOrMore,
    /// an int N
    Exactly(usize),
    /// `argparse.REMAINDER`
    Remainder,
    /// `argparse.PARSER` (`'A...'`)
    Parser,
    /// `argparse.SUPPRESS`
    Suppress,
}

#[derive(Clone, Debug, PartialEq)]
enum Na {
    Single,
    N(Nargs),
}

#[derive(Clone, Debug)]
enum Kind {
    Store,
    StoreConst,
    StoreTrue,
    StoreFalse,
    Append,
    AppendConst,
    Count,
    Help,
    Version(String),
    Extend,
    BooleanOptional,
    Parsers(Box<Subparsers>),
}

#[derive(Clone, Debug, PartialEq)]
enum Def {
    Suppress,
    Val(Value),
}

#[derive(Clone, Debug, PartialEq)]
enum Help {
    Suppress,
    Text(Option<String>),
}

/// `metavar=` (a string or a tuple).
#[derive(Clone, Debug, PartialEq)]
enum Metavar {
    One(String),
    Tuple(Vec<String>),
}

#[derive(Clone, Debug)]
struct Action {
    option_strings: Vec<String>,
    dest: Option<String>, // None = SUPPRESS
    kind: Kind,
    nargs: Na,
    is_zero: bool, // nargs == 0
    const_: Value,
    default: Def,
    typ: Option<Type>,
    choices: Option<Vec<Value>>,
    required: bool,
    help: Help,
    metavar: Option<Metavar>,
}

impl Action {
    fn choices(&self) -> Option<Vec<Value>> {
        if let Kind::Parsers(sp) = &self.kind {
            return Some(
                sp.names
                    .iter()
                    .map(|(n, _)| Value::Str(n.clone()))
                    .collect(),
            );
        }
        self.choices.clone()
    }
    fn help_text(&self) -> Option<&str> {
        match &self.help {
            Help::Text(Some(s)) => Some(s),
            _ => None,
        }
    }
    fn nargs_repr(&self) -> String {
        if self.is_zero {
            return "0".into();
        }
        match &self.nargs {
            Na::Single => "None".into(),
            Na::N(Nargs::Optional) => "'?'".into(),
            Na::N(Nargs::ZeroOrMore) => "'*'".into(),
            Na::N(Nargs::OneOrMore) => "'+'".into(),
            Na::N(Nargs::Exactly(n)) => n.to_string(),
            Na::N(Nargs::Remainder) => "'...'".into(),
            Na::N(Nargs::Parser) => "'A...'".into(),
            Na::N(Nargs::Suppress) => "'==SUPPRESS=='".into(),
        }
    }
}

/// Builder for one `add_argument` call.
#[derive(Clone, Debug)]
pub struct Arg {
    names: Vec<String>,
    dest: Option<String>,
    kind: Kind,
    nargs: Option<Nargs>,
    const_: Option<Value>,
    default: Option<Def>,
    typ: Option<Type>,
    choices: Option<Vec<Value>>,
    required: Option<bool>,
    help: Option<Help>,
    metavar: Option<Metavar>,
}

impl Arg {
    fn base(names: Vec<String>) -> Arg {
        Arg {
            names,
            dest: None,
            kind: Kind::Store,
            nargs: None,
            const_: None,
            default: None,
            typ: None,
            choices: None,
            required: None,
            help: None,
            metavar: None,
        }
    }
    /// `add_argument("name")`
    pub fn positional(dest: &str) -> Arg {
        Arg::base(vec![dest.to_string()])
    }
    /// `add_argument("-o", "--out")`
    pub fn option(flags: &[&str]) -> Arg {
        Arg::base(flags.iter().map(|s| s.to_string()).collect())
    }
    /// `help=`
    pub fn help(mut self, s: &str) -> Arg {
        self.help = Some(Help::Text(Some(s.to_string())));
        self
    }
    /// `help=argparse.SUPPRESS`
    pub fn help_suppress(mut self) -> Arg {
        self.help = Some(Help::Suppress);
        self
    }
    /// `metavar=`
    pub fn metavar(mut self, s: &str) -> Arg {
        self.metavar = Some(Metavar::One(s.to_string()));
        self
    }
    /// `metavar=(a, b, ...)`
    pub fn metavar_tuple(mut self, s: &[&str]) -> Arg {
        self.metavar = Some(Metavar::Tuple(s.iter().map(|x| x.to_string()).collect()));
        self
    }
    /// `dest=`
    pub fn dest(mut self, s: &str) -> Arg {
        self.dest = Some(s.to_string());
        self
    }
    /// `default="..."`
    pub fn default_str(mut self, s: &str) -> Arg {
        self.default = Some(Def::Val(Value::Str(s.to_string())));
        self
    }
    /// `default=<int>`
    pub fn default_int(mut self, i: i64) -> Arg {
        self.default = Some(Def::Val(Value::Int(i)));
        self
    }
    /// `default=<float>`
    pub fn default_float(mut self, f: f64) -> Arg {
        self.default = Some(Def::Val(Value::Float(f)));
        self
    }
    /// `default=True/False`
    pub fn default_bool(mut self, b: bool) -> Arg {
        self.default = Some(Def::Val(Value::Bool(b)));
        self
    }
    /// `default=None` (explicit)
    pub fn default_none(mut self) -> Arg {
        self.default = Some(Def::Val(Value::None));
        self
    }
    /// `default=<any value>`
    pub fn default_value(mut self, v: Value) -> Arg {
        self.default = Some(Def::Val(v));
        self
    }
    /// `default=argparse.SUPPRESS`
    pub fn default_suppress(mut self) -> Arg {
        self.default = Some(Def::Suppress);
        self
    }
    /// `action="store_true"`
    pub fn store_true(mut self) -> Arg {
        self.kind = Kind::StoreTrue;
        self
    }
    /// `action="store_false"`
    pub fn store_false(mut self) -> Arg {
        self.kind = Kind::StoreFalse;
        self
    }
    /// `action="store_const", const=v`
    pub fn store_const(mut self, v: Value) -> Arg {
        self.kind = Kind::StoreConst;
        self.const_ = Some(v);
        self
    }
    /// `action="append"`
    pub fn append(mut self) -> Arg {
        self.kind = Kind::Append;
        self
    }
    /// `action="append_const", const=v`
    pub fn append_const(mut self, v: Value) -> Arg {
        self.kind = Kind::AppendConst;
        self.const_ = Some(v);
        self
    }
    /// `action="count"`
    pub fn count(mut self) -> Arg {
        self.kind = Kind::Count;
        self
    }
    /// `action="extend"`
    pub fn extend(mut self) -> Arg {
        self.kind = Kind::Extend;
        self
    }
    /// `action="help"`
    pub fn help_action(mut self) -> Arg {
        self.kind = Kind::Help;
        self
    }
    /// `action="version", version=s`
    pub fn version(mut self, s: &str) -> Arg {
        self.kind = Kind::Version(s.to_string());
        self
    }
    /// `action=argparse.BooleanOptionalAction`
    pub fn boolean_optional(mut self) -> Arg {
        self.kind = Kind::BooleanOptional;
        self
    }
    /// `type=`
    pub fn typ(mut self, t: Type) -> Arg {
        self.typ = Some(t);
        self
    }
    /// `nargs=`
    pub fn nargs(mut self, n: Nargs) -> Arg {
        self.nargs = Some(n);
        self
    }
    /// `choices=[...]` (strings)
    pub fn choices(mut self, c: &[&str]) -> Arg {
        self.choices = Some(c.iter().map(|s| Value::Str(s.to_string())).collect());
        self
    }
    /// `choices=[...]` (any values, e.g. ints)
    pub fn choices_values(mut self, c: Vec<Value>) -> Arg {
        self.choices = Some(c);
        self
    }
    /// `required=`
    pub fn required(mut self, b: bool) -> Arg {
        self.required = Some(b);
        self
    }
    /// `const=` (for nargs='?')
    pub fn const_value(mut self, v: Value) -> Arg {
        self.const_ = Some(v);
        self
    }
    /// `const="..."`
    pub fn const_str(mut self, s: &str) -> Arg {
        self.const_ = Some(Value::Str(s.to_string()));
        self
    }
    /// `const=<int>`
    pub fn const_int(mut self, i: i64) -> Arg {
        self.const_ = Some(Value::Int(i));
        self
    }
}

// ===================================================================== namespace

/// `argparse.Namespace`: attributes in the order argparse set them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Namespace {
    items: Vec<(String, Value)>,
}

impl Namespace {
    /// The raw value of an attribute.
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.items.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }
    /// Set (or add) an attribute.
    pub fn set(&mut self, key: &str, v: Value) {
        if let Some(slot) = self.items.iter_mut().find(|(k, _)| k == key) {
            slot.1 = v;
        } else {
            self.items.push((key.to_string(), v));
        }
    }
    /// `hasattr(ns, key)`
    pub fn contains(&self, key: &str) -> bool {
        self.get(key).is_some()
    }
    fn remove(&mut self, key: &str) -> Option<Value> {
        let i = self.items.iter().position(|(k, _)| k == key)?;
        Some(self.items.remove(i).1)
    }
    /// All attributes in order.
    pub fn items(&self) -> &[(String, Value)] {
        &self.items
    }
    /// A str attribute; `None` when missing or None; other values give their `str()`.
    pub fn get_str(&self, key: &str) -> Option<String> {
        match self.get(key)? {
            Value::None => None,
            Value::Str(s) => Some(s.clone()),
            v => Some(v.py_str()),
        }
    }
    /// Truthiness of an attribute (missing = false).
    pub fn get_bool(&self, key: &str) -> bool {
        self.get(key).is_some_and(Value::truthy)
    }
    /// An int attribute (bools count as 0/1).
    pub fn get_int(&self, key: &str) -> Option<i64> {
        match self.get(key)? {
            Value::Int(i) => Some(*i),
            Value::Bool(b) => Some(*b as i64),
            _ => None,
        }
    }
    /// A float attribute (ints are widened).
    pub fn get_float(&self, key: &str) -> Option<f64> {
        match self.get(key)? {
            Value::Float(f) => Some(*f),
            Value::Int(i) => Some(*i as f64),
            Value::Bool(b) => Some(*b as i64 as f64),
            _ => None,
        }
    }
    /// A list attribute as strings (`str()` of each item); None/missing = empty.
    pub fn get_list(&self, key: &str) -> Vec<String> {
        match self.get(key) {
            Some(Value::List(l)) => l.iter().map(|v| v.py_str()).collect(),
            Some(Value::None) | None => Vec::new(),
            Some(v) => vec![v.py_str()],
        }
    }
    /// `getattr(ns, key) is None` (missing counts as None).
    pub fn is_none(&self, key: &str) -> bool {
        matches!(self.get(key), None | Some(Value::None))
    }
    /// Python `repr(namespace)`: `Namespace(a=1, b='x')`.
    pub fn py_repr(&self) -> String {
        let parts: Vec<String> = self
            .items
            .iter()
            .map(|(k, v)| format!("{k}={}", v.py_repr()))
            .collect();
        format!("Namespace({})", parts.join(", "))
    }
}

/// How a parse ended without a namespace: help/version (code 0) or an error (code 2).
#[derive(Clone, Debug, PartialEq)]
pub struct Exit {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

impl Exit {
    /// Write stdout/stderr to the process streams and return the exit code.
    pub fn emit(&self) -> i32 {
        use std::io::Write;
        if !self.stdout.is_empty() {
            let mut o = std::io::stdout().lock();
            let _ = o.write_all(self.stdout.as_bytes());
            let _ = o.flush();
        }
        if !self.stderr.is_empty() {
            // sys.stderr writes surrogates (undecodable argv bytes) as `\udcXX`.
            let text = crate::pystr::backslashreplace(&self.stderr);
            let mut e = std::io::stderr().lock();
            let _ = e.write_all(text.as_bytes());
            let _ = e.flush();
        }
        self.code
    }
}

// ===================================================================== subparsers

/// The `_SubParsersAction` returned by [`ArgumentParser::add_subparsers`].
#[derive(Clone, Debug)]
pub struct Subparsers {
    prog_prefix: String,
    /// (name or alias, index into `parsers`)
    names: Vec<(String, usize)>,
    parsers: Vec<ArgumentParser>,
    choices_actions: Vec<Action>,
    color: bool,
    owner_action: Option<usize>,
    pending: Vec<SubOpt>,
}

#[derive(Clone, Debug)]
enum SubOpt {
    Required(bool),
    Help(String),
    Metavar(String),
}

impl Subparsers {
    /// `add_parser(name, help=...)` (help `None` = not passed).
    pub fn add_parser(&mut self, name: &str, help: Option<&str>) -> &mut ArgumentParser {
        self.add_parser_with(name, help, &[])
    }

    /// `add_parser(name, help=..., aliases=[...])`
    pub fn add_parser_with(
        &mut self,
        name: &str,
        help: Option<&str>,
        aliases: &[&str],
    ) -> &mut ArgumentParser {
        let prog = format!("{} {}", self.prog_prefix, name);
        let mut p = ArgumentParser::new(&prog);
        p.color = self.color;
        if let Some(h) = help {
            let mut metavar = name.to_string();
            if !aliases.is_empty() {
                metavar = format!("{} ({})", metavar, aliases.join(", "));
            }
            self.choices_actions.push(Action {
                option_strings: vec![],
                dest: Some(name.to_string()),
                kind: Kind::Store,
                nargs: Na::Single,
                is_zero: false,
                const_: Value::None,
                default: Def::Val(Value::None),
                typ: None,
                choices: None,
                required: false,
                help: Help::Text(Some(h.to_string())),
                metavar: Some(Metavar::One(metavar)),
            });
        }
        let idx = self.parsers.len();
        self.parsers.push(p);
        self.names.push((name.to_string(), idx));
        for a in aliases {
            self.names.push((a.to_string(), idx));
        }
        &mut self.parsers[idx]
    }

    /// `add_subparsers(required=...)`
    pub fn required(&mut self, b: bool) -> &mut Self {
        self.pending.push(SubOpt::Required(b));
        self
    }
    /// `add_subparsers(help=...)`
    pub fn help(&mut self, s: &str) -> &mut Self {
        self.pending.push(SubOpt::Help(s.to_string()));
        self
    }
    /// `add_subparsers(metavar=...)`
    pub fn metavar(&mut self, s: &str) -> &mut Self {
        self.pending.push(SubOpt::Metavar(s.to_string()));
        self
    }

    /// The parser registered under `name` (or alias).
    pub fn parser(&self, name: &str) -> Option<&ArgumentParser> {
        self.names
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, i)| &self.parsers[*i])
    }

    fn lookup(&self, name: &str) -> Option<&ArgumentParser> {
        self.parser(name)
    }
}

// ===================================================================== parser

#[derive(Clone, Debug)]
struct Group {
    title: Option<String>,
    description: Option<String>,
    actions: Vec<usize>,
}

/// Formatter selection.
#[derive(Clone, Copy, Debug, PartialEq)]
enum FormatterClass {
    Help,
    RawDescription,
    RawText,
    ArgumentDefaults,
}

/// Rendering context: terminal width and whether colors are on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ctx {
    /// `shutil.get_terminal_size().columns`
    pub columns: usize,
    /// result of `_colorize.can_colorize()`
    pub colorize: bool,
}

impl Ctx {
    /// The context of the running process (COLUMNS / tty size, color env + isatty).
    pub fn from_env() -> Ctx {
        Ctx {
            columns: crate::terminal_columns(),
            colorize: crate::can_colorize(),
        }
    }
}

/// `argparse.ArgumentParser`.
#[derive(Clone, Debug)]
pub struct ArgumentParser {
    prog: String,
    usage: Option<String>,
    description: Option<String>,
    epilog: Option<String>,
    formatter: FormatterClass,
    add_help: bool,
    allow_abbrev: bool,
    color: bool,
    suggest_on_error: bool,
    actions: Vec<Action>,
    groups: Vec<Group>,
    option_index: Vec<(String, usize)>,
    defaults: Vec<(String, Value)>,
    has_negative_number_optionals: bool,
    subparsers: Option<usize>,
}

const UNRECOGNIZED: &str = "_UNRECOGNIZED_ARGS_ATTR";

enum Fail {
    Arg(Option<String>, String),
    Exit(Exit),
}

fn arg_err(action: &Action, msg: String) -> Fail {
    Fail::Arg(action_name(action), msg)
}

fn looks_negative(s: &str) -> bool {
    // re.match(r'-\.?\d', s)
    let c: Vec<char> = s.chars().collect();
    if c.first() != Some(&'-') {
        return false;
    }
    match c.get(1) {
        Some('.') => c.get(2).is_some_and(|&d| textwrap::is_digit(d)),
        Some(&d) => textwrap::is_digit(d),
        None => false,
    }
}

fn action_name(a: &Action) -> Option<String> {
    if !a.option_strings.is_empty() {
        return Some(a.option_strings.join("/"));
    }
    if let Some(m) = &a.metavar {
        return Some(match m {
            Metavar::One(s) => s.clone(),
            Metavar::Tuple(t) => {
                let star = matches!(a.nargs, Na::N(Nargs::ZeroOrMore)) && t.len() == 2;
                let plus = matches!(a.nargs, Na::N(Nargs::OneOrMore));
                if (star || plus) && t.len() >= 2 {
                    format!("{}[, {}]", t[0], t[1])
                } else {
                    t.join(", ")
                }
            }
        });
    }
    if let Some(d) = &a.dest {
        return Some(d.clone());
    }
    if let Some(c) = a.choices()
        && !c.is_empty()
    {
        return Some(format!(
            "{{{}}}",
            c.iter().map(|v| v.py_str()).collect::<Vec<_>>().join(",")
        ));
    }
    None
}

impl ArgumentParser {
    /// `argparse.ArgumentParser(prog=prog)` (add_help=True adds -h/--help).
    pub fn new(prog: &str) -> Self {
        let mut p = ArgumentParser {
            prog: prog.to_string(),
            usage: None,
            description: None,
            epilog: None,
            formatter: FormatterClass::Help,
            add_help: true,
            allow_abbrev: true,
            color: true,
            suggest_on_error: false,
            actions: Vec::new(),
            groups: vec![
                Group {
                    title: Some("positional arguments".into()),
                    description: None,
                    actions: vec![],
                },
                Group {
                    title: Some("options".into()),
                    description: None,
                    actions: vec![],
                },
            ],
            option_index: Vec::new(),
            defaults: Vec::new(),
            has_negative_number_optionals: false,
            subparsers: None,
        };
        p.add(
            Arg::option(&["-h", "--help"])
                .help_action()
                .default_suppress()
                .help("show this help message and exit"),
        );
        p
    }
    /// `description=`
    pub fn description(mut self, s: &str) -> Self {
        self.description = Some(s.to_string());
        self
    }
    /// `epilog=`
    pub fn epilog(mut self, s: &str) -> Self {
        self.epilog = Some(s.to_string());
        self
    }
    /// `usage=` (may contain `%(prog)s`)
    pub fn usage(mut self, s: &str) -> Self {
        self.usage = Some(s.to_string());
        self
    }
    /// `formatter_class=argparse.RawDescriptionHelpFormatter`
    pub fn formatter_raw_description(mut self) -> Self {
        self.formatter = FormatterClass::RawDescription;
        self
    }
    /// `formatter_class=argparse.RawTextHelpFormatter`
    pub fn formatter_raw_text(mut self) -> Self {
        self.formatter = FormatterClass::RawText;
        self
    }
    /// `formatter_class=argparse.ArgumentDefaultsHelpFormatter`
    pub fn formatter_argument_defaults(mut self) -> Self {
        self.formatter = FormatterClass::ArgumentDefaults;
        self
    }
    /// `allow_abbrev=`
    pub fn allow_abbrev(mut self, b: bool) -> Self {
        self.allow_abbrev = b;
        self
    }
    /// `color=` (3.14; default True: colors only when `can_colorize()`)
    pub fn color(mut self, b: bool) -> Self {
        self.color = b;
        self
    }
    /// `suggest_on_error=`
    pub fn suggest_on_error(mut self, b: bool) -> Self {
        self.suggest_on_error = b;
        self
    }
    /// `add_help=False` removes the automatic -h/--help (call before adding arguments).
    pub fn add_help(mut self, b: bool) -> Self {
        if !b && self.add_help {
            self.add_help = false;
            if let Some(i) = self
                .actions
                .iter()
                .position(|a| matches!(a.kind, Kind::Help))
            {
                self.remove_action(i);
            }
        }
        self
    }
    /// In-place setters for parsers returned by [`Subparsers::add_parser`].
    pub fn set_description(&mut self, s: &str) -> &mut Self {
        self.description = Some(s.to_string());
        self
    }
    pub fn set_epilog(&mut self, s: &str) -> &mut Self {
        self.epilog = Some(s.to_string());
        self
    }
    pub fn set_allow_abbrev(&mut self, b: bool) -> &mut Self {
        self.allow_abbrev = b;
        self
    }
    pub fn set_formatter_raw_description(&mut self) -> &mut Self {
        self.formatter = FormatterClass::RawDescription;
        self
    }
    /// `prog`
    pub fn prog(&self) -> &str {
        &self.prog
    }

    fn remove_action(&mut self, i: usize) {
        self.actions.remove(i);
        self.option_index.retain(|(_, j)| *j != i);
        for (_, j) in self.option_index.iter_mut() {
            if *j > i {
                *j -= 1;
            }
        }
        for g in &mut self.groups {
            g.actions.retain(|j| *j != i);
            for j in g.actions.iter_mut() {
                if *j > i {
                    *j -= 1;
                }
            }
        }
        if let Some(s) = self.subparsers
            && s > i
        {
            self.subparsers = Some(s - 1);
        }
    }

    /// `set_defaults(key=value)`
    pub fn set_default(&mut self, key: &str, v: Value) -> &mut Self {
        if let Some(slot) = self.defaults.iter_mut().find(|(k, _)| k == key) {
            slot.1 = v.clone();
        } else {
            self.defaults.push((key.to_string(), v.clone()));
        }
        for a in &mut self.actions {
            if a.dest.as_deref() == Some(key) {
                a.default = Def::Val(v.clone());
            }
        }
        self
    }

    /// `add_argument_group(title, description)`; returns a handle for [`ArgumentParser::add_to`].
    pub fn add_argument_group(&mut self, title: Option<&str>, description: Option<&str>) -> usize {
        self.groups.push(Group {
            title: title.map(String::from),
            description: description.map(String::from),
            actions: vec![],
        });
        self.groups.len() - 1
    }

    /// `parser.add_argument(...)`
    pub fn add(&mut self, a: Arg) -> &mut Self {
        let positional = a.names.len() == 1 && !a.names[0].starts_with('-');
        let g = if positional { 0 } else { 1 };
        self.add_to(g, a)
    }

    /// `group.add_argument(...)`
    pub fn add_to(&mut self, group: usize, a: Arg) -> &mut Self {
        let action = self.build_action(a);
        let idx = self.actions.len();
        for s in &action.option_strings {
            if looks_negative(s) {
                self.has_negative_number_optionals = true;
            }
            if let Some(slot) = self.option_index.iter_mut().find(|(k, _)| k == s) {
                // conflict_handler='error' would raise; keep the newest
                slot.1 = idx;
            } else {
                self.option_index.push((s.clone(), idx));
            }
        }
        self.actions.push(action);
        let g = group.min(self.groups.len() - 1);
        self.groups[g].actions.push(idx);
        self
    }

    fn build_action(&self, a: Arg) -> Action {
        let positional = a.names.len() == 1 && !a.names[0].starts_with('-');
        let (option_strings, mut dest) = if positional {
            (vec![], Some(a.names[0].clone()))
        } else {
            let dest = a.dest.clone().unwrap_or_else(|| {
                let pick = a
                    .names
                    .iter()
                    .find(|s| s.starts_with("--"))
                    .unwrap_or(&a.names[0]);
                pick.trim_start_matches('-').replace('-', "_")
            });
            (a.names.clone(), Some(dest))
        };
        let mut option_strings = option_strings;
        let (is_zero, nargs) = match &a.kind {
            Kind::StoreConst
            | Kind::StoreTrue
            | Kind::StoreFalse
            | Kind::AppendConst
            | Kind::Count
            | Kind::Help
            | Kind::Version(_)
            | Kind::BooleanOptional => (true, Na::Single),
            _ => (false, a.nargs.clone().map(Na::N).unwrap_or(Na::Single)),
        };
        if let Kind::BooleanOptional = a.kind {
            let mut v = Vec::new();
            for s in option_strings {
                v.push(s.clone());
                if let Some(rest) = s.strip_prefix("--") {
                    v.push(format!("--no-{rest}"));
                }
            }
            option_strings = v;
        }
        let mut default = match &a.default {
            Some(d) => d.clone(),
            None => {
                let d = dest.as_deref().unwrap_or("");
                match self.defaults.iter().find(|(k, _)| k == d) {
                    Some((_, v)) => Def::Val(v.clone()),
                    None => match a.kind {
                        Kind::StoreTrue => Def::Val(Value::Bool(false)),
                        Kind::StoreFalse => Def::Val(Value::Bool(true)),
                        Kind::Help | Kind::Version(_) => Def::Suppress,
                        _ => Def::Val(Value::None),
                    },
                }
            }
        };
        if matches!(a.kind, Kind::Help | Kind::Version(_)) {
            if a.dest.is_none() {
                dest = None;
            }
            if a.default.is_none() {
                default = Def::Suppress;
            }
        }
        let const_ = match a.kind {
            Kind::StoreTrue => Value::Bool(true),
            Kind::StoreFalse => Value::Bool(false),
            _ => a.const_.clone().unwrap_or(Value::None),
        };
        let required = if positional {
            !matches!(
                nargs,
                Na::N(Nargs::Optional | Nargs::ZeroOrMore | Nargs::Remainder | Nargs::Suppress)
            )
        } else {
            a.required.unwrap_or(false)
        };
        let help = match (&a.help, &a.kind) {
            (Some(h), _) => h.clone(),
            (None, Kind::Version(_)) => {
                Help::Text(Some("show program's version number and exit".into()))
            }
            (None, _) => Help::Text(None),
        };
        Action {
            option_strings,
            dest,
            kind: a.kind,
            nargs,
            is_zero,
            const_,
            default,
            typ: a.typ,
            choices: a.choices,
            required,
            help,
            metavar: a.metavar,
        }
    }

    /// `add_subparsers(dest=dest)` (`dest` "" = SUPPRESS). The subparsers action goes
    /// in the "positional arguments" group.
    pub fn add_subparsers(&mut self, dest: &str) -> &mut Subparsers {
        self.add_subparsers_titled(dest, None, None)
    }

    /// `add_subparsers(dest=..., title=..., description=...)`: with a title or
    /// description the action gets its own group (title defaults to "subcommands").
    pub fn add_subparsers_titled(
        &mut self,
        dest: &str,
        title: Option<&str>,
        description: Option<&str>,
    ) -> &mut Subparsers {
        let group = if title.is_some() || description.is_some() {
            self.add_argument_group(Some(title.unwrap_or("subcommands")), description)
        } else {
            0
        };
        // prog prefix: usage of positionals so far, without "usage: ", no color
        let ctx = Ctx {
            columns: crate::terminal_columns(),
            colorize: false,
        };
        let positionals: Vec<&Action> = self
            .actions
            .iter()
            .filter(|a| a.option_strings.is_empty())
            .collect();
        let f = Fmt::new(self, ctx);
        let usage = f.format_usage_block(None, &positionals, Some(""));
        let prefix = normalize_help(&usage).trim().to_string();
        let sp = Subparsers {
            prog_prefix: prefix,
            names: vec![],
            parsers: vec![],
            choices_actions: vec![],
            color: self.color,
            owner_action: None,
            pending: vec![],
        };
        let action = Action {
            option_strings: vec![],
            dest: if dest.is_empty() {
                None
            } else {
                Some(dest.to_string())
            },
            kind: Kind::Parsers(Box::new(sp)),
            nargs: Na::N(Nargs::Parser),
            is_zero: false,
            const_: Value::None,
            default: Def::Val(Value::None),
            typ: None,
            choices: None,
            required: false,
            help: Help::Text(None),
            metavar: None,
        };
        let idx = self.actions.len();
        self.actions.push(action);
        self.groups[group].actions.push(idx);
        self.subparsers = Some(idx);
        match &mut self.actions[idx].kind {
            Kind::Parsers(sp) => {
                sp.owner_action = Some(idx);
                sp
            }
            _ => unreachable!("just inserted a subparsers action"),
        }
    }

    /// Apply pending `required/help/metavar` settings made on the Subparsers handle.
    fn resolved(&self) -> std::borrow::Cow<'_, ArgumentParser> {
        let pending = self
            .actions
            .iter()
            .any(|a| matches!(&a.kind, Kind::Parsers(sp) if !sp.pending.is_empty()));
        if !pending {
            return std::borrow::Cow::Borrowed(self);
        }
        let mut p = self.clone();
        for a in &mut p.actions {
            let mut opts = Vec::new();
            if let Kind::Parsers(sp) = &mut a.kind {
                opts = std::mem::take(&mut sp.pending);
            }
            for o in opts {
                match o {
                    SubOpt::Required(b) => a.required = b,
                    SubOpt::Help(h) => a.help = Help::Text(Some(h)),
                    SubOpt::Metavar(m) => a.metavar = Some(Metavar::One(m)),
                }
            }
        }
        std::borrow::Cow::Owned(p)
    }

    // ------------------------------------------------------------- formatting

    /// `parser.format_help()` for this process (terminal width, colors).
    pub fn format_help(&self) -> String {
        self.format_help_ctx(Ctx::from_env())
    }

    /// `parser.format_usage()` for this process.
    pub fn format_usage(&self) -> String {
        self.format_usage_ctx(Ctx::from_env())
    }

    /// `format_help()` with an explicit width/color context.
    pub fn format_help_ctx(&self, ctx: Ctx) -> String {
        let p = self.resolved();
        p.format_help_inner(ctx)
    }

    /// `format_usage()` with an explicit width/color context.
    pub fn format_usage_ctx(&self, ctx: Ctx) -> String {
        let p = self.resolved();
        let f = Fmt::new(&p, ctx);
        let acts: Vec<&Action> = p.actions.iter().collect();
        normalize_help(&f.format_usage_block(p.usage.as_deref(), &acts, None))
    }

    fn format_help_inner(&self, ctx: Ctx) -> String {
        let mut f = Fmt::new(self, ctx);
        // pass 1: invocation lengths (HelpFormatter.add_argument)
        for g in &self.groups {
            for &i in &g.actions {
                let a = &self.actions[i];
                if a.help == Help::Suppress {
                    continue;
                }
                let mut l = f.decolor(&f.invocation(a)).chars().count() + 2;
                if let Kind::Parsers(sp) = &a.kind {
                    for s in &sp.choices_actions {
                        l = l.max(f.decolor(&f.invocation(s)).chars().count() + 4);
                    }
                }
                f.action_max_length = f.action_max_length.max(l);
            }
        }
        let acts: Vec<&Action> = self.actions.iter().collect();
        let mut parts = vec![f.format_usage_block(self.usage.as_deref(), &acts, None)];
        if let Some(d) = &self.description {
            parts.push(f.format_text(d, 0));
        }
        for g in &self.groups {
            let mut items = Vec::new();
            if let Some(d) = &g.description {
                items.push(f.format_text(d, 2));
            }
            for &i in &g.actions {
                let a = &self.actions[i];
                if a.help == Help::Suppress {
                    continue;
                }
                items.push(f.format_action(a, 2));
            }
            let item_help: String = items.concat();
            if item_help.is_empty() {
                continue;
            }
            let heading = match &g.title {
                Some(t) => format!("{}{}:{}\n", f.t.heading, t, f.t.reset),
                None => String::new(),
            };
            parts.push(format!("\n{heading}{item_help}\n"));
        }
        if let Some(e) = &self.epilog {
            parts.push(f.format_text(e, 0));
        }
        normalize_help(&parts.concat())
    }

    /// `parser.error(msg)`: usage + "prog: error: msg" on stderr, exit code 2.
    pub fn error(&self, msg: &str) -> Exit {
        self.error_ctx(msg, Ctx::from_env())
    }

    /// `error()` with an explicit context.
    pub fn error_ctx(&self, msg: &str, ctx: Ctx) -> Exit {
        Exit {
            code: 2,
            stdout: String::new(),
            stderr: format!(
                "{}{}: error: {}\n",
                self.format_usage_ctx(ctx),
                self.prog,
                msg
            ),
        }
    }

    // ------------------------------------------------------------- parsing

    /// `parser.parse_args(argv)`
    pub fn parse_args(&self, argv: &[String]) -> Result<Namespace, Exit> {
        self.parse_args_ctx(argv, Ctx::from_env())
    }

    /// `parse_args` with an explicit context (only used for help/error text).
    pub fn parse_args_ctx(&self, argv: &[String], ctx: Ctx) -> Result<Namespace, Exit> {
        let p = self.resolved();
        let (ns, extras) = p.parse_known_inner(argv, ctx)?;
        if !extras.is_empty() {
            return Err(p.error_ctx(
                &format!("unrecognized arguments: {}", extras.join(" ")),
                ctx,
            ));
        }
        Ok(ns)
    }

    /// `parser.parse_known_args(argv)`
    pub fn parse_known_args(&self, argv: &[String]) -> Result<(Namespace, Vec<String>), Exit> {
        self.parse_known_args_ctx(argv, Ctx::from_env())
    }

    /// `parse_known_args` with an explicit context.
    pub fn parse_known_args_ctx(
        &self,
        argv: &[String],
        ctx: Ctx,
    ) -> Result<(Namespace, Vec<String>), Exit> {
        let p = self.resolved();
        p.parse_known_inner(argv, ctx)
    }

    fn parse_known_inner(
        &self,
        argv: &[String],
        ctx: Ctx,
    ) -> Result<(Namespace, Vec<String>), Exit> {
        let mut ns = Namespace::default();
        for a in &self.actions {
            if let Some(d) = &a.dest
                && !ns.contains(d)
                && let Def::Val(v) = &a.default
            {
                ns.set(d, v.clone());
            }
        }
        for (k, v) in &self.defaults {
            if !ns.contains(k) {
                ns.set(k, v.clone());
            }
        }
        let mut extras = match self.parse_known_core(argv, &mut ns, ctx) {
            Ok(e) => e,
            Err(Fail::Exit(e)) => return Err(e),
            Err(Fail::Arg(name, msg)) => {
                let text = match name {
                    Some(n) => format!("argument {n}: {msg}"),
                    None => msg,
                };
                return Err(self.error_ctx(&text, ctx));
            }
        };
        if let Some(Value::List(u)) = ns.remove(UNRECOGNIZED) {
            extras.extend(u.into_iter().map(|v| v.py_str()));
        }
        Ok((ns, extras))
    }

    fn opt_lookup(&self, s: &str) -> Option<usize> {
        self.option_index
            .iter()
            .find(|(k, _)| k == s)
            .map(|(_, i)| *i)
    }

    /// `_parse_optional`: None = positional; Some(list of (action, option_string, sep, explicit_arg)).
    #[allow(clippy::type_complexity)]
    fn parse_optional(&self, arg: &str) -> Result<Option<Vec<OptTuple>>, Fail> {
        if arg.is_empty() || !arg.starts_with('-') {
            return Ok(None);
        }
        if let Some(i) = self.opt_lookup(arg) {
            return Ok(Some(vec![OptTuple {
                action: Some(i),
                option_string: arg.to_string(),
                sep: None,
                explicit_arg: None,
            }]));
        }
        if arg.chars().count() == 1 {
            return Ok(None);
        }
        if let Some((opt, val)) = arg.split_once('=')
            && let Some(i) = self.opt_lookup(opt)
        {
            return Ok(Some(vec![OptTuple {
                action: Some(i),
                option_string: opt.to_string(),
                sep: Some("=".into()),
                explicit_arg: Some(val.to_string()),
            }]));
        }
        let tuples = self.get_option_tuples(arg);
        if !tuples.is_empty() {
            return Ok(Some(tuples));
        }
        if looks_negative(arg) && !self.has_negative_number_optionals {
            return Ok(None);
        }
        if arg.contains(' ') {
            return Ok(None);
        }
        Ok(Some(vec![OptTuple {
            action: None,
            option_string: arg.to_string(),
            sep: None,
            explicit_arg: None,
        }]))
    }

    fn get_option_tuples(&self, option_string: &str) -> Vec<OptTuple> {
        let mut result = Vec::new();
        let chars: Vec<char> = option_string.chars().collect();
        let (prefix, sep, explicit) = match option_string.split_once('=') {
            Some((p, e)) => (p.to_string(), Some("=".to_string()), Some(e.to_string())),
            None => (option_string.to_string(), None, None),
        };
        if chars[0] == '-' && chars[1] == '-' {
            if self.allow_abbrev {
                for (s, i) in &self.option_index {
                    if s.starts_with(&prefix) {
                        result.push(OptTuple {
                            action: Some(*i),
                            option_string: s.clone(),
                            sep: sep.clone(),
                            explicit_arg: explicit.clone(),
                        });
                    }
                }
            }
        } else {
            let short_prefix: String = chars[..2].iter().collect();
            let short_explicit: String = chars[2..].iter().collect();
            for (s, i) in &self.option_index {
                if *s == short_prefix {
                    result.push(OptTuple {
                        action: Some(*i),
                        option_string: s.clone(),
                        sep: Some(String::new()),
                        explicit_arg: Some(short_explicit.clone()),
                    });
                } else if self.allow_abbrev && s.starts_with(&prefix) {
                    result.push(OptTuple {
                        action: Some(*i),
                        option_string: s.clone(),
                        sep: sep.clone(),
                        explicit_arg: explicit.clone(),
                    });
                }
            }
        }
        result
    }

    fn match_argument(&self, a: &Action, pattern: &[u8]) -> Result<usize, Fail> {
        let g = nargs_pattern(a);
        match re_match(&[g], pattern) {
            Some(counts) => Ok(counts[0]),
            None => {
                let msg = if a.is_zero {
                    "expected 0 arguments".to_string()
                } else {
                    match &a.nargs {
                        Na::Single => "expected one argument".into(),
                        Na::N(Nargs::Optional) => "expected at most one argument".into(),
                        Na::N(Nargs::OneOrMore) => "expected at least one argument".into(),
                        Na::N(Nargs::Exactly(1)) => "expected 1 argument".into(),
                        Na::N(Nargs::Exactly(n)) => format!("expected {n} arguments"),
                        Na::N(Nargs::ZeroOrMore) => "expected * arguments".into(),
                        Na::N(Nargs::Remainder) => "expected ... arguments".into(),
                        Na::N(Nargs::Parser) => "expected A... arguments".into(),
                        Na::N(Nargs::Suppress) => "expected ==SUPPRESS== arguments".into(),
                    }
                };
                Err(arg_err(a, msg))
            }
        }
    }

    fn match_partial(&self, positionals: &[usize], pattern: &[u8]) -> Vec<usize> {
        for i in (1..=positionals.len()).rev() {
            let groups: Vec<Vec<Rep>> = positionals[..i]
                .iter()
                .map(|&j| nargs_pattern(&self.actions[j]))
                .collect();
            if let Some(mut result) = re_match(&groups, pattern) {
                let end: usize = result.iter().sum();
                if end < pattern.len() && pattern[end] == b'O' {
                    while result.last() == Some(&0) {
                        result.pop();
                    }
                }
                return result;
            }
        }
        Vec::new()
    }

    fn get_value(&self, a: &Action, s: &str) -> Result<Value, Fail> {
        let Some(t) = &a.typ else {
            return Ok(Value::Str(s.to_string()));
        };
        match t.call(s) {
            Ok(v) => Ok(v),
            Err(TypeError::ArgumentType(m)) => Err(arg_err(a, m)),
            Err(TypeError::Value) => Err(arg_err(
                a,
                format!("invalid {} value: {}", t.name(), str_repr(s)),
            )),
        }
    }

    fn check_value(&self, a: &Action, v: &Value) -> Result<(), Fail> {
        let Some(choices) = a.choices() else {
            return Ok(());
        };
        if choices.iter().any(|c| c.py_eq(v)) {
            return Ok(());
        }
        let joined = choices
            .iter()
            .map(|c| str_repr(&c.py_str()))
            .collect::<Vec<_>>()
            .join(", ");
        let value = str_repr(&v.py_str());
        if self.suggest_on_error
            && let Value::Str(vs) = v
            && choices.iter().all(|c| matches!(c, Value::Str(_)))
        {
            let names: Vec<String> = choices.iter().map(|c| c.py_str()).collect();
            let refs: Vec<&str> = names.iter().map(|s| s.as_str()).collect();
            if let Some(best) = crate::difflib::get_close_matches(vs, &refs, 1, 0.6).first() {
                return Err(arg_err(
                    a,
                    format!(
                        "invalid choice: {value}, maybe you meant {}? (choose from {joined})",
                        str_repr(best)
                    ),
                ));
            }
        }
        Err(arg_err(
            a,
            format!("invalid choice: {value} (choose from {joined})"),
        ))
    }

    /// `_get_values`: `None` = SUPPRESS.
    fn get_values(&self, a: &Action, strs: &[String]) -> Result<Option<Value>, Fail> {
        let nargs = if a.is_zero { None } else { Some(&a.nargs) };
        if strs.is_empty() && nargs == Some(&Na::N(Nargs::Optional)) {
            let v = if !a.option_strings.is_empty() {
                a.const_.clone()
            } else {
                match &a.default {
                    Def::Val(v) => v.clone(),
                    Def::Suppress => return Ok(None),
                }
            };
            return Ok(Some(match v {
                Value::Str(s) => self.get_value(a, &s)?,
                v => v,
            }));
        }
        if strs.is_empty()
            && nargs == Some(&Na::N(Nargs::ZeroOrMore))
            && a.option_strings.is_empty()
        {
            return Ok(Some(match &a.default {
                Def::Val(Value::None) => Value::List(vec![]),
                Def::Val(v) => v.clone(),
                Def::Suppress => return Ok(None),
            }));
        }
        if strs.len() == 1 && matches!(nargs, Some(Na::Single) | Some(Na::N(Nargs::Optional))) {
            let v = self.get_value(a, &strs[0])?;
            self.check_value(a, &v)?;
            return Ok(Some(v));
        }
        match nargs {
            Some(Na::N(Nargs::Remainder)) => {
                let vals = strs
                    .iter()
                    .map(|s| self.get_value(a, s))
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(Some(Value::List(vals)))
            }
            Some(Na::N(Nargs::Parser)) => {
                let vals = strs
                    .iter()
                    .map(|s| self.get_value(a, s))
                    .collect::<Result<Vec<_>, _>>()?;
                if let Some(first) = vals.first() {
                    self.check_value(a, first)?;
                }
                Ok(Some(Value::List(vals)))
            }
            Some(Na::N(Nargs::Suppress)) => Ok(None),
            _ => {
                let vals = strs
                    .iter()
                    .map(|s| self.get_value(a, s))
                    .collect::<Result<Vec<_>, _>>()?;
                for v in &vals {
                    self.check_value(a, v)?;
                }
                Ok(Some(Value::List(vals)))
            }
        }
    }

    fn call_action(
        &self,
        ai: usize,
        values: Value,
        option_string: Option<&str>,
        ns: &mut Namespace,
        assigned: &mut HashSet<String>,
        ctx: Ctx,
    ) -> Result<(), Fail> {
        let a = &self.actions[ai];
        let dest = a.dest.clone().unwrap_or_default();
        let mut set = |ns: &mut Namespace, v: Value| {
            assigned.insert(dest.clone());
            ns.set(&dest, v);
        };
        let copy_items = |ns: &Namespace| -> Vec<Value> {
            match ns.get(&dest) {
                Some(Value::List(l)) => l.clone(),
                _ => Vec::new(),
            }
        };
        match &a.kind {
            Kind::Store => set(ns, values),
            Kind::StoreConst | Kind::StoreTrue | Kind::StoreFalse => set(ns, a.const_.clone()),
            Kind::Append => {
                let mut items = copy_items(ns);
                items.push(values);
                set(ns, Value::List(items));
            }
            Kind::AppendConst => {
                let mut items = copy_items(ns);
                items.push(a.const_.clone());
                set(ns, Value::List(items));
            }
            Kind::Extend => {
                let mut items = copy_items(ns);
                if let Value::List(l) = values {
                    items.extend(l);
                } else {
                    items.push(values);
                }
                set(ns, Value::List(items));
            }
            Kind::Count => {
                let n = match ns.get(&dest) {
                    Some(Value::Int(i)) => *i,
                    Some(Value::Bool(b)) => *b as i64,
                    _ => 0,
                };
                set(ns, Value::Int(n + 1));
            }
            Kind::BooleanOptional => {
                if let Some(o) = option_string
                    && a.option_strings.iter().any(|s| s == o)
                {
                    set(ns, Value::Bool(!o.starts_with("--no-")));
                }
            }
            Kind::Help => {
                return Err(Fail::Exit(Exit {
                    code: 0,
                    stdout: self.format_help_inner(ctx),
                    stderr: String::new(),
                }));
            }
            Kind::Version(v) => {
                let f = Fmt::new(self, ctx);
                let text = normalize_help(&f.format_text(v, 0));
                return Err(Fail::Exit(Exit {
                    code: 0,
                    stdout: text,
                    stderr: String::new(),
                }));
            }
            Kind::Parsers(sp) => {
                let Value::List(vals) = values else {
                    return Ok(());
                };
                let name = vals.first().map(|v| v.py_str()).unwrap_or_default();
                let rest: Vec<String> = vals[1..].iter().map(|v| v.py_str()).collect();
                if a.dest.is_some() {
                    set(ns, Value::Str(name.clone()));
                }
                let Some(sub) = sp.lookup(&name) else {
                    let choices = sp
                        .names
                        .iter()
                        .map(|(n, _)| n.as_str())
                        .collect::<Vec<_>>()
                        .join(", ");
                    return Err(arg_err(
                        a,
                        format!("unknown parser {} (choices: {choices})", str_repr(&name)),
                    ));
                };
                let sub = sub.resolved();
                let (subns, extras) = sub.parse_known_inner(&rest, ctx).map_err(Fail::Exit)?;
                for (k, v) in subns.items {
                    assigned.insert(k.clone());
                    ns.set(&k, v);
                }
                if !extras.is_empty() {
                    let mut u = match ns.get(UNRECOGNIZED) {
                        Some(Value::List(l)) => l.clone(),
                        _ => Vec::new(),
                    };
                    u.extend(extras.into_iter().map(Value::Str));
                    ns.set(UNRECOGNIZED, Value::List(u));
                }
            }
        }
        Ok(())
    }

    fn parse_known_core(
        &self,
        args: &[String],
        ns: &mut Namespace,
        ctx: Ctx,
    ) -> Result<Vec<String>, Fail> {
        // classify
        let mut option_indices: Vec<Option<Vec<OptTuple>>> = vec![None; args.len()];
        let mut pattern: Vec<u8> = Vec::with_capacity(args.len());
        let mut i = 0;
        while i < args.len() {
            if args[i] == "--" {
                pattern.push(b'-');
                pattern.extend(std::iter::repeat_n(b'A', args.len() - i - 1));
                break;
            }
            match self.parse_optional(&args[i])? {
                None => pattern.push(b'A'),
                Some(t) => {
                    option_indices[i] = Some(t);
                    pattern.push(b'O');
                }
            }
            i += 1;
        }
        let mut seen: HashSet<usize> = HashSet::new();
        let mut assigned: HashSet<String> = HashSet::new();
        let mut extras: Vec<String> = Vec::new();
        let mut positionals: Vec<usize> = (0..self.actions.len())
            .filter(|&j| self.actions[j].option_strings.is_empty())
            .collect();

        let max_option_index: isize = option_indices
            .iter()
            .rposition(|o| o.is_some())
            .map(|x| x as isize)
            .unwrap_or(-1);
        let mut start: usize = 0;

        macro_rules! take_action {
            ($ai:expr, $strs:expr, $opt:expr) => {{
                let ai: usize = $ai;
                seen.insert(ai);
                let vals = self.get_values(&self.actions[ai], $strs)?;
                if let Some(v) = vals {
                    self.call_action(ai, v, $opt, ns, &mut assigned, ctx)?;
                }
            }};
        }

        let consume_positionals = |start_index: usize,
                                   positionals: &mut Vec<usize>,
                                   seen: &mut HashSet<usize>,
                                   ns: &mut Namespace,
                                   assigned: &mut HashSet<String>|
         -> Result<usize, Fail> {
            let counts =
                self.match_partial(positionals, &pattern[start_index.min(pattern.len())..]);
            let mut idx = start_index;
            for (k, &count) in counts.iter().enumerate() {
                let ai = positionals[k];
                let a = &self.actions[ai];
                let mut strs: Vec<String> = args[idx..idx + count].to_vec();
                if a.nargs == Na::N(Nargs::Parser) && !a.is_zero {
                    if pattern.get(idx) == Some(&b'-')
                        && let Some(p) = strs.iter().position(|s| s == "--")
                    {
                        strs.remove(p);
                    }
                } else if (a.nargs != Na::N(Nargs::Remainder) || a.is_zero)
                    && pattern[idx..idx + count].contains(&b'-')
                    && let Some(p) = strs.iter().position(|s| s == "--")
                {
                    strs.remove(p);
                }
                idx += count;
                seen.insert(ai);
                let vals = self.get_values(a, &strs)?;
                if let Some(v) = vals {
                    self.call_action(ai, v, None, ns, assigned, ctx)?;
                }
            }
            positionals.drain(..counts.len());
            Ok(idx)
        };

        while (start as isize) <= max_option_index {
            let mut next = start;
            while (next as isize) <= max_option_index {
                if option_indices[next].is_some() {
                    break;
                }
                next += 1;
            }
            if start != next {
                let end =
                    consume_positionals(start, &mut positionals, &mut seen, ns, &mut assigned)?;
                if end > start {
                    start = end;
                    continue;
                } else {
                    start = end;
                }
            }
            if option_indices.get(start).is_none_or(|o| o.is_none()) {
                extras.extend(args[start..next].iter().cloned());
                start = next;
            }
            // consume_optional(start)
            let Some(tuples) = option_indices[start].clone() else {
                break;
            };
            if tuples.len() > 1 {
                let options = tuples
                    .iter()
                    .map(|t| t.option_string.as_str())
                    .collect::<Vec<_>>()
                    .join(", ");
                return Err(Fail::Arg(
                    None,
                    format!("ambiguous option: {} could match {}", args[start], options),
                ));
            }
            let OptTuple {
                action,
                option_string,
                sep,
                explicit_arg,
            } = tuples[0].clone();
            let mut action = action;
            let mut option_string = option_string;
            let mut sep = sep;
            let mut explicit_arg = explicit_arg;
            let mut action_tuples: Vec<(usize, Vec<String>, String)> = Vec::new();
            let stop;
            loop {
                let Some(ai) = action else {
                    extras.push(args[start].clone());
                    stop = start + 1;
                    break;
                };
                let a = &self.actions[ai];
                if let Some(exp) = explicit_arg.clone() {
                    let arg_count = self.match_argument(a, b"A")?;
                    let second = option_string.chars().nth(1);
                    if arg_count == 0 && second != Some('-') && !exp.is_empty() {
                        if sep.as_deref().is_some_and(|s| !s.is_empty()) || exp.starts_with('-') {
                            return Err(arg_err(
                                a,
                                format!("ignored explicit argument {}", str_repr(&exp)),
                            ));
                        }
                        action_tuples.push((ai, vec![], option_string.clone()));
                        let ch = option_string.chars().next().unwrap_or('-');
                        let mut ec = exp.chars();
                        let first = ec.next().unwrap_or('-');
                        let rest: String = ec.collect();
                        option_string = format!("{ch}{first}");
                        if let Some(ni) = self.opt_lookup(&option_string) {
                            action = Some(ni);
                            if rest.is_empty() {
                                sep = None;
                                explicit_arg = None;
                            } else if let Some(r) = rest.strip_prefix('=') {
                                sep = Some("=".into());
                                explicit_arg = Some(r.to_string());
                            } else {
                                sep = Some(String::new());
                                explicit_arg = Some(rest);
                            }
                        } else {
                            extras.push(format!("{ch}{exp}"));
                            stop = start + 1;
                            break;
                        }
                    } else if arg_count == 1 {
                        stop = start + 1;
                        action_tuples.push((ai, vec![exp], option_string.clone()));
                        break;
                    } else {
                        return Err(arg_err(
                            a,
                            format!("ignored explicit argument {}", str_repr(&exp)),
                        ));
                    }
                } else {
                    let s = start + 1;
                    let arg_count = self.match_argument(a, &pattern[s.min(pattern.len())..])?;
                    stop = s + arg_count;
                    action_tuples.push((ai, args[s..stop].to_vec(), option_string.clone()));
                    break;
                }
            }
            for (ai, strs, os) in action_tuples {
                take_action!(ai, &strs, Some(os.as_str()));
            }
            start = stop;
        }
        let stop_index =
            consume_positionals(start, &mut positionals, &mut seen, ns, &mut assigned)?;
        if stop_index < args.len() {
            extras.extend(args[stop_index..].iter().cloned());
        }

        let mut required = Vec::new();
        for (ai, a) in self.actions.iter().enumerate() {
            if seen.contains(&ai) {
                continue;
            }
            if a.required {
                required.push(action_name(a).unwrap_or_else(|| "None".into()));
            } else if let (Def::Val(Value::Str(d)), Some(dest)) = (&a.default, &a.dest)
                && !assigned.contains(dest)
                && ns.get(dest) == Some(&Value::Str(d.clone()))
            {
                let v = self.get_value(a, d)?;
                assigned.insert(dest.clone());
                ns.set(dest, v);
            }
        }
        if !required.is_empty() {
            return Err(Fail::Arg(
                None,
                format!(
                    "the following arguments are required: {}",
                    required.join(", ")
                ),
            ));
        }
        Ok(extras)
    }
}

#[derive(Clone, Debug)]
struct OptTuple {
    action: Option<usize>,
    option_string: String,
    sep: Option<String>,
    explicit_arg: Option<String>,
}

// ===================================================================== nargs patterns

#[derive(Clone, Copy, Debug)]
enum Cls {
    A,
    Dash,
    AO,
    ADash,
    DashAO,
    Any,
}

impl Cls {
    fn has(self, c: u8) -> bool {
        match self {
            Cls::A => c == b'A',
            Cls::Dash => c == b'-',
            Cls::AO => c == b'A' || c == b'O',
            Cls::ADash => c == b'A' || c == b'-',
            Cls::DashAO | Cls::Any => true,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Rep {
    cls: Cls,
    min: usize,
    max: usize,
}

const INF: usize = usize::MAX;

fn rep(cls: Cls, min: usize, max: usize) -> Rep {
    Rep { cls, min, max }
}

fn nargs_pattern(a: &Action) -> Vec<Rep> {
    let opt = !a.option_strings.is_empty();
    use Cls::*;
    if a.is_zero {
        return vec![];
    }
    match (&a.nargs, opt) {
        (Na::Single, true) => vec![rep(A, 1, 1)],
        (Na::Single, false) => vec![rep(Dash, 0, INF), rep(A, 1, 1), rep(Dash, 0, INF)],
        (Na::N(Nargs::Optional), true) => vec![rep(A, 0, 1)],
        (Na::N(Nargs::Optional), false) => vec![rep(Dash, 0, INF), rep(A, 0, 1), rep(Dash, 0, INF)],
        (Na::N(Nargs::ZeroOrMore), true) => vec![rep(A, 0, INF)],
        (Na::N(Nargs::ZeroOrMore), false) => vec![rep(Dash, 0, INF), rep(ADash, 0, INF)],
        (Na::N(Nargs::OneOrMore), true) => vec![rep(A, 1, INF)],
        (Na::N(Nargs::OneOrMore), false) => {
            vec![rep(Dash, 0, INF), rep(A, 1, 1), rep(ADash, 0, INF)]
        }
        (Na::N(Nargs::Remainder), true) => vec![rep(AO, 0, INF)],
        (Na::N(Nargs::Remainder), false) => vec![rep(Any, 0, INF)],
        (Na::N(Nargs::Parser), true) => vec![rep(A, 1, 1), rep(AO, 0, INF)],
        (Na::N(Nargs::Parser), false) => vec![rep(Dash, 0, INF), rep(A, 1, 1), rep(DashAO, 0, INF)],
        (Na::N(Nargs::Suppress), true) => vec![],
        (Na::N(Nargs::Suppress), false) => vec![rep(Dash, 0, INF)],
        (Na::N(Nargs::Exactly(n)), true) => vec![rep(AO, *n, *n)],
        (Na::N(Nargs::Exactly(n)), false) => {
            let mut v = Vec::new();
            for _ in 0..*n {
                v.push(rep(Dash, 0, INF));
                v.push(rep(A, 1, 1));
            }
            v.push(rep(Dash, 0, INF));
            v
        }
    }
}

/// Backtracking `re.match` of concatenated capture groups; returns each group's length.
fn re_match(groups: &[Vec<Rep>], input: &[u8]) -> Option<Vec<usize>> {
    let mut flat: Vec<(Rep, usize)> = Vec::new();
    for (gi, g) in groups.iter().enumerate() {
        for r in g {
            flat.push((*r, gi));
        }
    }
    let mut counts = Vec::new();
    if step(&flat, input, 0, &mut counts) {
        let mut out = vec![0usize; groups.len()];
        for (k, (_, gi)) in flat.iter().enumerate() {
            out[*gi] += counts[k];
        }
        Some(out)
    } else {
        None
    }
}

fn step(flat: &[(Rep, usize)], input: &[u8], pos: usize, counts: &mut Vec<usize>) -> bool {
    let Some(((r, _), rest)) = flat.split_first() else {
        return true;
    };
    let mut k = 0;
    while k < r.max && pos + k < input.len() && r.cls.has(input[pos + k]) {
        k += 1;
    }
    if k < r.min {
        return false;
    }
    let mut take = k;
    loop {
        counts.push(take);
        if step(rest, input, pos + take, counts) {
            return true;
        }
        counts.pop();
        if take == r.min {
            return false;
        }
        take -= 1;
    }
}

// ===================================================================== formatter

#[derive(Clone, Copy)]
struct Theme {
    usage: &'static str,
    prog: &'static str,
    prog_extra: &'static str,
    heading: &'static str,
    summary_long_option: &'static str,
    summary_short_option: &'static str,
    summary_label: &'static str,
    summary_action: &'static str,
    long_option: &'static str,
    short_option: &'static str,
    label: &'static str,
    action: &'static str,
    reset: &'static str,
}

const COLOR_THEME: Theme = Theme {
    usage: "\x1b[1;34m",
    prog: "\x1b[1;35m",
    prog_extra: "\x1b[35m",
    heading: "\x1b[1;34m",
    summary_long_option: "\x1b[36m",
    summary_short_option: "\x1b[32m",
    summary_label: "\x1b[33m",
    summary_action: "\x1b[32m",
    long_option: "\x1b[1;36m",
    short_option: "\x1b[1;32m",
    label: "\x1b[1;33m",
    action: "\x1b[1;32m",
    reset: "\x1b[0m",
};

const NO_THEME: Theme = Theme {
    usage: "",
    prog: "",
    prog_extra: "",
    heading: "",
    summary_long_option: "",
    summary_short_option: "",
    summary_label: "",
    summary_action: "",
    long_option: "",
    short_option: "",
    label: "",
    action: "",
    reset: "",
};

/// `format_help`'s final cleanup: collapse 3+ newlines, strip, one trailing newline.
fn normalize_help(s: &str) -> String {
    if s.is_empty() {
        return String::new();
    }
    let mut out = String::new();
    let mut run = 0;
    for c in s.chars() {
        if c == '\n' {
            run += 1;
            continue;
        }
        if run > 0 {
            for _ in 0..(if run >= 3 { 2 } else { run }) {
                out.push('\n');
            }
            run = 0;
        }
        out.push(c);
    }
    if run > 0 {
        for _ in 0..(if run >= 3 { 2 } else { run }) {
            out.push('\n');
        }
    }
    let t = out.trim_matches('\n');
    format!("{t}\n")
}

/// Remove the ANSI codes `_colorize.decolor` knows (all are `ESC [ ... m`).
fn decolor(s: &str) -> String {
    let mut out = String::new();
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c == '\x1b' && it.peek() == Some(&'[') {
            let mut buf = String::from("\x1b[");
            it.next();
            let mut ok = false;
            while let Some(&d) = it.peek() {
                buf.push(d);
                it.next();
                if d == 'm' {
                    ok = true;
                    break;
                }
                if !(d.is_ascii_digit() || d == ';') {
                    break;
                }
            }
            if !ok {
                out.push_str(&buf);
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// ASCII `\s+` -> ' ' then `str.strip()`.
fn collapse_ws(s: &str) -> String {
    let mut out = String::new();
    let mut in_ws = false;
    for c in s.chars() {
        if matches!(c, ' ' | '\t' | '\n' | '\r' | '\x0b' | '\x0c') {
            if !in_ws {
                out.push(' ');
            }
            in_ws = true;
        } else {
            out.push(c);
            in_ws = false;
        }
    }
    out.trim_matches(textwrap::is_py_space).to_string()
}

/// Python `str.splitlines(keepends)`.
pub fn splitlines(s: &str, keepends: bool) -> Vec<String> {
    let mut out = Vec::new();
    let c: Vec<char> = s.chars().collect();
    let mut start = 0;
    let mut i = 0;
    while i < c.len() {
        let ch = c[i];
        let is_break = matches!(
            ch,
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
        if is_break {
            let mut end = i + 1;
            if ch == '\r' && c.get(i + 1) == Some(&'\n') {
                end = i + 2;
            }
            let line_end = if keepends { end } else { i };
            out.push(c[start..line_end].iter().collect());
            start = end;
            i = end;
        } else {
            i += 1;
        }
    }
    if start < c.len() {
        out.push(c[start..].iter().collect());
    }
    out
}

struct Fmt<'a> {
    p: &'a ArgumentParser,
    width: usize,
    max_help_position: usize,
    action_max_length: usize,
    t: Theme,
    color: bool,
}

impl<'a> Fmt<'a> {
    fn new(p: &'a ArgumentParser, ctx: Ctx) -> Self {
        let width = ctx.columns as i64 - 2;
        let mhp = 24i64.min((width - 20).max(4));
        let color = p.color && ctx.colorize;
        Fmt {
            p,
            width: width.max(0) as usize,
            max_help_position: mhp.max(0) as usize,
            action_max_length: 0,
            t: if color { COLOR_THEME } else { NO_THEME },
            color,
        }
    }

    fn decolor(&self, s: &str) -> String {
        if self.color {
            decolor(s)
        } else {
            s.to_string()
        }
    }

    fn metavar(&self, a: &Action, default: &str) -> Metavar {
        if let Some(m) = &a.metavar {
            m.clone()
        } else if let Some(c) = a.choices() {
            Metavar::One(format!(
                "{{{}}}",
                c.iter().map(|v| v.py_str()).collect::<Vec<_>>().join(",")
            ))
        } else {
            Metavar::One(default.to_string())
        }
    }

    fn mv(m: &Metavar, n: usize) -> Vec<String> {
        match m {
            Metavar::One(s) => vec![s.clone(); n],
            Metavar::Tuple(t) => t.clone(),
        }
    }

    fn format_args(&self, a: &Action, default: &str) -> String {
        let m = self.metavar(a, default);
        if a.is_zero {
            return String::new();
        }
        let get = |n: usize| Self::mv(&m, n);
        let at = |v: &Vec<String>, i: usize| v.get(i).cloned().unwrap_or_default();
        match &a.nargs {
            Na::Single => at(&get(1), 0),
            Na::N(Nargs::Optional) => format!("[{}]", at(&get(1), 0)),
            Na::N(Nargs::ZeroOrMore) => {
                let v = get(1);
                if v.len() == 2 {
                    format!("[{} [{} ...]]", v[0], v[1])
                } else {
                    format!("[{} ...]", at(&v, 0))
                }
            }
            Na::N(Nargs::OneOrMore) => {
                let v = get(2);
                format!("{} [{} ...]", at(&v, 0), at(&v, 1))
            }
            Na::N(Nargs::Remainder) => "...".into(),
            Na::N(Nargs::Parser) => format!("{} ...", at(&get(1), 0)),
            Na::N(Nargs::Suppress) => String::new(),
            Na::N(Nargs::Exactly(n)) => get(*n).join(" "),
        }
    }

    fn default_metavar_optional(&self, a: &Action) -> String {
        a.dest
            .clone()
            .unwrap_or_else(|| "==SUPPRESS==".into())
            .to_uppercase()
    }

    fn default_metavar_positional(&self, a: &Action) -> String {
        a.dest.clone().unwrap_or_else(|| "==SUPPRESS==".into())
    }

    fn invocation(&self, a: &Action) -> String {
        let t = &self.t;
        if a.option_strings.is_empty() {
            let d = self.default_metavar_positional(a);
            let m = self.metavar(a, &d);
            return format!("{}{}{}", t.action, Self::mv(&m, 1).join(" "), t.reset);
        }
        let colored: Vec<String> = a
            .option_strings
            .iter()
            .map(|s| {
                if s.chars().count() > 2 {
                    format!("{}{}{}", t.long_option, s, t.reset)
                } else {
                    format!("{}{}{}", t.short_option, s, t.reset)
                }
            })
            .collect();
        if a.is_zero {
            colored.join(", ")
        } else {
            let d = self.default_metavar_optional(a);
            format!(
                "{} {}{}{}",
                colored.join(", "),
                t.label,
                self.format_args(a, &d),
                t.reset
            )
        }
    }

    fn usage_parts(&self, actions: &[&Action]) -> (Vec<String>, usize) {
        let t = &self.t;
        let actions: Vec<&&Action> = actions
            .iter()
            .filter(|a| a.help != Help::Suppress)
            .collect();
        let mut parts = Vec::new();
        for a in actions.iter().filter(|a| !a.option_strings.is_empty()) {
            let os = &a.option_strings[0];
            let color = if os.chars().count() > 2 {
                t.summary_long_option
            } else {
                t.summary_short_option
            };
            let mut part = if a.is_zero {
                let u = if matches!(a.kind, Kind::BooleanOptional) {
                    a.option_strings.join(" | ")
                } else {
                    os.clone()
                };
                format!("{color}{u}{}", t.reset)
            } else {
                let d = self.default_metavar_optional(a);
                format!(
                    "{color}{os} {}{}{}",
                    t.summary_label,
                    self.format_args(a, &d),
                    t.reset
                )
            };
            if !a.required {
                part = format!("[{part}]");
            }
            parts.push(part);
        }
        let pos_start = parts.len();
        for a in actions.iter().filter(|a| a.option_strings.is_empty()) {
            let d = self.default_metavar_positional(a);
            let part = self.format_args(a, &d);
            parts.push(format!("{}{}{}", t.summary_action, part, t.reset));
        }
        (parts, pos_start)
    }

    /// `_format_usage` (returns "usage: ...\n\n").
    fn format_usage_block(
        &self,
        usage: Option<&str>,
        actions: &[&Action],
        prefix: Option<&str>,
    ) -> String {
        let t = &self.t;
        let prefix = prefix.unwrap_or("usage: ");
        let prog_name = &self.p.prog;
        let usage = if let Some(u) = usage {
            let prog_colored = format!("{}{}{}{}", t.prog, prog_name, t.reset, t.prog_extra);
            let mut params = PercentParams::new();
            params.insert("prog", PVal::Str(prog_colored));
            format!(
                "{}{}{}",
                t.prog_extra,
                percent_format(u, &params).unwrap_or_else(|| u.to_string()),
                t.reset
            )
        } else if actions.is_empty() {
            format!("{}{}{}", t.prog, prog_name, t.reset)
        } else {
            let prog = prog_name.clone();
            let (parts, pos_start) = self.usage_parts(actions);
            let mut all = vec![prog.clone()];
            all.extend(parts.iter().filter(|p| !p.is_empty()).cloned());
            let mut usage = all.join(" ");
            let text_width = self.width as i64;
            let plen = prefix.chars().count() as i64;
            if plen + self.decolor(&usage).chars().count() as i64 > text_width {
                let opt_parts = &parts[..pos_start];
                let pos_parts = &parts[pos_start..];
                let get_lines =
                    |parts: &[String], indent: &str, prefix: Option<&str>| -> Vec<String> {
                        let mut lines: Vec<String> = Vec::new();
                        let mut line: Vec<String> = Vec::new();
                        let indent_length = indent.chars().count() as i64;
                        let mut line_len = match prefix {
                            Some(p) => p.chars().count() as i64 - 1,
                            None => indent_length - 1,
                        };
                        for part in parts {
                            let part_len = self.decolor(part).chars().count() as i64;
                            if line_len + 1 + part_len > text_width && !line.is_empty() {
                                lines.push(format!("{indent}{}", line.join(" ")));
                                line.clear();
                                line_len = indent_length - 1;
                            }
                            line.push(part.clone());
                            line_len += part_len + 1;
                        }
                        if !line.is_empty() {
                            lines.push(format!("{indent}{}", line.join(" ")));
                        }
                        if prefix.is_some()
                            && let Some(first) = lines.first_mut()
                        {
                            *first = first.chars().skip(indent_length as usize).collect();
                        }
                        lines
                    };
                let prog_len = self.decolor(&prog).chars().count() as i64;
                let lines: Vec<String> = if (plen + prog_len) as f64 <= 0.75 * text_width as f64 {
                    let indent = " ".repeat((plen + prog_len + 1) as usize);
                    let mut with_prog = vec![prog.clone()];
                    if !opt_parts.is_empty() {
                        with_prog.extend(opt_parts.iter().cloned());
                        let mut l = get_lines(&with_prog, &indent, Some(prefix));
                        l.extend(get_lines(pos_parts, &indent, None));
                        l
                    } else if !pos_parts.is_empty() {
                        with_prog.extend(pos_parts.iter().cloned());
                        get_lines(&with_prog, &indent, Some(prefix))
                    } else {
                        vec![prog.clone()]
                    }
                } else {
                    let indent = " ".repeat(plen as usize);
                    let all: Vec<String> = parts.clone();
                    let mut l = get_lines(&all, &indent, None);
                    if l.len() > 1 {
                        l = get_lines(opt_parts, &indent, None);
                        l.extend(get_lines(pos_parts, &indent, None));
                    }
                    let mut v = vec![prog.clone()];
                    v.extend(l);
                    v
                };
                usage = lines.join("\n");
            }
            let rest = usage
                .strip_prefix(prog.as_str())
                .unwrap_or(&usage)
                .to_string();
            format!("{}{}{}{}", t.prog, prog, t.reset, rest)
        };
        format!("{}{}{}{}\n\n", t.usage, prefix, t.reset, usage)
    }

    fn fill_text(&self, text: &str, width: usize, indent: &str) -> String {
        match self.p.formatter {
            FormatterClass::RawDescription | FormatterClass::RawText => splitlines(text, true)
                .into_iter()
                .map(|l| format!("{indent}{l}"))
                .collect(),
            _ => textwrap::fill_indent(&collapse_ws(text), width, indent, indent),
        }
    }

    fn split_lines(&self, text: &str, width: usize) -> Vec<String> {
        match self.p.formatter {
            FormatterClass::RawText => splitlines(text, false),
            _ => textwrap::wrap(&collapse_ws(text), width),
        }
    }

    fn format_text(&self, text: &str, indent: usize) -> String {
        let mut text = text.to_string();
        if text.contains("%(prog)") {
            let mut params = PercentParams::new();
            params.insert("prog", PVal::Str(self.p.prog.clone()));
            text = percent_format(&text, &params).unwrap_or(text);
        }
        let text_width = (self.width as i64 - indent as i64).max(11) as usize;
        format!(
            "{}\n\n",
            self.fill_text(&text, text_width, &" ".repeat(indent))
        )
    }

    fn help_string(&self, a: &Action) -> Option<String> {
        let h = a.help_text().map(String::from);
        if self.p.formatter != FormatterClass::ArgumentDefaults {
            return h;
        }
        let mut h = h.unwrap_or_default();
        if !h.contains("%(default)") && a.default != Def::Suppress && !a.required {
            let defaulting =
                matches!(a.nargs, Na::N(Nargs::Optional | Nargs::ZeroOrMore)) && !a.is_zero;
            if !a.option_strings.is_empty() || defaulting {
                h.push_str(" (default: %(default)s)");
            }
        }
        Some(h)
    }

    fn expand_help(&self, a: &Action) -> String {
        let Some(h) = self.help_string(a) else {
            return String::new();
        };
        if !h.contains('%') {
            return h;
        }
        let mut params = PercentParams::new();
        params.insert(
            "option_strings",
            PVal::Raw(format!(
                "[{}]",
                a.option_strings
                    .iter()
                    .map(|s| str_repr(s))
                    .collect::<Vec<_>>()
                    .join(", ")
            )),
        );
        if let Some(d) = &a.dest {
            params.insert("dest", PVal::Str(d.clone()));
        }
        params.insert("nargs", PVal::Raw(a.nargs_repr()));
        params.insert("const", PVal::Val(a.const_.clone()));
        if let Def::Val(v) = &a.default {
            params.insert("default", PVal::Val(v.clone()));
        }
        params.insert(
            "type",
            match &a.typ {
                Some(t) => PVal::Str(t.name().to_string()),
                None => PVal::Raw("None".into()),
            },
        );
        params.insert(
            "choices",
            match a.choices() {
                Some(c) => PVal::Str(c.iter().map(|v| v.py_str()).collect::<Vec<_>>().join(", ")),
                None => PVal::Raw("None".into()),
            },
        );
        params.insert("required", PVal::Val(Value::Bool(a.required)));
        params.insert(
            "help",
            PVal::Val(a.help_text().map(Value::from).unwrap_or(Value::None)),
        );
        params.insert(
            "metavar",
            match &a.metavar {
                Some(Metavar::One(s)) => PVal::Str(s.clone()),
                Some(Metavar::Tuple(t)) => PVal::Raw(format!(
                    "({})",
                    t.iter().map(|s| str_repr(s)).collect::<Vec<_>>().join(", ")
                )),
                None => PVal::Raw("None".into()),
            },
        );
        params.insert("deprecated", PVal::Val(Value::Bool(false)));
        params.insert("prog", PVal::Str(self.p.prog.clone()));
        percent_format(&h, &params).unwrap_or(h)
    }

    fn format_action(&self, a: &Action, indent: usize) -> String {
        let help_position = (self.action_max_length + 2).min(self.max_help_position);
        let help_width = (self.width as i64 - help_position as i64).max(11) as usize;
        let action_width = help_position as i64 - indent as i64 - 2;
        let header = self.invocation(a);
        let header_plain = self.decolor(&header);
        let pad = " ".repeat(indent);
        let has_help = a.help_text().is_some_and(|h| !h.is_empty());
        let help_raw = a.help_text().unwrap_or_default();
        let mut indent_first = 0usize;
        let action_header = if !has_help {
            format!("{pad}{header}\n")
        } else if header_plain.chars().count() as i64 <= action_width {
            let plen = header_plain.chars().count();
            let padded = format!(
                "{pad}{header_plain}{}  ",
                " ".repeat((action_width as usize).saturating_sub(plen))
            );
            padded.replacen(&header_plain, &header, 1)
        } else {
            indent_first = help_position;
            format!("{pad}{header}\n")
        };
        let mut parts = vec![action_header.clone()];
        if has_help && !help_raw.trim_matches(textwrap::is_py_space).is_empty() {
            let help_text = self.expand_help(a);
            if !help_text.is_empty() {
                let lines = self.split_lines(&help_text, help_width);
                if let Some(first) = lines.first() {
                    parts.push(format!("{}{}\n", " ".repeat(indent_first), first));
                    for l in &lines[1..] {
                        parts.push(format!("{}{}\n", " ".repeat(help_position), l));
                    }
                }
            }
        } else if !action_header.ends_with('\n') {
            parts.push("\n".into());
        }
        if let Kind::Parsers(sp) = &a.kind {
            for s in &sp.choices_actions {
                parts.push(self.format_action(s, indent + 2));
            }
        }
        parts.concat()
    }
}

// ===================================================================== %-formatting

#[derive(Clone, Debug)]
enum PVal {
    Str(String),
    Raw(String),
    Val(Value),
}

struct PercentParams(Vec<(&'static str, PVal)>);

impl PercentParams {
    fn new() -> Self {
        PercentParams(Vec::new())
    }
    fn insert(&mut self, k: &'static str, v: PVal) {
        self.0.push((k, v));
    }
    fn get(&self, k: &str) -> Option<&PVal> {
        self.0.iter().find(|(kk, _)| *kk == k).map(|(_, v)| v)
    }
}

/// Python `text % dict` for `%(key)[flags][width][.prec]conv` and `%%`.
/// Returns None on a formatting error (Python would raise).
fn percent_format(text: &str, params: &PercentParams) -> Option<String> {
    let c: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < c.len() {
        if c[i] != '%' {
            out.push(c[i]);
            i += 1;
            continue;
        }
        i += 1;
        if c.get(i) == Some(&'%') {
            out.push('%');
            i += 1;
            continue;
        }
        if c.get(i) != Some(&'(') {
            return None;
        }
        let close = c[i..].iter().position(|&x| x == ')')? + i;
        let key: String = c[i + 1..close].iter().collect();
        i = close + 1;
        let fs = i;
        while i < c.len() && "-+ #0".contains(c[i]) {
            i += 1;
        }
        while i < c.len() && c[i].is_ascii_digit() {
            i += 1;
        }
        if i < c.len() && c[i] == '.' {
            i += 1;
            while i < c.len() && c[i].is_ascii_digit() {
                i += 1;
            }
        }
        let flags: String = c[fs..i].iter().collect();
        let conv = *c.get(i)?;
        i += 1;
        let v = params.get(&key)?;
        let s = match (conv, v) {
            ('s', PVal::Str(s)) | ('s', PVal::Raw(s)) => s.clone(),
            ('s', PVal::Val(v)) => v.py_str(),
            ('r', PVal::Str(s)) => str_repr(s),
            ('r', PVal::Raw(s)) => s.clone(),
            ('r', PVal::Val(v)) => v.py_repr(),
            ('d' | 'i', PVal::Val(Value::Int(n))) => n.to_string(),
            ('d' | 'i', PVal::Val(Value::Bool(b))) => (*b as i64).to_string(),
            ('d' | 'i', PVal::Val(Value::Float(f))) => format!("{}", f.trunc() as i64),
            ('f' | 'e' | 'g' | 'F' | 'E' | 'G', PVal::Val(Value::Float(f))) => {
                let spec = format!("{}{}", flags, conv);
                return_fmt(&spec, *f)?
            }
            ('f' | 'e' | 'g' | 'F' | 'E' | 'G', PVal::Val(Value::Int(n))) => {
                let spec = format!("{}{}", flags, conv);
                return_fmt(&spec, *n as f64)?
            }
            _ => return None,
        };
        if matches!(conv, 'f' | 'e' | 'g' | 'F' | 'E' | 'G') {
            out.push_str(&s);
        } else {
            out.push_str(&apply_width(&flags, &s));
        }
    }
    Some(out)
}

fn return_fmt(spec: &str, f: f64) -> Option<String> {
    // %-style: flags '-' means left-align; translate to a format spec
    let left = spec.starts_with('-');
    let spec = spec.trim_start_matches('-');
    let spec = if spec.chars().next().is_some_and(|c| c.is_ascii_digit())
        && !spec.starts_with('0')
        && left
    {
        format!("<{spec}")
    } else {
        spec.to_string()
    };
    crate::fmt::try_format(&spec, f).ok()
}

fn apply_width(flags: &str, s: &str) -> String {
    let left = flags.contains('-');
    let w: String = flags
        .chars()
        .skip_while(|c| "-+ #0".contains(*c))
        .take_while(|c| c.is_ascii_digit())
        .collect();
    let prec: Option<usize> = flags.split_once('.').and_then(|(_, p)| p.parse().ok());
    let s: String = match prec {
        Some(p) => s.chars().take(p).collect(),
        None => s.to_string(),
    };
    let width: usize = w.parse().unwrap_or(0);
    let n = s.chars().count();
    if n >= width {
        return s;
    }
    if left {
        format!("{s}{}", " ".repeat(width - n))
    } else {
        format!("{}{s}", " ".repeat(width - n))
    }
}
