//! The Rust port of the stdlib-only GLP file tools in
//! `weightless/tools/captain-vector/captain_vector.py`: the GGUF reader, `glp_alphas`,
//! `validate_gguf`, `inspect_gguf`/`format_inspect`, `export_safetensors` and
//! `audit_gguf`/`format_audit`. The CLI entry (`weightless validate|inspect|export|audit|bake`)
//! is in [`cli`].

#![forbid(unsafe_code)]

pub mod cli;
pub mod obj;
pub mod pysort;

use indexmap::IndexMap;
use num_traits::{One, Signed, ToPrimitive, Zero};
use obj::{BigInt, Obj, PyErr, R, dict_set, fmax, fmin, frame, fsum, py_eq, s};
use pycompat::traceback::{Kind, Site};

/// A Python int.
fn int(x: impl Into<BigInt>) -> Obj {
    Obj::Int(x.into())
}
use serde_json::Value;
use sha2::{Digest, Sha256};

// ---------------------------------------------------------------------------
// GGUF reader (`_read_gguf`)
// ---------------------------------------------------------------------------

/// One tensor: name, shape, GGML dtype and payload (empty for undecoded dtypes).
pub(crate) struct Tensor<'a> {
    pub name: String,
    pub dims: Vec<u64>,
    pub dtype: u32,
    pub raw: &'a [u8],
}

/// A parsed GGUF file, with the layout audit needs.
pub(crate) struct Gguf<'a> {
    pub meta: IndexMap<String, Obj>,
    pub tensors: Vec<Tensor<'a>>,
    pub size: usize,
    pub data_base: u128,
    pub spans: Vec<(u128, u128, String)>,
}

const KV_SIZES: [(u32, u128); 11] = [
    (0, 1),
    (1, 1),
    (2, 2),
    (3, 2),
    (4, 4),
    (5, 4),
    (6, 4),
    (7, 1),
    (10, 8),
    (11, 8),
    (12, 8),
];

/// Python's `open(path, "rb").read()`.
pub(crate) fn read_file(path: &str) -> R<Vec<u8>> {
    if path.contains('\0') {
        return Err(PyErr::value("embedded null byte"));
    }
    std::fs::read(path).map_err(|e| obj::os_error(&e, path))
}

static STDIN_CLOSED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn not_path(p: &Obj) -> PyErr {
    PyErr::type_(format!(
        "expected str, bytes or os.PathLike object, not {}",
        p.type_name()
    ))
}

fn bad_fd() -> PyErr {
    PyErr::new("OSError", "[Errno 9] Bad file descriptor")
}

/// `open(path, "rb").read()` for what `open` accepts: a str path or a file
/// descriptor (which the file object closes afterwards).
pub(crate) fn read_path(path: &Obj) -> R<Vec<u8>> {
    let fd = match path {
        Obj::Str(p) => return read_file(p),
        Obj::Int(i) => i.clone(),
        Obj::Bool(b) => BigInt::from(u8::from(*b)),
        _ => return Err(not_path(path)),
    };
    if fd.is_negative() {
        return Err(PyErr::value("negative file descriptor"));
    }
    if fd.is_zero() && !STDIN_CLOSED.swap(true, std::sync::atomic::Ordering::SeqCst) {
        let mut buf = Vec::new();
        std::io::Read::read_to_end(&mut std::io::stdin(), &mut buf)
            .map_err(|e| PyErr::new("OSError", e.to_string()))?;
        return Ok(buf);
    }
    Err(bad_fd())
}

/// `os.path.basename(path)`.
fn basename_of(path: &Obj) -> R<Obj> {
    match path {
        Obj::Str(p) => Ok(s(basename(p))),
        _ => Err(not_path(path)),
    }
}

/// Python `str(dims)` for a shape tuple.
pub(crate) fn dims_repr(dims: &[u64]) -> String {
    match dims {
        [one] => format!("({one},)"),
        _ => format!(
            "({})",
            dims.iter()
                .map(u64::to_string)
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

/// The decimal product of `dims` times `factor` (Python ints never overflow).
fn product_text(dims: &[u64], factor: u64) -> String {
    let mut limbs: Vec<u64> = vec![factor]; // base 1e9, little-endian
    for &d in dims {
        let mut carry: u128 = 0;
        for limb in &mut limbs {
            let v = u128::from(*limb) * u128::from(d) + carry;
            *limb = (v % 1_000_000_000) as u64;
            carry = v / 1_000_000_000;
        }
        while carry > 0 {
            limbs.push((carry % 1_000_000_000) as u64);
            carry /= 1_000_000_000;
        }
    }
    while limbs.len() > 1 && limbs.last() == Some(&0) {
        limbs.pop();
    }
    let mut out = limbs.last().map(u64::to_string).unwrap_or_default();
    for limb in limbs.iter().rev().skip(1) {
        out.push_str(&format!("{limb:09}"));
    }
    out
}

fn product(dims: &[u64]) -> Option<u128> {
    dims.iter()
        .try_fold(1u128, |acc, &d| acc.checked_mul(u128::from(d)))
}

/// Python's `UnicodeDecodeError` text for invalid UTF-8.
fn utf8_error(b: &[u8], e: &std::str::Utf8Error) -> String {
    let start = e.valid_up_to();
    let (end, reason) = match e.error_len() {
        None => (b.len(), "unexpected end of data"),
        Some(n) => {
            let first = b[start];
            let invalid_start = n == 1 && !(0xC2..=0xF4).contains(&first);
            (
                start + n,
                if invalid_start {
                    "invalid start byte"
                } else {
                    "invalid continuation byte"
                },
            )
        }
    };
    if end - start == 1 {
        format!(
            "'utf-8' codec can't decode byte 0x{:02x} in position {start}: {reason}",
            b[start]
        )
    } else {
        format!(
            "'utf-8' codec can't decode bytes in position {start}-{}: {reason}",
            end - 1
        )
    }
}

struct Reader<'a> {
    d: &'a [u8],
}

impl<'a> Reader<'a> {
    fn take(&self, o: u128, n: u128, what: impl FnOnce() -> String) -> R<&'a [u8]> {
        if o + n > self.d.len() as u128 {
            return Err(self.truncated(&what(), &n.to_string(), o));
        }
        Ok(&self.d[o as usize..(o + n) as usize])
    }

    fn truncated(&self, what: &str, n: &str, o: u128) -> PyErr {
        PyErr::value(
            [
                format!(
                    "truncated GGUF: {what} needs {n} byte(s) at ",
                    what = what,
                    n = n
                ),
                format!("offset {o}, file is {} bytes", self.d.len(), o = o),
            ]
            .concat(),
        )
    }

    fn u32(&self, o: u128, what: impl FnOnce() -> String) -> R<u32> {
        let b = self.take(o, 4, what)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn u64(&self, o: u128, what: impl FnOnce() -> String) -> R<u64> {
        let b = self.take(o, 8, what)?;
        let mut a = [0u8; 8];
        a.copy_from_slice(b);
        Ok(u64::from_le_bytes(a))
    }

    fn string(&self, o: u128) -> R<(String, u128)> {
        let n = self.u64(o, || "string length".into())?;
        let b = self.take(o + 8, u128::from(n), || "string payload".into())?;
        let text = std::str::from_utf8(b).map_err(|e| {
            PyErr::value(format!(
                "invalid UTF-8 in string at offset {o}: {}",
                utf8_error(b, &e)
            ))
        })?;
        Ok((text.to_string(), o + 8 + u128::from(n)))
    }
}

/// `_read_gguf(path, want_layout=True)` over the file's bytes.
pub(crate) fn read_gguf(d: &[u8]) -> R<Gguf<'_>> {
    if d.len() < 4 || &d[..4] != b"GGUF" {
        return Err(PyErr::value("not a GGUF file"));
    }
    let r = Reader { d };
    let version = r.u32(4, || "header".into())?;
    if version != 3 {
        return Err(PyErr::value(format!("GGUF v{version}, spec covers v3")));
    }
    r.take(8, 16, || "header".into())?;
    let n_tensors = r.u64(8, || "header".into())?;
    let n_kv = r.u64(16, || "header".into())?;
    let mut off: u128 = 24;
    let mut meta: IndexMap<String, Obj> = IndexMap::new();
    for _ in 0..n_kv {
        let (k, o) = r.string(off)?;
        off = o;
        let kr = || pycompat::str_repr(&k);
        let vt = r.u32(off, || format!("value type of {}", kr()))?;
        off += 4;
        let v = match vt {
            8 => {
                let (v, o) = r.string(off)?;
                off = o;
                Obj::Str(v)
            }
            9 => {
                let et = r.u32(off, || format!("array type of {}", kr()))?;
                let n = r.u64(off + 4, || format!("array length of {}", kr()))?;
                off += 12;
                let Some(&(_, sz)) = KV_SIZES.iter().find(|(t, _)| *t == et) else {
                    return Err(PyErr::value(format!(
                        "unsupported array element type {et} for {}",
                        kr()
                    )));
                };
                let nbytes = u128::from(n) * sz;
                r.take(off, nbytes, || format!("array payload of {}", kr()))?;
                off += nbytes;
                Obj::Str(format!("<array[{n}]>"))
            }
            7 => {
                let b = r.take(off, 1, || format!("value of {}", kr()))?;
                off += 1;
                Obj::Bool(b[0] != 0)
            }
            4..=6 => {
                let x = r.u32(off, || format!("value of {}", kr()))?;
                off += 4;
                match vt {
                    4 => int(x),
                    5 => int(x as i32),
                    _ => Obj::Float(f64::from(f32::from_bits(x))),
                }
            }
            10..=12 => {
                let x = r.u64(off, || format!("value of {}", kr()))?;
                off += 8;
                match vt {
                    10 => int(x),
                    11 => int(x as i64),
                    _ => Obj::Float(f64::from_bits(x)),
                }
            }
            _ => {
                return Err(PyErr::value(format!(
                    "unsupported kv type {vt} for {}",
                    kr()
                )));
            }
        };
        meta.insert(k, v);
    }
    let mut infos = Vec::new();
    for _ in 0..n_tensors {
        let (name, o) = r.string(off)?;
        off = o;
        let nr = || pycompat::str_repr(&name);
        let nd = r.u32(off, || format!("rank of {}", nr()))?;
        off += 4;
        let shape = r.take(off, 8 * u128::from(nd), || format!("shape of {}", nr()))?;
        let dims: Vec<u64> = shape
            .as_chunks::<8>()
            .0
            .iter()
            .map(|c| u64::from_le_bytes(*c))
            .collect();
        off += 8 * u128::from(nd);
        let dtype = r.u32(off, || format!("dtype of {}", nr()))?;
        off += 4;
        let toff = r.u64(off, || format!("data offset of {}", nr()))?;
        off += 8;
        infos.push((name, dims, dtype, toff));
    }
    let base = off.div_ceil(32) * 32;
    let mut tensors = Vec::with_capacity(infos.len());
    let mut spans = Vec::new();
    for (name, dims, dtype, toff) in infos {
        let raw: &[u8] = match dtype {
            0 | 1 => {
                let sz: u64 = if dtype == 0 { 4 } else { 2 };
                let o = base + u128::from(toff);
                let what = format!("payload of tensor {}", pycompat::str_repr(&name));
                let n = product(&dims).and_then(|n| n.checked_mul(u128::from(sz)));
                match n {
                    Some(n) => r.take(o, n, || what)?,
                    None => return Err(r.truncated(&what, &product_text(&dims, sz), o)),
                }
            }
            _ => &[],
        };
        if dtype <= 1 {
            spans.push((base + u128::from(toff), raw.len() as u128, name.clone()));
        }
        tensors.push(Tensor {
            name,
            dims,
            dtype,
            raw,
        });
    }
    Ok(Gguf {
        meta,
        tensors,
        size: d.len(),
        data_base: base,
        spans,
    })
}

// ---------------------------------------------------------------------------
// direction naming and the alpha model
// ---------------------------------------------------------------------------

/// `_parse_direction_name`: `direction.N` -> (N, 0), `direction.N.j` -> (N, j).
/// `int()` refuses more than 4300 digits (a `ValueError` out of line 875).
pub(crate) fn parse_direction_name(name: &str) -> R<Option<(BigInt, BigInt)>> {
    let Some(rest) = name.strip_prefix("direction.") else {
        return Ok(None);
    };
    let (a, b) = match rest.split_once('.') {
        Some((a, b)) => (a, Some(b)),
        None => (rest, None),
    };
    // `\d+`: one or more Unicode decimal digits
    let digits = |x: &str| -> Option<String> {
        if x.is_empty() {
            return None;
        }
        x.chars()
            .map(|c| obj::decimal_value(c).and_then(|d| char::from_digit(d, 10)))
            .collect()
    };
    let (Some(da), db) = (digits(a), b.map(digits)) else {
        return Ok(None);
    };
    if db == Some(None) {
        return Ok(None);
    }
    let site = |seg: &str| Site::find(875, seg, Kind::Call);
    let n =
        obj::parse_int(&da).map_err(|e| e.at("_parse_direction_name", site("int(m.group(1))")))?;
    let j = match db.flatten() {
        Some(d) => obj::parse_int(&d)
            .map_err(|e| e.at("_parse_direction_name", site("int(m.group(2) or 0)")))?,
        None => BigInt::zero(),
    };
    Ok(Some((n, j)))
}

const HOOKS: [&str; 4] = [
    "residual_stream_post_layer",
    "attn_out_pre_residual",
    "ffn_out_pre_residual",
    "hc_fold_pre_engram",
];
const HOOK_V3: &str = "hc_fold_pre_engram";

fn is_hook(v: &Obj) -> bool {
    HOOKS.iter().any(|h| py_eq(v, &s(h)))
}

fn is_hook_v3(v: &Obj) -> bool {
    v.as_str() == Some(HOOK_V3)
}

type Alphas = (Vec<(Obj, Vec<f64>)>, BigInt);

/// `glp_alphas(meta, layer_ids, alpha)` with `get` standing for `meta.get`.
fn glp_alphas_core(
    get: &dyn Fn(&str) -> R<Option<Obj>>,
    layer_ids: &dyn Fn() -> R<Vec<Obj>>,
    alpha: Option<&Obj>,
) -> R<Alphas> {
    let at = |line: usize, seg: &str, kind: Kind| frame("glp_alphas", Site::find(line, seg, kind));
    let k = match get("glp.rank")? {
        Some(v) if v.truthy() => {
            v.to_int()
                .map_err(at(889, "int(meta.get(\"glp.rank\") or 1)", Kind::Call))?
        }
        _ => BigInt::one(),
    };
    let base = match alpha {
        Some(a) => a.to_float()?,
        None => get("glp.alpha_default")?
            .unwrap_or(Obj::Float(1.0))
            .to_float()?,
    };
    let scales: Vec<f64> = match get("glp.dir_scales")? {
        Some(raw) if raw.truthy() => raw
            .split(",")
            .map_err(at(893, "raw.split", Kind::Plain))?
            .iter()
            .map(|x| obj::parse_float(x))
            .collect::<R<_>>()?,
        _ => {
            // `[1.0] * k`: past Py_ssize_t an OverflowError; a list Python cannot
            // allocate a MemoryError
            let rep = at(893, "[1.0] * k", Kind::BinOp(5));
            if k.is_negative() {
                Vec::new()
            } else if k.to_i64().is_none() {
                return Err(rep(PyErr::new(
                    "OverflowError",
                    "cannot fit 'int' into an index-sized integer",
                )));
            } else if k > BigInt::from(1u64 << 26) {
                return Err(rep(PyErr::new("MemoryError", "")));
            } else {
                vec![1.0; k.to_usize().unwrap_or(0)]
            }
        }
    };
    if BigInt::from(scales.len()) != k {
        return Err(PyErr::value(
            [
                format!("glp.dir_scales has {} entries but ", scales.len()),
                format!("glp.rank is {k}", k = k),
            ]
            .concat(),
        ));
    }
    let mut per_layer: Vec<(BigInt, f64)> = Vec::new();
    if let Some(raw) = get("glp.layer_scales")?
        && raw.truthy()
    {
        for pair in raw.split(",").map_err(at(900, "raw.split", Kind::Plain))? {
            let (l, m) = pair.split_once(':').unwrap_or((&pair, ""));
            let m = obj::parse_float(m)?;
            let l = obj::parse_int(l)?;
            match per_layer.iter_mut().find(|(x, _)| *x == l) {
                Some(slot) => slot.1 = m,
                None => per_layer.push((l, m)),
            }
        }
    }
    let mut out: Vec<(Obj, Obj)> = Vec::new();
    for l in &layer_ids()? {
        l.hashable()?;
        let scale = per_layer
            .iter()
            .find(|(x, _)| py_eq(&Obj::Int(x.clone()), l))
            .map_or(1.0, |(_, m)| *m);
        let vals = scales
            .iter()
            .map(|sc| Obj::Float(base * sc * scale))
            .collect();
        dict_set(&mut out, l.clone(), Obj::List(vals));
    }
    let out = out
        .into_iter()
        .map(|(l, v)| {
            let floats = match v {
                Obj::List(items) => items
                    .into_iter()
                    .filter_map(|x| match x {
                        Obj::Float(f) => Some(f),
                        _ => None,
                    })
                    .collect(),
                _ => Vec::new(),
            };
            (l, floats)
        })
        .collect();
    Ok((out, k))
}

fn meta_getter(meta: &IndexMap<String, Obj>) -> impl Fn(&str) -> R<Option<Obj>> + '_ {
    move |k| Ok(meta.get(k).cloned())
}

fn alphas_for(meta: &IndexMap<String, Obj>, layers: &[BigInt]) -> R<Alphas> {
    let ids: Vec<Obj> = layers.iter().map(|l| Obj::Int(l.clone())).collect();
    glp_alphas_core(&meta_getter(meta), &|| Ok(ids.clone()), None)
}

/// Port of `glp_alphas` (`weightless/tools/captain-vector/captain_vector.py:878`).
///
/// `alpha` defaults to `None` in the source.
pub fn glp_alphas(
    meta: serde_json::Value,
    layer_ids: serde_json::Value,
    alpha: Option<serde_json::Value>,
) -> Result<serde_json::Value, String> {
    let meta = Obj::from_value(&meta);
    let layer_ids = Obj::from_value(&layer_ids);
    let alpha = alpha
        .map(|a| Obj::from_value(&a))
        .filter(|a| !matches!(a, Obj::None));
    let get = |k: &str| meta.dict_get(k);
    let run = || -> R<Obj> {
        let (alphas, k) = glp_alphas_core(&get, &|| layer_ids.iter(), alpha.as_ref())?;
        let dict = alphas
            .into_iter()
            .map(|(l, v)| (l, Obj::List(v.into_iter().map(Obj::Float).collect())))
            .collect();
        Ok(Obj::Tuple(vec![Obj::Dict(dict), Obj::Int(k)]))
    };
    run().map(|o| o.to_value()).map_err(|e| e.render())
}

// ---------------------------------------------------------------------------
// tensor payloads as floats
// ---------------------------------------------------------------------------

/// An F32 or F16 payload read in place.
#[derive(Clone, Copy)]
pub(crate) struct Floats<'a> {
    raw: &'a [u8],
    f16: bool,
}

fn f16_to_f64(h: u16) -> f64 {
    let sign = if h & 0x8000 != 0 { -1.0 } else { 1.0 };
    let e = (h >> 10) & 0x1f;
    let f = f64::from(h & 0x3ff);
    match e {
        0 => sign * f * 2f64.powi(-24),
        0x1f if f == 0.0 => sign * f64::INFINITY,
        0x1f => f64::NAN,
        _ => sign * (1.0 + f / 1024.0) * 2f64.powi(i32::from(e) - 15),
    }
}

impl<'a> Floats<'a> {
    /// `_tensor_floats(dims, dtype, raw)`.
    pub fn of(t: &Tensor<'a>) -> Option<Floats<'a>> {
        let n = product(&t.dims)?;
        match t.dtype {
            0 if t.raw.len() as u128 == 4 * n => Some(Floats {
                raw: t.raw,
                f16: false,
            }),
            1 if t.raw.len() as u128 == 2 * n => Some(Floats {
                raw: t.raw,
                f16: true,
            }),
            _ => None,
        }
    }
    pub fn len(&self) -> usize {
        self.raw.len() / if self.f16 { 2 } else { 4 }
    }
    pub fn is_empty(&self) -> bool {
        self.raw.is_empty()
    }
    pub fn get(&self, i: usize) -> f64 {
        if self.f16 {
            f16_to_f64(u16::from_le_bytes([self.raw[2 * i], self.raw[2 * i + 1]]))
        } else {
            let b = &self.raw[4 * i..4 * i + 4];
            f64::from(f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        }
    }
    pub fn iter(&self) -> impl Iterator<Item = f64> + '_ {
        (0..self.len()).map(|i| self.get(i))
    }
    pub fn to_vec(self) -> Vec<f64> {
        self.iter().collect()
    }
}

/// `x ** 0.5` as Python computes it (C `pow`, not `sqrt`).
pub(crate) fn pow_half(x: f64) -> f64 {
    x.powf(std::hint::black_box(0.5))
}

/// `sum(x * x for x in v) ** 0.5`.
fn norm(v: &[f64]) -> f64 {
    pow_half(fsum(v.iter().map(|x| x * x)))
}

/// `sum(x * y for x, y in zip(a, b))`.
fn dot(a: &[f64], b: &[f64]) -> f64 {
    fsum(a.iter().zip(b).map(|(x, y)| x * y))
}

fn sorted_float_list(xs: &[f64]) -> Vec<f64> {
    if xs.iter().any(|x| x.is_nan()) {
        pysort::sorted_floats(xs, false)
    } else {
        let mut v = xs.to_vec();
        v.sort_by(f64::total_cmp_py);
        v
    }
}

trait PyCmp {
    fn total_cmp_py(&self, other: &Self) -> std::cmp::Ordering;
}

impl PyCmp for f64 {
    /// Order for NaN-free floats where -0.0 == 0.0 (stable sort keeps their order).
    fn total_cmp_py(&self, other: &Self) -> std::cmp::Ordering {
        if self < other {
            std::cmp::Ordering::Less
        } else if self > other {
            std::cmp::Ordering::Greater
        } else {
            std::cmp::Ordering::Equal
        }
    }
}

/// `sorted(range(n), key=lambda i: -abs(v[i]))[:k]`.
fn top_dims(v: &[f64], k: usize) -> Vec<usize> {
    let mut keyed: Vec<(f64, usize)> = v.iter().enumerate().map(|(i, x)| (-x.abs(), i)).collect();
    if v.iter().any(|x| x.is_nan()) {
        pysort::sort(&mut keyed, |a, b| a.0 < b.0, false);
    } else {
        let cmp = |a: &(f64, usize), b: &(f64, usize)| a.0.total_cmp_py(&b.0).then(a.1.cmp(&b.1));
        if k < keyed.len() {
            keyed.select_nth_unstable_by(k, cmp);
            keyed.truncate(k);
        }
        keyed.sort_unstable_by(cmp);
    }
    keyed.into_iter().take(k).map(|(_, i)| i).collect()
}

/// `os.path.basename`.
pub(crate) fn basename(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn dict(pairs: Vec<(&str, Obj)>) -> Obj {
    Obj::Dict(pairs.into_iter().map(|(k, v)| (s(k), v)).collect())
}

fn floats(v: &[f64]) -> Obj {
    Obj::List(v.iter().map(|x| Obj::Float(*x)).collect())
}

fn ints(v: &[BigInt]) -> Obj {
    Obj::List(v.iter().map(|x| Obj::Int(x.clone())).collect())
}

/// Python `repr` of a list of ints.
fn ints_repr(v: &[BigInt]) -> String {
    ints(v).repr()
}

/// The direction tensors by layer, then j, in Python dict (insertion) order.
type Grouped<'a> = IndexMap<BigInt, IndexMap<BigInt, Floats<'a>>>;

fn sorted_layers<T>(g: &IndexMap<BigInt, T>) -> Vec<BigInt> {
    let mut v: Vec<BigInt> = g.keys().cloned().collect();
    v.sort_unstable();
    v
}

/// itertools.combinations(sorted(js), 2)
fn pairs(js: &[BigInt]) -> Vec<(BigInt, BigInt)> {
    let mut out = Vec::new();
    for (i, a) in js.iter().enumerate() {
        for b in &js[i + 1..] {
            out.push((a.clone(), b.clone()));
        }
    }
    out
}

// ---------------------------------------------------------------------------
// --validate
// ---------------------------------------------------------------------------

fn is_full_sha(pin: &str) -> bool {
    pin.len() == 40 && pin.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn trunc_chars(x: &str, n: usize) -> String {
    x.chars().take(n).collect()
}

/// `validate_gguf(path, out)`: the report lines and the exit code; `Err` where the
/// original raises out of the function (a traceback).
pub(crate) fn validate_gguf(path: &str, out: &mut Vec<String>) -> R<i32> {
    let fails = std::cell::Cell::new(0usize);
    let warns = std::cell::Cell::new(0usize);
    let check = |out: &mut Vec<String>, ok: bool, msg: String, warn: bool| {
        if !ok {
            let c = if warn { &warns } else { &fails };
            c.set(c.get() + 1);
        }
        let level = if warn && !ok {
            "WARN"
        } else if ok {
            "PASS"
        } else {
            "FAIL"
        };
        out.push(format!("  [{level}] {msg}"));
    };
    let bytes = match read_file(path) {
        Ok(b) => b,
        Err(e) if e.is_value_or_os() => {
            out.push(format!("  [FAIL] {}", e.msg));
            return Ok(1);
        }
        Err(e) => return Err(e),
    };
    let g = match read_gguf(&bytes) {
        Ok(g) => g,
        Err(e) => {
            out.push(format!("  [FAIL] {}", e.msg));
            return Ok(1);
        }
    };
    let meta = &g.meta;
    let mode = meta.get("glp.mode");
    if mode.is_none() && meta.keys().any(|k| k.starts_with("dspark.")) {
        out.push(
            [
                "  [FAIL] dspark.*-only file: pre-GLP internal build. ",
                "Re-export or re-download rather than reading it.",
            ]
            .concat(),
        );
        return Ok(1);
    }
    let known_mode = |m: &Obj| py_eq(m, &s("project")) || py_eq(m, &s("add"));
    match mode {
        None => {
            out.push(
                [
                    "  [WARN] no glp.mode: legacy additive llama.cpp control vector. ",
                    "Checking tensor conventions only.",
                ]
                .concat(),
            );
            warns.set(warns.get() + 1);
        }
        Some(m) => {
            let ok = known_mode(m);
            let tail = if ok {
                ""
            } else {
                " (unrecognised: readers must refuse)"
            };
            check(out, ok, format!("glp.mode = {}{tail}", m.repr()), false);
        }
    }
    if let Some(sv) = meta.get("glp.spec_version") {
        let ok = (1..=3).any(|v| py_eq(sv, &int(v)));
        let tail = if ok {
            ""
        } else {
            " (unrecognised: readers must refuse)"
        };
        check(
            out,
            ok,
            format!("glp.spec_version = {}{tail}", sv.str()),
            false,
        );
    }
    let hook = meta.get("glp.hook_point");
    if let Some(h) = hook {
        check(
            out,
            is_hook(h),
            format!("glp.hook_point = {}", h.repr()),
            false,
        );
    }
    match (meta.get("glp.derived_at"), hook) {
        (None, _) => {
            out.push("  [note] no glp.derived_at (pre-0.1.1 export): assumed == hook_point".into())
        }
        (Some(d), Some(h)) => {
            check(
                out,
                is_hook(d),
                format!("glp.derived_at = {}", d.repr()),
                false,
            );
            if !py_eq(d, h) {
                out.push(
                    [
                        format!(
                            "  [WARN] TRANSFERRED vector: derived at {}, applied at ",
                            d.str()
                        ),
                        format!("{}. alpha_default belongs to the apply site.", h.str()),
                    ]
                    .concat(),
                );
                warns.set(warns.get() + 1);
            }
        }
        _ => {}
    }
    let is_project = mode.is_some_and(|m| py_eq(m, &s("project")));
    for k in ["glp.alpha_default", "glp.rank", "glp.orthonormal"] {
        if is_project {
            check(out, meta.contains_key(k), format!("{k} present"), false);
        }
    }
    let vat =
        |line: usize, seg: &str, kind: Kind| frame("validate_gguf", Site::find(line, seg, kind));
    let int_or_1 = |k: &str| -> R<BigInt> {
        match meta.get(k) {
            Some(v) if v.truthy() => v.to_int(),
            _ => Ok(BigInt::one()),
        }
    };
    let rank = int_or_1("glp.rank").map_err(vat(
        1079,
        "int(meta.get(\"glp.rank\", 1) or 1)",
        Kind::Call,
    ))?;
    let version = int_or_1("glp.spec_version").map_err(vat(
        1080,
        "int(meta.get(\"glp.spec_version\", 1) or 1)",
        Kind::Call,
    ))?;
    let one = BigInt::one();
    let three = BigInt::from(3);
    if rank != one {
        out.push(
            [
                format!(
                    "  [note] glp.rank = {rank}: subspace projection -- readers that ",
                    rank = rank
                ),
                "implement rank 1 only must refuse this file".to_string(),
            ]
            .concat(),
        );
    }
    if let Some(h) = hook
        && is_hook_v3(h)
    {
        check(
            out,
            version >= three,
            [
                format!("glp.hook_point = {} requires glp.spec_version 3 ", h.repr()),
                format!("(hc fold site), file carries {version}", version = version),
            ]
            .concat(),
            false,
        );
    }
    if version == one {
        check(
            out,
            rank == one,
            "glp.rank > 1 requires glp.spec_version 2".into(),
            false,
        );
        for k in ["glp.dir_scales", "glp.layer_scales"] {
            check(
                out,
                !meta.contains_key(k),
                format!("{k} requires glp.spec_version 2"),
                false,
            );
        }
    }
    let ortho_true = matches!(meta.get("glp.orthonormal"), Some(Obj::Bool(true)));
    if rank > one {
        check(
            out,
            ortho_true,
            [
                "glp.orthonormal = true (required for rank > 1: per-direction ",
                "alphas only commute on an orthonormal basis)",
            ]
            .concat(),
            false,
        );
    }
    for k in [
        "general.base_model.0.name",
        "general.base_model.0.organization",
        "general.base_model.0.version",
        "general.base_model.0.repo_url",
    ] {
        let v = meta.get(k).map_or_else(|| "MISSING".to_string(), Obj::str);
        check(out, meta.contains_key(k), format!("{k} = {v}"), false);
    }
    if let Some(pin) = meta.get("general.base_model.0.version")
        && pin.truthy()
    {
        let Some(p) = pin.as_str() else {
            let e = PyErr::type_(format!(
                "expected string or bytes-like object, got '{}'",
                pin.type_name()
            ));
            return Err(e
                .at_file(
                    &format!("{}/re/__init__.py", pycompat::traceback::STDLIB),
                    "fullmatch",
                    Site::find(
                        172,
                        "_compile(pattern, flags).fullmatch(string)",
                        Kind::Call,
                    ),
                )
                .at(
                    "validate_gguf",
                    Site::find(1109, "re.fullmatch(r\"[0-9a-f]{40}\", pin)", Kind::Call),
                ));
        };
        let msg = if p.chars().count() == 40 {
            format!("commit pin is a full 40-hex sha ({}…)", trunc_chars(p, 12))
        } else {
            format!("commit pin {} is not a full sha — weak pin", pin.repr())
        };
        check(out, is_full_sha(p), msg, false);
    }
    for k in ["glp.method", "glp.contrast", "glp.created"] {
        let v = meta.get(k).map_or_else(|| "MISSING".to_string(), Obj::str);
        check(
            out,
            meta.contains_key(k),
            format!("{k} = {}", trunc_chars(&v, 70)),
            false,
        );
    }

    // tensors
    let mut layer_ids: Vec<BigInt> = Vec::new();
    let mut n_embd: Option<u64> = None;
    let mut grouped: IndexMap<BigInt, IndexMap<BigInt, Vec<f64>>> = IndexMap::new();
    let tuple_index = || PyErr::new("IndexError", "tuple index out of range");
    for t in &g.tensors {
        let name = &t.name;
        let Some((n, j)) = parse_direction_name(name).map_err(vat(
            1120,
            "_parse_direction_name(name)",
            Kind::Call,
        ))?
        else {
            check(
                out,
                false,
                format!("unexpected tensor {}", pycompat::str_repr(name)),
                false,
            );
            continue;
        };
        check(
            out,
            n >= one,
            format!("{name}: direction.0 is invalid (llama.cpp rejects it)"),
            false,
        );
        let msg = if t.dtype == 0 {
            format!("{name}: dtype F32")
        } else {
            format!("{name}: not F32")
        };
        check(out, t.dtype == 0, msg, false);
        check(
            out,
            t.dims.len() == 1,
            format!("{name}: 1-D (shape {})", dims_repr(&t.dims)),
            false,
        );
        let line = if n_embd.is_none() { 1129 } else { 1130 };
        let d0 = *t
            .dims
            .first()
            .ok_or_else(|| vat(line, "dims[0]", Kind::Sub)(tuple_index()))?;
        let ne = *n_embd.get_or_insert(d0);
        check(
            out,
            d0 == ne,
            format!("{name}: n_embd {d0} (uniform {ne})"),
            false,
        );
        if t.dtype == 0 && t.raw.len() as u128 == 4 * u128::from(d0) {
            let vals = Floats {
                raw: t.raw,
                f16: false,
            }
            .to_vec();
            let nrm = norm(&vals);
            grouped.entry(n.clone()).or_default().insert(j, vals);
            if (nrm - 1.0).abs() > 1e-3 {
                let msg = format!(
                    "{name}: norm {}, expected unit",
                    pycompat::fmt::format(".4f", nrm)
                );
                check(out, false, msg, true);
            }
        }
        if !layer_ids.contains(&n) {
            layer_ids.push(n);
        }
    }
    check(
        out,
        !layer_ids.is_empty(),
        format!("{} steered layers", layer_ids.len()),
        false,
    );

    let layers = sorted_layers(&grouped);
    for n in &layers {
        let mut js: Vec<BigInt> = grouped[n].keys().cloned().collect();
        js.sort_unstable();
        let ok = js.iter().enumerate().all(|(i, j)| *j == BigInt::from(i));
        let msg = if ok {
            format!(
                "layer {n}: directions 0..{} contiguous",
                js.len() as i128 - 1
            )
        } else {
            format!(
                "layer {n}: direction indices {} are not 0..k-1",
                ints_repr(&js)
            )
        };
        check(out, ok, msg, false);
    }
    let mut ks: Vec<BigInt> = grouped.values().map(|js| BigInt::from(js.len())).collect();
    ks.sort_unstable();
    ks.dedup();
    let msg = if ks.len() <= 1 {
        "uniform direction count across layers".to_string()
    } else {
        format!("direction count differs across layers: {}", ints_repr(&ks))
    };
    check(out, ks.len() <= 1, msg, false);
    if is_project && ks.len() == 1 {
        let got = ks[0].clone();
        let msg = if got == rank {
            format!("tensor count matches glp.rank = {rank}")
        } else {
            format!("directions per layer ({got}) != glp.rank ({rank})")
        };
        check(out, got == rank, msg, false);
    }
    if rank > one && ortho_true {
        let mut worst = (0.0f64, String::new());
        for n in &layers {
            let js = &grouped[n];
            let mut keys: Vec<BigInt> = js.keys().cloned().collect();
            keys.sort_unstable();
            for (a, b) in pairs(&keys) {
                let c = dot(&js[&a], &js[&b]);
                if c.abs() > worst.0 {
                    worst = (c.abs(), format!("layer {n} cos(d{a},d{b})"));
                }
            }
        }
        let msg = format!(
            "orthonormal basis (max |cos| {}, {})",
            pycompat::fmt::format(".2e", worst.0),
            worst.1
        );
        check(out, worst.0 <= 1e-3, msg, false);
    }
    match alphas_for(meta, &layers) {
        Ok(_) => check(
            out,
            true,
            "glp.dir_scales / glp.layer_scales parse".into(),
            false,
        ),
        Err(e) if e.kind == "ValueError" || e.kind == "TypeError" => {
            check(out, false, format!("alpha keys: {}", e.msg), false);
        }
        Err(e) => {
            return Err(e.at(
                "validate_gguf",
                Site::find(1175, "glp_alphas(meta, sorted(grouped))", Kind::Call),
            ));
        }
    }
    if let Some(declared) = meta.get("glp.layer_ids_zero_based")
        && declared.truthy()
    {
        let mut got = layer_ids.clone();
        got.sort_unstable();
        let want: Vec<BigInt> = declared
            .split(",")
            .map_err(vat(1183, "declared.split", Kind::Plain))?
            .iter()
            .filter(|x| !x.is_empty())
            .map(|x| obj::parse_int(x))
            .collect::<R<_>>()
            .map_err(vat(1183, "int(x)", Kind::Call))?;
        let msg = if got == want {
            "glp.layer_ids_zero_based matches tensor names".to_string()
        } else {
            format!(
                "layer_ids_zero_based {}… != tensor names {}…",
                ints_repr(&want[..want.len().min(5)]),
                ints_repr(&got[..got.len().min(5)])
            )
        };
        check(out, got == want, msg, false);
    }
    if let Some(declared) = meta.get("glp.content_sha256") {
        let mut dirs: Vec<(BigInt, BigInt, usize)> = Vec::new();
        for (i, t) in g.tensors.iter().enumerate() {
            if let Some((l, j)) = parse_direction_name(&t.name)? {
                dirs.push((l, j, i));
            }
        }
        dirs.sort_unstable();
        let mut h = Sha256::new();
        for (_, _, i) in &dirs {
            h.update(g.tensors[*i].raw);
        }
        let actual = hex(&h.finalize());
        let ok = py_eq(&s(&actual), declared);
        let msg = if ok {
            "glp.content_sha256 recomputes from tensor bytes".to_string()
        } else {
            [
                format!(
                    "content_sha256 declared {}… ",
                    slice16(declared).map_err(vat(
                        1198,
                        "meta['glp.content_sha256'][:16]",
                        Kind::Sub
                    ))?
                ),
                format!(
                    "!= tensor bytes {}… (pre-0.1.1 hashing bug?)",
                    &actual[..16]
                ),
            ]
            .concat()
        };
        check(out, ok, msg, false);
    }
    out.push(format!(
        "\n  {}: {} FAIL, {} WARN",
        basename(path),
        fails.get(),
        warns.get()
    ));
    Ok(i32::from(fails.get() > 0))
}

/// `value[:16]` of a metadata value, as str.
fn slice16(v: &Obj) -> R<String> {
    match v {
        Obj::Str(x) => Ok(trunc_chars(x, 16)),
        Obj::List(_) | Obj::Tuple(_) => Ok(v.repr()),
        _ => Err(PyErr::type_(format!(
            "'{}' object is not subscriptable",
            v.type_name()
        ))),
    }
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

// ---------------------------------------------------------------------------
// inspect
// ---------------------------------------------------------------------------

/// The per-layer `glp.dose_cos`-style map: `L:v` pairs that parse.
fn per_layer(meta: &IndexMap<String, Obj>, key: &str) -> R<Vec<(BigInt, f64)>> {
    let raw = meta.get(key).cloned().unwrap_or(s(""));
    let mut out: Vec<(BigInt, f64)> = Vec::new();
    let call = match key {
        "glp.dose_cos" => "_per_layer(\"glp.dose_cos\")",
        _ => "_per_layer(\"glp.resid_norm_median\")",
    };
    let parts = raw.split(",").map_err(|e| {
        e.at("_per_layer", Site::find(1305, "raw_kv.split", Kind::Plain))
            .at("inspect_gguf", Site::find(1313, call, Kind::Call))
    })?;
    for part in parts {
        if let Some((l, v)) = part.split_once(':')
            && let (Ok(v), Ok(l)) = (obj::parse_float(v), obj::parse_int(l))
        {
            match out.iter_mut().find(|(x, _)| *x == l) {
                Some(slot) => slot.1 = v,
                None => out.push((l, v)),
            }
        }
    }
    Ok(out)
}

/// `inspect_gguf(path, topk)` as a Python value.
pub(crate) fn inspect(path: &Obj, topk: i64) -> R<Obj> {
    let bytes = read_path(path)?;
    let g = read_gguf(&bytes)?;
    let mut grouped: Grouped = IndexMap::new();
    for t in &g.tensors {
        let Some((l, j)) = parse_direction_name(&t.name)? else {
            continue;
        };
        let vals = Floats::of(t).ok_or_else(|| {
            PyErr::value(
                [
                    format!("{}: unreadable tensor payload ", t.name),
                    format!("(dtype {}, {} bytes)", t.dtype, t.raw.len()),
                ]
                .concat(),
            )
        })?;
        grouped.entry(l).or_default().insert(j, vals);
    }
    if grouped.is_empty() {
        return Err(PyErr::value(
            [
                "not a GLP control vector: no direction.N tensors ",
                "(run --validate for a full diagnosis)",
            ]
            .concat(),
        ));
    }
    for (l, js) in &grouped {
        if !js.contains_key(&BigInt::zero()) {
            let mut idx: Vec<BigInt> = js.keys().cloned().collect();
            idx.sort_unstable();
            return Err(PyErr::value(
                [
                    format!("direction.{l} missing (found direction ", l = l),
                    format!("indices {}) -- a partial subspace; ", ints_repr(&idx)),
                    "run --validate for a full diagnosis".to_string(),
                ]
                .concat(),
            ));
        }
    }
    let meta = &g.meta;
    let is_glp = meta.contains_key("glp.mode");
    let layer_ids = sorted_layers(&grouped);
    let (alphas, rank) = if is_glp {
        alphas_for(meta, &layer_ids).map_err(frame(
            "inspect_gguf",
            Site::find(1260, "glp_alphas(meta, sorted(grouped))", Kind::Call),
        ))?
    } else {
        (
            Vec::new(),
            grouped
                .values()
                .map(|js| BigInt::from(js.len()))
                .max()
                .unwrap_or_default(),
        )
    };
    let mut layers: Vec<Vec<(&str, Obj)>> = Vec::new();
    let mut vals0s: Vec<Vec<f64>> = Vec::new();
    let mut norms0: Vec<f64> = Vec::new();
    for l in &layer_ids {
        let js = &grouped[l];
        let vals0 = js[&BigInt::zero()].to_vec();
        let n0 = norm(&vals0);
        let mut entry: Vec<(&str, Obj)> = vec![
            ("layer", Obj::Int(l.clone())),
            ("k", int(js.len())),
            ("norm", Obj::Float(n0)),
            ("cos_prev", Obj::None),
        ];
        if topk > 0 {
            let k = usize::try_from(topk).unwrap_or(usize::MAX);
            let top = top_dims(&vals0, k)
                .into_iter()
                .map(|i| Obj::List(vec![int(i), Obj::Float(vals0[i])]))
                .collect();
            entry.push(("top_dims", Obj::List(top)));
        }
        if is_glp {
            let a = alphas
                .iter()
                .find(|(x, _)| py_eq(x, &Obj::Int(l.clone())))
                .map(|(_, v)| floats(v))
                .unwrap_or(Obj::List(vec![]));
            entry.push(("alphas", a));
        }
        if js.len() > 1 {
            let mut keys: Vec<BigInt> = js.keys().cloned().collect();
            keys.sort_unstable();
            let vecs: IndexMap<BigInt, Vec<f64>> =
                keys.iter().map(|j| (j.clone(), js[j].to_vec())).collect();
            let dnorms: Vec<f64> = keys.iter().map(|j| norm(&vecs[j])).collect();
            let dirs = keys
                .iter()
                .zip(&dnorms)
                .map(|(j, n)| dict(vec![("j", Obj::Int(j.clone())), ("norm", Obj::Float(*n))]))
                .collect();
            entry.push(("dirs", Obj::List(dirs)));
            let mut cos = Vec::new();
            for (a, b) in pairs(&keys) {
                let c = dot(&vecs[&a], &vecs[&b]);
                // `entry["dirs"][a]["norm"]`: the dirs list is indexed by j
                let at = |i: &BigInt, seg: &str| {
                    let e = match i.to_i64() {
                        None => {
                            PyErr::new("IndexError", "cannot fit 'int' into an index-sized integer")
                        }
                        Some(_) => PyErr::new("IndexError", "list index out of range"),
                    };
                    i.to_usize()
                        .and_then(|i| dnorms.get(i).copied())
                        .ok_or_else(|| e.at("inspect_gguf", Site::find(1280, seg, Kind::Sub)))
                };
                let (na, nb) = (at(&a, "entry[\"dirs\"][a]")?, at(&b, "entry[\"dirs\"][b]")?);
                cos.push(Obj::List(vec![
                    Obj::Int(a),
                    Obj::Int(b),
                    Obj::Float(c / (na * nb + 1e-12)),
                ]));
            }
            entry.push(("cos_dirs", Obj::List(cos)));
        }
        layers.push(entry);
        vals0s.push(vals0);
        norms0.push(n0);
    }
    for i in 1..layers.len() {
        let c = dot(&vals0s[i - 1], &vals0s[i]) / (norms0[i - 1] * norms0[i] + 1e-12);
        layers[i][3].1 = Obj::Float(c);
    }
    let mut widths: Vec<BigInt> = vals0s.iter().map(|v| BigInt::from(v.len())).collect();
    widths.sort_unstable();
    widths.dedup();
    let mut keys: Vec<&String> = meta.keys().collect();
    keys.sort_unstable();
    let metadata = keys
        .into_iter()
        .filter(|k| k.starts_with("glp.") || k.starts_with("general.base_model."))
        .map(|k| (s(k), meta[k].clone()))
        .collect();
    let mut rep = vec![
        ("file", basename_of(path)?),
        ("glp", Obj::Bool(is_glp)),
        ("rank", Obj::Int(rank)),
        ("metadata", Obj::Dict(metadata)),
        (
            "n_embd",
            if widths.len() == 1 {
                Obj::Int(widths[0].clone())
            } else {
                ints(&widths)
            },
        ),
        ("layers", Obj::List(layers.into_iter().map(dict).collect())),
    ];
    let dose_cos = per_layer(meta, "glp.dose_cos")?;
    let resid = per_layer(meta, "glp.resid_norm_median")?;
    if !dose_cos.is_empty() {
        let vals: Vec<f64> = dose_cos.iter().map(|(_, v)| *v).collect();
        let sorted = sorted_float_list(&vals);
        let mut max_layer = &dose_cos[0];
        for item in &dose_cos[1..] {
            if item.1 > max_layer.1 {
                max_layer = item;
            }
        }
        let alpha = meta
            .get("glp.alpha_default")
            .cloned()
            .unwrap_or(Obj::Float(1.0))
            .to_float()?;
        let rv: Vec<f64> = resid.iter().map(|(_, v)| *v).collect();
        let opt = |f: fn(&[f64]) -> f64| {
            if rv.is_empty() {
                Obj::None
            } else {
                Obj::Float(f(&rv))
            }
        };
        rep.push((
            "dose",
            dict(vec![
                (
                    "mean",
                    Obj::Float(fsum(sorted.iter().copied()) / sorted.len() as f64),
                ),
                ("max", Obj::Float(fmax(&sorted))),
                ("max_layer", Obj::Int(max_layer.0.clone())),
                ("alpha", Obj::Float(alpha)),
                ("resid_min", opt(fmin)),
                ("resid_max", opt(fmax)),
            ]),
        ));
    }
    Ok(dict(rep))
}

/// Port of `inspect_gguf` (`weightless/tools/captain-vector/captain_vector.py:1226`).
///
/// `topk` defaults to `5` in the source.
pub fn inspect_gguf(path: serde_json::Value, topk: i64) -> Result<serde_json::Value, String> {
    inspect(&Obj::from_value(&path), topk)
        .map(|o| o.to_value())
        .map_err(|e| e.render())
}

fn f(o: &Obj, spec: &str) -> R<String> {
    o.format(spec)
}

/// `format_inspect(rep)`.
pub(crate) fn format_inspect_obj(rep: &Obj) -> R<String> {
    let mut out = vec![format!("  {}", f(&rep.get("file")?, "")?)];
    if !rep.get("glp")?.truthy() {
        out.push(
            [
                "  note: no glp.* metadata -- legacy llama.cpp control ",
                "vector; reporting tensors only",
            ]
            .concat(),
        );
    }
    let md = rep.get("metadata")?;
    if md.truthy() {
        out.push("  metadata:".into());
        for (k, v) in md.items()? {
            out.push(format!("    {} {}", f(&k, "36s")?, f(&v, "")?));
        }
    }
    let layers = rep.get("layers")?;
    let n_tensors = obj::py_sum_lazy(layers.iter()?.iter().map(|e| e.get("k")))?;
    let line = [
        format!(
            "  {} steered layers ({} direction ",
            layers.len()?,
            f(&n_tensors, "")?
        ),
        format!(
            "tensors), layers {}..{}, ",
            f(&layers.getitem(&int(0))?.get("layer")?, "")?,
            f(&layers.getitem(&int(-1))?.get("layer")?, "")?
        ),
        format!(
            "n_embd {}, rank {}",
            f(&rep.get("n_embd")?, "")?,
            f(&rep.get("rank")?, "")?
        ),
    ]
    .concat();
    out.push(line);
    let mut hdr = format!("  {:>5} {:>8} {:>10}", "layer", "norm", "cos(prev)");
    if layers.getitem(&int(0))?.contains(&s("top_dims"))? {
        hdr.push_str("   top dims by |value|");
    }
    out.push(hdr);
    for e in layers.iter()? {
        let cp = e.get("cos_prev")?;
        let cos = if matches!(cp, Obj::None) {
            "-".to_string()
        } else {
            f(&e.get("cos_prev")?, "+.4f")?
        };
        let mut line = format!(
            "  {} {} {}",
            f(&e.get("layer")?, ">5")?,
            f(&e.get("norm")?, ">8.4f")?,
            f(&s(&cos), ">10")?
        );
        if e.contains(&s("top_dims"))? {
            let mut parts = Vec::new();
            for item in e.get("top_dims")?.iter()? {
                let iv = item.unpack(2)?;
                parts.push(format!("{}:{}", f(&iv[0], "")?, f(&iv[1], "+.3f")?));
            }
            line.push_str("   ");
            line.push_str(&parts.join(" "));
        }
        out.push(line);
    }
    let dose = match rep {
        Obj::Dict(_) => rep.dict_get("dose")?,
        _ => None,
    };
    if dose.as_ref().is_some_and(Obj::truthy) {
        let dz = rep.get("dose")?;
        out.push(
            [
                format!(
                    "  dose (mean|cos| at alpha=1): mean {}, ",
                    f(&dz.get("mean")?, ".3f")?
                ),
                format!(
                    "max {} at L{}",
                    f(&dz.get("max")?, ".3f")?,
                    f(&dz.get("max_layer")?, "")?
                ),
            ]
            .concat(),
        );
        let resid = if matches!(dz.get("resid_min")?, Obj::None) {
            "not recorded".to_string()
        } else {
            format!(
                "{}..{}",
                f(&dz.get("resid_min")?, ".1f")?,
                f(&dz.get("resid_max")?, ".1f")?
            )
        };
        out.push(
            [
                format!(
                    "  residual norm median: {resid}; at alpha_default ",
                    resid = resid
                ),
                format!("{} the average push is ", f(&dz.get("alpha")?, "g")?),
                format!(
                    "{}x the residual norm",
                    f(&obj::py_mul(&dz.get("alpha")?, &dz.get("mean")?)?, ".2f")?
                ),
            ]
            .concat(),
        );
    }
    let rank = rep.get("rank")?;
    if obj::py_gt(&rank, &int(1))? {
        out.push(
            [
                format!(
                    "  rank {} subspace: h <- h - sum_j ",
                    f(&rep.get("rank")?, "")?
                ),
                "alpha_j (h.d_j) d_j".to_string(),
            ]
            .concat(),
        );
        let has_alphas = layers.getitem(&int(0))?.contains(&s("alphas"))?;
        out.push(format!(
            "  {:>5} {:>3} {:>8}{}",
            "layer",
            "j",
            "norm",
            if has_alphas { "   alpha" } else { "" }
        ));
        for e in layers.iter()? {
            let fi =
                |line: usize, seg: &str| frame("format_inspect", Site::find(line, seg, Kind::Sub));
            for dj in e.get("dirs").map_err(fi(1369, "e[\"dirs\"]"))?.iter()? {
                let mut line = format!(
                    "  {} {} {}",
                    f(&e.get("layer")?, ">5")?,
                    f(&dj.get("j")?, ">3")?,
                    f(&dj.get("norm")?, ">8.4f")?
                );
                if has_alphas {
                    let a = e
                        .get("alphas")?
                        .getitem(&dj.get("j")?)
                        .map_err(fi(1372, "e['alphas'][dj['j']]"))?;
                    line.push_str(&format!("   {}", f(&a, "+.3f")?));
                }
                out.push(line);
            }
        }
        out.push("  pairwise cosines within each layer:".into());
        for e in layers.iter()? {
            for item in e.get("cos_dirs")?.iter()? {
                let abc = item.unpack(3)?;
                out.push(format!(
                    "  {}  cos(d{},d{}) {}",
                    f(&e.get("layer")?, ">5")?,
                    f(&abc[0], "")?,
                    f(&abc[1], "")?,
                    f(&abc[2], "+.4f")?
                ));
            }
        }
    }
    Ok(out.join("\n"))
}

/// Port of `format_inspect` (`weightless/tools/captain-vector/captain_vector.py:1327`).
pub fn format_inspect(rep: serde_json::Value) -> Result<serde_json::Value, String> {
    format_inspect_obj(&Obj::from_value(&rep))
        .map(Value::String)
        .map_err(|e| e.render())
}

// ---------------------------------------------------------------------------
// export
// ---------------------------------------------------------------------------

/// `export_safetensors(gguf_path, out_path)`: the exported names.
pub(crate) fn export(gguf_path: &Obj, out_path: &Obj) -> R<Vec<String>> {
    let bytes = read_path(gguf_path)?;
    let g = read_gguf(&bytes)?;
    let mut entries: Vec<(BigInt, BigInt, &str, u64, &[u8])> = Vec::new();
    for t in &g.tensors {
        let Some((l, j)) = parse_direction_name(&t.name)? else {
            continue;
        };
        if t.dtype != 0 {
            return Err(PyErr::value(format!(
                "{}: dtype is not F32 -- refusing to convert",
                t.name
            )));
        }
        if t.dims.len() != 1 {
            return Err(PyErr::value(format!(
                "{}: shape {} is not 1-D -- refusing",
                t.name,
                dims_repr(&t.dims)
            )));
        }
        entries.push((l, j, &t.name, t.dims[0], t.raw));
    }
    if entries.is_empty() {
        return Err(PyErr::value("no direction.N tensors in this file"));
    }
    entries.sort();
    let mut header: Vec<(Obj, Obj)> = Vec::new();
    let mut buf_len: usize = 0;
    for (_, _, name, n, raw) in &entries {
        let end = buf_len + raw.len();
        let spec = dict(vec![
            ("dtype", s("F32")),
            ("shape", Obj::List(vec![int(*n)])),
            ("data_offsets", Obj::List(vec![int(buf_len), int(end)])),
        ]);
        dict_set(&mut header, s(name), spec);
        buf_len = end;
    }
    let mut keys: Vec<&String> = g.meta.keys().collect();
    keys.sort_unstable();
    let md = keys
        .into_iter()
        .filter(|k| k.starts_with("glp.") || k.starts_with("general."))
        .map(|k| (s(k), s(&g.meta[k].str())))
        .collect();
    dict_set(&mut header, s("__metadata__"), Obj::Dict(md));
    let hj = pycompat::json::dumps_py(&Obj::Dict(header).to_pyjson()?, None);
    let mut data = Vec::with_capacity(8 + hj.len() + buf_len);
    data.extend_from_slice(&(hj.len() as u64).to_le_bytes());
    data.extend_from_slice(hj.as_bytes());
    for (.., raw) in &entries {
        data.extend_from_slice(raw);
    }
    match out_path {
        Obj::Str(p) if p.contains('\0') => return Err(PyErr::value("embedded null byte")),
        Obj::Str(p) => std::fs::write(p, &data).map_err(|e| obj::os_error(&e, p))?,
        Obj::Int(_) | Obj::Bool(_) => {
            let fd = out_path.to_int()?;
            if fd.is_negative() {
                return Err(PyErr::value("negative file descriptor"));
            }
            let res = match fd.to_u8() {
                Some(1) => std::io::Write::write_all(&mut std::io::stdout(), &data),
                Some(2) => std::io::Write::write_all(&mut std::io::stderr(), &data),
                _ => return Err(bad_fd()),
            };
            res.map_err(|e| PyErr::new("OSError", e.to_string()))?;
        }
        _ => return Err(not_path(out_path)),
    }
    Ok(entries.iter().map(|e| e.2.to_string()).collect())
}

/// Port of `export_safetensors` (`weightless/tools/captain-vector/captain_vector.py:1381`).
pub fn export_safetensors(
    gguf_path: serde_json::Value,
    out_path: serde_json::Value,
) -> Result<serde_json::Value, String> {
    export(&Obj::from_value(&gguf_path), &Obj::from_value(&out_path))
        .map(|names| Value::Array(names.into_iter().map(Value::String).collect()))
        .map_err(|e| e.render())
}

// ---------------------------------------------------------------------------
// audit
// ---------------------------------------------------------------------------

/// `_AUDIT_ALPHA_BAND`: published vectors stay within |alpha| <= 4.
const AUDIT_ALPHA_BAND: f64 = 4.0;
const AUDIT_PREFIXES: [&str; 3] = ["general.", "glp.", "controlvector."];

/// Python `\w` (str patterns): alphanumeric or underscore.
fn is_word(c: char) -> bool {
    use unicode_properties::{GeneralCategoryGroup, UnicodeGeneralCategory};
    c == '_'
        || matches!(
            c.general_category_group(),
            GeneralCategoryGroup::Letter | GeneralCategoryGroup::Number
        )
}

/// One pattern letter under `re.I` (Python folds ſ to s and İ/ı to i).
fn ci(c: char, want: char) -> bool {
    c.eq_ignore_ascii_case(&want)
        || (want == 's' && c == '\u{17f}')
        || (want == 'i' && matches!(c, '\u{130}' | '\u{131}'))
}

fn az(c: char) -> bool {
    c.is_ascii_alphabetic() || matches!(c, '\u{130}' | '\u{131}' | '\u{17f}' | '\u{212a}')
}

fn lit(t: &[char], i: usize, word: &str) -> Option<usize> {
    let mut j = i;
    for w in word.chars() {
        if !(j < t.len() && ci(t[j], w)) {
            return None;
        }
        j += 1;
    }
    Some(j)
}

fn boundary(t: &[char], i: usize) -> bool {
    let before = i > 0 && is_word(t[i - 1]);
    let after = i < t.len() && is_word(t[i]);
    before != after
}

/// `_AUDIT_URLISH.search(v)`:
/// `https?://|\b(?:curl|wget|nc|ncat|powershell)\b\s|/bin/(?:ba|z)?sh\b|\brm\s+-[a-z]*[rf]` (re.I).
fn urlish(v: &str) -> bool {
    let t: Vec<char> = v.chars().collect();
    let tool = |i: usize| {
        boundary(&t, i)
            && ["curl", "wget", "nc", "ncat", "powershell"]
                .iter()
                .any(|w| {
                    lit(&t, i, w)
                        .is_some_and(|j| boundary(&t, j) && j < t.len() && obj::is_space(t[j]))
                })
    };
    let shell = |i: usize| {
        lit(&t, i, "/bin/").is_some_and(|j| {
            [
                j,
                lit(&t, j, "ba").unwrap_or(usize::MAX),
                lit(&t, j, "z").unwrap_or(usize::MAX),
            ]
            .into_iter()
            .filter(|k| *k != usize::MAX)
            .any(|k| lit(&t, k, "sh").is_some_and(|e| boundary(&t, e)))
        })
    };
    let rm = |i: usize| {
        boundary(&t, i)
            && lit(&t, i, "rm").is_some_and(|mut j| {
                let start = j;
                while j < t.len() && obj::is_space(t[j]) {
                    j += 1;
                }
                if j == start || j >= t.len() || t[j] != '-' {
                    return false;
                }
                j += 1;
                while j < t.len() {
                    if ci(t[j], 'r') || ci(t[j], 'f') {
                        return true;
                    }
                    if !az(t[j]) {
                        return false;
                    }
                    j += 1;
                }
                false
            })
    };
    (0..=t.len()).any(|i| {
        lit(&t, i, "http")
            .is_some_and(|j| lit(&t, j, "://").is_some() || lit(&t, j, "s://").is_some())
            || tool(i)
            || shell(i)
            || rm(i)
    })
}

struct Checks(Vec<Obj>);

impl Checks {
    fn check(&mut self, ok: bool, name: impl Into<String>, detail: impl Into<Obj>) {
        self.add(ok, name.into(), detail.into(), false, false);
    }
    fn warn(&mut self, ok: bool, name: impl Into<String>, detail: impl Into<Obj>) {
        self.add(ok, name.into(), detail.into(), true, false);
    }
    fn note(&mut self, name: impl Into<String>, detail: impl Into<Obj>) {
        self.add(true, name.into(), detail.into(), false, true);
    }
    fn leveled(&mut self, ok: bool, name: impl Into<String>, detail: impl Into<Obj>, warn: bool) {
        self.add(ok, name.into(), detail.into(), warn, false);
    }
    fn add(&mut self, ok: bool, name: String, detail: Obj, warn: bool, note: bool) {
        let level = if note {
            "note"
        } else if ok {
            "PASS"
        } else if warn {
            "WARN"
        } else {
            "FAIL"
        };
        self.0.push(dict(vec![
            ("level", s(level)),
            ("check", Obj::Str(name)),
            ("detail", detail),
        ]));
    }
    fn count(&self, level: &str) -> usize {
        self.0
            .iter()
            .filter(|c| c.get("level").is_ok_and(|l| l.as_str() == Some(level)))
            .count()
    }
}

fn fmt3(x: f64) -> String {
    pycompat::fmt::format("+.3f", x)
}

/// `audit_gguf(path, expect_sha256)` as a Python value.
pub(crate) fn audit(path: &Obj, expect_sha256: Option<&Obj>) -> R<Obj> {
    let mut checks = Checks(Vec::new());
    let parsed = read_path(path).and_then(|b| {
        read_gguf(&b)?;
        Ok(b)
    });
    let bytes = match parsed {
        Ok(b) => b,
        Err(e) if e.is_value_or_os() => {
            checks.check(false, "parse", s(&e.msg));
            return Ok(dict(vec![
                ("file", basename_of(path)?),
                ("path", path.clone()),
                ("checks", Obj::List(checks.0)),
                ("stats", Obj::Dict(vec![])),
                (
                    "verdict",
                    dict(vec![
                        ("ok", Obj::Bool(false)),
                        ("fails", int(1)),
                        ("warns", int(0)),
                        (
                            "statements",
                            Obj::List(vec![s(&[
                                "the file does not parse as a ",
                                "bounds-checked GGUF v3; refuse it",
                            ]
                            .concat())]),
                        ),
                    ]),
                ),
            ]));
        }
        Err(e) => return Err(e),
    };
    let g = read_gguf(&bytes)?;
    let meta = &g.meta;
    // identity
    if !matches!(path, Obj::Str(_)) {
        // a file descriptor was closed by the first read
        read_path(path)?;
    }
    let sha = hex(&Sha256::digest(&bytes));
    if let Some(want) = expect_sha256.filter(|w| w.truthy()) {
        let want = match want {
            Obj::Str(w) => w.to_lowercase(),
            other => return Err(other.no_attr("lower")),
        };
        let ok = sha == want;
        let detail = if ok {
            format!("sha256 {sha}")
        } else {
            format!("sha256 {sha} != publisher-announced {want}")
        };
        checks.check(ok, "publisher hash", detail);
    }
    let mut n_dir = 0usize;
    for t in &g.tensors {
        if parse_direction_name(&t.name)?.is_some() {
            n_dir += 1;
        }
    }
    let identity = dict(vec![
        ("sha256", s(&sha)),
        ("bytes", int(g.size)),
        ("tensors", int(g.tensors.len())),
        ("direction_tensors", int(n_dir)),
        ("metadata_keys", int(meta.len())),
    ]);

    // every byte accounted for
    let mut spans = g.spans.clone();
    spans.sort();
    let mut covered_end = g.data_base;
    let mut gaps = Vec::new();
    let mut overlap = false;
    for (off, nb, _) in &spans {
        if *off < covered_end {
            overlap = true;
        } else if *off > covered_end {
            gaps.push((covered_end, off - covered_end));
        }
        covered_end = covered_end.max(off + nb);
    }
    let trailing = g.size as i128 - covered_end as i128;
    let unknown = g.tensors.iter().filter(|t| t.dtype > 1).count();
    if unknown > 0 {
        checks.note(
            "byte accounting",
            [
                format!(
                    "skipped: {unknown} tensor(s) have a dtype this reader ",
                    unknown = unknown
                ),
                "does not decode (they FAIL the dtype check below)".to_string(),
            ]
            .concat(),
        );
    } else {
        let d = if overlap {
            "two tensors alias the same bytes"
        } else {
            ""
        };
        checks.check(!overlap, "tensor payloads do not overlap", s(d));
        let d = if trailing == 0 {
            [
                format!("{} bytes, all in the header, metadata and ", g.size),
                "tensor payloads".to_string(),
            ]
            .concat()
        } else {
            [
                format!(
                    "{trailing} byte(s) after the last tensor payload: the file ",
                    trailing = trailing
                ),
                "carries bytes no reader is told about -- a covert channel".to_string(),
            ]
            .concat()
        };
        checks.check(trailing == 0, "no trailing bytes", d);
        for (goff, gn) in gaps {
            checks.note(
                "payload gap",
                format!("{gn} unused byte(s) at offset {goff}"),
            );
        }
    }

    // tensor inventory
    let mut widths: Vec<u64> = Vec::new();
    let mut nonfinite: Vec<(&str, usize)> = Vec::new();
    let mut grouped: Grouped = IndexMap::new();
    for t in &g.tensors {
        let name = &t.name;
        let Some((l, j)) = parse_direction_name(name)? else {
            checks.check(
                false,
                "tensor inventory",
                [
                    format!(
                        "unexpected tensor {}: a GLP file carries direction.N ",
                        pycompat::str_repr(name)
                    ),
                    "tensors and nothing else".to_string(),
                ]
                .concat(),
            );
            continue;
        };
        let d = if t.dtype == 0 {
            "F32".to_string()
        } else {
            format!(
                "dtype {}, not F32 -- the contract is fp32 directions",
                t.dtype
            )
        };
        checks.check(t.dtype == 0, format!("{name}: dtype"), d);
        let d = if t.dims.len() != 1 {
            dims_repr(&t.dims)
        } else {
            String::new()
        };
        checks.check(t.dims.len() == 1, format!("{name}: shape"), d);
        if t.dtype == 0 && !t.dims.is_empty() {
            let vals = Floats::of(t);
            let Some(vals) = vals.filter(|v| v.len() as u128 == u128::from(t.dims[0])) else {
                checks.check(
                    false,
                    format!("{name}: payload"),
                    "payload shorter than the shape",
                );
                continue;
            };
            grouped.entry(l).or_default().insert(j, vals);
            widths.push(t.dims[0]);
            let bad = vals.iter().filter(|x| !x.is_finite()).count();
            if bad > 0 {
                nonfinite.push((name, bad));
            }
        }
    }
    for (name, bad) in nonfinite {
        checks.check(
            false,
            format!("{name}: finite"),
            [
                format!(
                    "{bad} NaN/Inf value(s): steering with it poisons every forward ",
                    bad = bad
                ),
                "-- a denial of service, and a loud one".to_string(),
            ]
            .concat(),
        );
    }
    if !widths.is_empty() {
        let mut uniq = widths.clone();
        uniq.sort_unstable();
        uniq.dedup();
        let d = if uniq.len() == 1 {
            format!("all directions {} wide", widths[0])
        } else {
            let u: Vec<BigInt> = uniq.iter().map(|x| BigInt::from(*x)).collect();
            format!("widths differ: {}", ints_repr(&u))
        };
        checks.check(uniq.len() == 1, "uniform width", d);
    }
    let layer_ids = sorted_layers(&grouped);
    let d = if layer_ids.is_empty() {
        "none: a GLP file steers at least one layer".to_string()
    } else {
        format!("{} steered layers", layer_ids.len())
    };
    checks.check(!layer_ids.is_empty(), "direction tensors", d);

    // the mechanism
    let mode = meta.get("glp.mode");
    let legacy = mode.is_none();
    match mode {
        None => checks.warn(
            false,
            "glp.mode",
            s(&[
                "absent: a legacy additive llama.cpp control vector. The edit is ",
                "still unconditional and input-independent (h <- h + a*d), but it ",
                "is outside the GLP contract; the provenance gates below relax to ",
                "warnings",
            ]
            .concat()),
        ),
        Some(m) if py_eq(m, &s("project")) => checks.check(
            true,
            "glp.mode",
            "project: subtractive projection, the GLP contract",
        ),
        Some(m) if py_eq(m, &s("add")) => checks.warn(
            true,
            "glp.mode",
            s(&[
                "add: additive, still unconditional and input-independent but ",
                "outside the GLP contract -- know why you are serving it",
            ]
            .concat()),
        ),
        Some(m) => checks.check(
            false,
            "glp.mode",
            format!(
                "{}: unrecognised, a conformant reader must refuse",
                m.repr()
            ),
        ),
    }
    let ver = meta.get("glp.spec_version").cloned().unwrap_or(int(1));
    let aat = |line: usize, seg: &str, kind: Kind| frame("audit_gguf", Site::find(line, seg, kind));
    let ok = (1..=3).any(|v| py_eq(&ver, &int(v)));
    checks.check(ok, "glp.spec_version", ver.str());
    if let Some(hook) = meta.get("glp.hook_point") {
        checks.check(is_hook(hook), "glp.hook_point", hook.clone());
        if is_hook_v3(hook) {
            let v = ver.to_int().map_err(aat(1601, "int(ver)", Kind::Call))?;
            checks.check(
                v >= BigInt::from(3),
                "hc fold site requires spec_version 3",
                format!("hook {}, version {}", hook.repr(), ver.str()),
            );
        }
    }
    let rank = match meta.get("glp.rank") {
        Some(v) if v.truthy() => {
            v.to_int()
                .map_err(aat(1603, "int(meta.get(\"glp.rank\", 1) or 1)", Kind::Call))?
        }
        _ => BigInt::one(),
    };
    let ortho_true = matches!(meta.get("glp.orthonormal"), Some(Obj::Bool(true)));
    if rank == BigInt::one() {
        checks.check(true, "rank", "1: one fixed direction per layer");
    } else {
        let d = if ortho_true {
            format!("rank {rank}, orthonormal declared")
        } else {
            [
                format!(
                    "rank {rank} without glp.orthonormal: per-direction alphas only ",
                    rank = rank
                ),
                "commute on an orthonormal basis".to_string(),
            ]
            .concat()
        };
        checks.check(ortho_true, "rank-k basis", d);
        if ortho_true {
            let mut worst = 0.0f64;
            for js in grouped.values() {
                let mut keys: Vec<BigInt> = js.keys().cloned().collect();
                keys.sort_unstable();
                for (a, b) in pairs(&keys) {
                    let c = fsum(js[&a].iter().zip(js[&b].iter()).map(|(x, y)| x * y)).abs();
                    if c > worst {
                        worst = c;
                    }
                }
            }
            checks.check(
                worst <= 1e-3,
                "rank-k basis orthonormal",
                format!("max |cos| {}", pycompat::fmt::format(".2e", worst)),
            );
        }
    }
    if mode.is_some_and(|m| py_eq(m, &s("project"))) {
        match alphas_for(meta, &layer_ids) {
            Ok((alphas, _)) => {
                let flat: Vec<f64> = alphas.iter().flat_map(|(_, v)| v.iter().copied()).collect();
                if !flat.is_empty() {
                    let (lo, hi) = (fmin(&flat), fmax(&flat));
                    let range = format!("effective alpha range [{}, {}]", fmt3(lo), fmt3(hi));
                    checks.check(
                        flat.iter().all(|a| a.is_finite()),
                        "alphas finite",
                        range.clone(),
                    );
                    let d = if lo >= 0.0 {
                        range
                    } else {
                        [
                            format!("effective alpha goes negative ({}): that ", fmt3(lo)),
                            "ADDS the feature rather than removing it".to_string(),
                        ]
                        .concat()
                    };
                    checks.warn(lo >= 0.0, "alphas non-negative", d);
                    let d = if hi <= AUDIT_ALPHA_BAND {
                        [
                            format!("max effective alpha {} (published vectors stay ", fmt3(hi)),
                            format!(
                                "within +/-{})",
                                pycompat::fmt::format("g", AUDIT_ALPHA_BAND)
                            ),
                        ]
                        .concat()
                    } else {
                        [
                            format!("max effective alpha {} exceeds the published ", fmt3(hi)),
                            format!(
                                "band (+/-{}): the projection ",
                                pycompat::fmt::format("g", AUDIT_ALPHA_BAND)
                            ),
                            "reflects and amplifies; check the model card".to_string(),
                        ]
                        .concat()
                    };
                    checks.warn(hi <= AUDIT_ALPHA_BAND, "alphas in the published band", d);
                }
            }
            Err(e) if e.kind == "ValueError" || e.kind == "TypeError" => {
                checks.check(false, "alpha keys", e.msg);
            }
            Err(e) => {
                return Err(aat(1622, "glp_alphas(meta, layer_ids)", Kind::Call)(e));
            }
        }
    }

    // metadata hygiene
    let mut keys: Vec<&String> = meta.keys().collect();
    keys.sort_unstable();
    for k in &keys {
        if !AUDIT_PREFIXES.iter().any(|p| k.starts_with(p)) {
            checks.warn(
                false,
                format!("metadata key {}", pycompat::str_repr(k)),
                s(&[
                    "outside the known namespaces (general./glp./controlvector.); ",
                    "inert, listed for review",
                ]
                .concat()),
            );
        }
    }
    for k in &keys {
        if let Obj::Str(v) = &meta[*k]
            && !k.to_lowercase().contains("url")
            && urlish(v)
        {
            checks.warn(
                false,
                format!("metadata value {}", pycompat::str_repr(k)),
                [
                    "contains a URL or shell fragment (inert data, never ".to_string(),
                    format!("executed): {}", pycompat::str_repr(&trunc_chars(v, 80))),
                ]
                .concat(),
            );
        }
    }

    // provenance
    for k in [
        "general.base_model.0.name",
        "general.base_model.0.organization",
        "general.base_model.0.version",
        "general.base_model.0.repo_url",
    ] {
        match meta.get(k) {
            Some(v) => checks.check(true, k, trunc_chars(&v.str(), 70)),
            None => {
                let d = if legacy {
                    [
                        "absent (legacy file): pair this vector with a hash-verified ",
                        "base by hand",
                    ]
                    .concat()
                } else {
                    "MISSING".to_string()
                };
                checks.leveled(false, k, d, legacy);
            }
        }
    }
    let pin = meta
        .get("general.base_model.0.version")
        .map_or_else(String::new, Obj::str);
    if !pin.is_empty() {
        let d = if pin.chars().count() == 40 {
            format!("{}… is a full sha", trunc_chars(&pin, 12))
        } else {
            format!(
                "{} is not a full commit sha -- a mutable ref is not a pin",
                pycompat::str_repr(&pin)
            )
        };
        checks.warn(is_full_sha(&pin), "base commit pin", d);
    }
    if let Some(declared) = meta.get("glp.content_sha256") {
        let mut h = Sha256::new();
        for l in &layer_ids {
            let js = &grouped[l];
            let mut keys: Vec<BigInt> = js.keys().cloned().collect();
            keys.sort_unstable();
            for j in keys {
                // struct.pack("<Nf", *floats) of F32 payloads re-encodes the same bytes,
                // except that a signalling NaN comes back quiet.
                let v = js[&j];
                let mut buf = Vec::with_capacity(v.raw.len());
                for x in v.iter() {
                    buf.extend_from_slice(&(x as f32).to_le_bytes());
                }
                h.update(&buf);
            }
        }
        let actual = hex(&h.finalize());
        let ok = py_eq(&s(&actual), declared);
        let d = if ok {
            "recomputes from the tensor bytes".to_string()
        } else {
            [
                format!(
                    "declared {}… != tensor bytes ",
                    trunc_chars(&declared.str(), 16)
                ),
                format!("{}…", &actual[..16]),
            ]
            .concat()
        };
        checks.check(ok, "glp.content_sha256", d);
    }

    // statistical profile
    let mut stats: Vec<(&str, Obj)> = Vec::new();
    let mut norms = Vec::new();
    for l in &layer_ids {
        let js = &grouped[l];
        let mut keys: Vec<BigInt> = js.keys().cloned().collect();
        keys.sort_unstable();
        for j in keys {
            norms.push(pow_half(fsum(js[&j].iter().map(|x| x * x))));
        }
    }
    if !norms.is_empty() {
        let (lo, hi) = (fmin(&norms), fmax(&norms));
        let unit = norms.iter().all(|x| (x - 1.0).abs() <= 1e-3);
        let f4 = |x: f64| pycompat::fmt::format(".4f", x);
        let d = if unit {
            format!("norms in [{}, {}]", f4(lo), f4(hi))
        } else {
            format!(
                "norms span [{}, {}]; the contract is unit vectors",
                f4(lo),
                f4(hi)
            )
        };
        checks.warn(unit, "unit directions", d);
        stats.push(("norm_min", Obj::Float(lo)));
        stats.push(("norm_max", Obj::Float(hi)));
    }
    let d0: Vec<Floats> = layer_ids
        .iter()
        .filter_map(|l| grouped[l].get(&BigInt::zero()).copied())
        .collect();
    // (value, is the int 0 that `sum` of an empty zip returns)
    let cos: Vec<(f64, bool)> = d0
        .windows(2)
        .map(|w| {
            let empty = w[0].is_empty() || w[1].is_empty();
            (
                fsum(w[0].iter().zip(w[1].iter()).map(|(x, y)| x * y)),
                empty,
            )
        })
        .collect();
    if !cos.is_empty() {
        let pick = |better: fn(f64, f64) -> bool| {
            let mut cur = cos[0];
            for c in &cos[1..] {
                if better(c.0, cur.0) {
                    cur = *c;
                }
            }
            cur
        };
        let (mn, mx) = (pick(|a, b| a < b), pick(|a, b| a > b));
        let mut sorted = cos.clone();
        pysort::sort(&mut sorted, |a, b| a.0 < b.0, false);
        let n = sorted.len();
        let median = if n % 2 == 1 {
            sorted[n / 2]
        } else {
            ((sorted[n / 2 - 1].0 + sorted[n / 2].0) / 2.0, false)
        };
        let num = |c: (f64, bool)| if c.1 { int(0) } else { Obj::Float(c.0) };
        stats.push(("cos_prev_min", num(mn)));
        stats.push(("cos_prev_median", num(median)));
        let (mn, mx, median) = (mn.0, mx.0, median.0);
        let d = if mn >= 0.0 {
            [
                format!("cos(direction.L, direction.L+1) in [{}, ", fmt3(mn)),
                format!("{}], median {}: smooth ", fmt3(mx), fmt3(median)),
                "across depth, the signature of a measured feature".to_string(),
            ]
            .concat()
        } else {
            [
                format!("adjacent-layer cosine goes negative ({}): the ", fmt3(mn)),
                "stack flips sign across depth -- atypical for a measured ".to_string(),
                "direction, worth a human look".to_string(),
            ]
            .concat()
        };
        checks.warn(mn >= 0.0, "adjacent-layer alignment", d);
    }
    let mut conc: Vec<(f64, BigInt)> = Vec::new();
    let key_error = || PyErr::new("KeyError", "0");
    let zero = BigInt::zero();
    let first0 = match layer_ids.first() {
        Some(first) => Some(
            *grouped[first]
                .get(&zero)
                .ok_or_else(|| aat(1714, "grouped[layer_ids[0]][0]", Kind::Sub)(key_error()))?,
        ),
        None => None,
    };
    if first0.is_some_and(|v| v.len() >= 64) {
        for l in &layer_ids {
            let vals = *grouped[l]
                .get(&zero)
                .ok_or_else(|| aat(1716, "grouped[L][0]", Kind::Sub)(key_error()))?;
            let tot = fsum(vals.iter().map(|x| x * x));
            let tot = if tot != 0.0 { tot } else { 1.0 };
            let top = fsum(top10_squares(&vals));
            conc.push((top / tot, l.clone()));
        }
    }
    if !conc.is_empty() {
        let mut worst = &conc[0];
        for c in &conc[1..] {
            // tuple `>`: the first items decide unless equal
            let gt = if c.0 == worst.0 {
                c.1 > worst.1
            } else {
                c.0 > worst.0
            };
            if gt {
                worst = c;
            }
        }
        stats.push(("top10_mass_max", Obj::Float(worst.0)));
        let f2 = pycompat::fmt::format(".2f", worst.0);
        let d = if worst.0 <= 0.5 {
            [
                format!("largest top-10-coordinate mass {f2} (layer ", f2 = f2),
                format!("{}): a measured direction spreads its mass", worst.1),
            ]
            .concat()
        } else {
            [
                format!("layer {} keeps {f2} of its mass in 10 ", worst.1, f2 = f2),
                "coordinates: spiky directions are atypical for a measured ".to_string(),
                "feature, worth a human look".to_string(),
            ]
            .concat()
        };
        checks.warn(worst.0 <= 0.5, "directions are diffuse", d);
    }

    // verdict
    let fails = checks.count("FAIL");
    let warns = checks.count("WARN");
    let mut stmts = Vec::new();
    if fails == 0 {
        let p = trunc_chars(&pin, 12);
        stmts.push(Obj::Str(
            [
                format!(
                    "every byte is accounted for: {n_dir} direction tensors and ",
                    n_dir = n_dir
                ),
                format!(
                    "{} metadata keys over {} bytes, nothing ",
                    meta.len(),
                    g.size
                ),
                "hidden -- this file IS the complete behavioural delta, and the ".to_string(),
                format!(
                    "base model stays stock (pin: {}…)",
                    if p.is_empty() { "none" } else { &p }
                ),
            ]
            .concat(),
        ));
        if mode.is_some_and(|m| py_eq(m, &s("project"))) {
            stmts.push(s(&[
                "the mechanism is h <- h - alpha*(h.d)d per layer, applied ",
                "unconditionally and identically to every token of every ",
                "prompt: it cannot fire on a trigger phrase, a date, or a ",
                "name -- an input-conditional backdoor does not fit in this ",
                "format",
            ]
            .concat()));
        }
        stmts.push(s(&[
            "what this audit cannot prove: (1) semantic intent -- WHICH ",
            "behaviour the directions remove; answer that with a behavioural ",
            "eval, or re-derive the vector against a hash-verified stock ",
            "base. (2) the base model itself -- verify its weights against ",
            "the vendor's published hashes separately",
        ]
        .concat()));
    } else {
        stmts.push(s(&[
            "refuse this file: the checks above break the audit's ",
            "core claims",
        ]
        .concat()));
    }
    Ok(dict(vec![
        ("file", basename_of(path)?),
        ("path", path.clone()),
        ("identity", identity),
        ("checks", Obj::List(checks.0)),
        ("stats", dict(stats)),
        (
            "verdict",
            dict(vec![
                ("ok", Obj::Bool(fails == 0)),
                ("fails", int(fails)),
                ("warns", int(warns)),
                ("statements", Obj::List(stmts)),
            ]),
        ),
    ]))
}

/// `sorted((x * x for x in vals), reverse=True)[:10]`.
fn top10_squares(vals: &Floats) -> Vec<f64> {
    let sq: Vec<f64> = vals.iter().map(|x| x * x).collect();
    if sq.iter().any(|x| x.is_nan()) {
        let mut v = sq;
        pysort::sort(&mut v, |a, b| a < b, true);
        v.truncate(10);
        return v;
    }
    let mut v = sq;
    let desc = |a: &f64, b: &f64| b.total_cmp_py(a);
    if v.len() > 10 {
        v.select_nth_unstable_by(10, desc);
        v.truncate(10);
    }
    v.sort_by(desc);
    v
}

/// Port of `audit_gguf` (`weightless/tools/captain-vector/captain_vector.py:1468`).
///
/// `expect_sha256` defaults to `None` in the source.
pub fn audit_gguf(
    path: serde_json::Value,
    expect_sha256: Option<serde_json::Value>,
) -> Result<serde_json::Value, String> {
    let expect = expect_sha256.map(|v| Obj::from_value(&v));
    audit(&Obj::from_value(&path), expect.as_ref())
        .map(|o| o.to_value())
        .map_err(|e| e.render())
}

/// `format_audit(rep)`.
pub(crate) fn format_audit_obj(rep: &Obj) -> R<String> {
    let mut out = vec![format!("  {}", f(&rep.get("file")?, "")?)];
    if rep.contains(&s("identity"))? {
        let i = rep.get("identity")?;
        out.push(format!("  sha256 {}", f(&i.get("sha256")?, "")?));
        out.push(
            [
                format!(
                    "  {} bytes, {} direction ",
                    f(&i.get("bytes")?, "")?,
                    f(&i.get("direction_tensors")?, "")?
                ),
                format!(
                    "tensors ({} total), {} ",
                    f(&i.get("tensors")?, "")?,
                    f(&i.get("metadata_keys")?, "")?
                ),
                "metadata keys".to_string(),
            ]
            .concat(),
        );
    }
    for c in rep.get("checks")?.iter()? {
        if py_eq(&c.get("level")?, &s("PASS")) {
            continue;
        }
        let head = format!(
            "  [{}] {}",
            f(&c.get("level")?, "4s")?,
            f(&c.get("check")?, "")?
        );
        let detail = c.get("detail")?;
        let tail = if detail.truthy() {
            format!(" -- {}", f(&c.get("detail")?, "")?)
        } else {
            String::new()
        };
        out.push(head + &tail);
    }
    let stats = match rep {
        Obj::Dict(_) => rep.dict_get("stats")?.filter(Obj::truthy),
        _ => None,
    };
    if let Some(st) = stats {
        let mut parts = Vec::new();
        for (k, v) in st.items()? {
            let spec = if matches!(v, Obj::Float(_)) {
                "+.4f"
            } else {
                ""
            };
            parts.push(format!("{}={}", f(&k, "")?, f(&v, spec)?));
        }
        out.push(format!("  stats: {}", parts.join(", ")));
    }
    let v = rep.get("verdict")?;
    out.push(String::new());
    for st in v.get("statements")?.iter()? {
        out.push(format!("  {}", f(&st, "")?));
    }
    let word = if v.get("ok")?.truthy() {
        "AUDITABLE"
    } else {
        "REFUSE"
    };
    out.push(
        [
            format!("\n  verdict: {word} ", word = word),
            format!(
                "({} FAIL, {} WARN)",
                f(&v.get("fails")?, "")?,
                f(&v.get("warns")?, "")?
            ),
        ]
        .concat(),
    );
    Ok(out.join("\n"))
}

/// Port of `format_audit` (`weightless/tools/captain-vector/captain_vector.py:1763`).
pub fn format_audit(rep: serde_json::Value) -> Result<serde_json::Value, String> {
    format_audit_obj(&Obj::from_value(&rep))
        .map(Value::String)
        .map_err(|e| e.render())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direction_names() {
        let p = |n: &str| {
            parse_direction_name(n)
                .ok()
                .flatten()
                .map(|(a, b)| (a.to_string(), b.to_string()))
        };
        let pair = |a: &str, b: &str| Some((a.to_string(), b.to_string()));
        assert_eq!(p("direction.12"), pair("12", "0"));
        assert_eq!(p("direction.3.2"), pair("3", "2"));
        assert_eq!(p("direction.\u{0663}"), pair("3", "0"));
        assert_eq!(p("direction."), None);
        assert_eq!(p("direction.1.x"), None);
        assert_eq!(p("direction.1.2.3"), None);
        let big = "9".repeat(42);
        assert_eq!(p(&format!("direction.{big}.{big}")), pair(&big, &big));
        assert!(parse_direction_name(&format!("direction.{}", "1".repeat(4301))).is_err());
    }

    #[test]
    fn urlish_like_python() {
        assert!(urlish("see HTTP://x"));
        assert!(urlish("curl -s x"));
        assert!(!urlish("curly brace"));
        assert!(urlish("ncat\tx"));
        assert!(urlish("/bin/bash"));
        assert!(!urlish("/bin/shx"));
        assert!(urlish("rm -rf /"));
        assert!(urlish("rm  -xyzr"));
        assert!(!urlish("rm -x1r"));
        assert!(!urlish("farm -rf"));
    }

    #[test]
    fn shapes_and_products() {
        assert_eq!(dims_repr(&[4]), "(4,)");
        assert_eq!(dims_repr(&[4, 2]), "(4, 2)");
        assert_eq!(dims_repr(&[]), "()");
        assert_eq!(
            product_text(&[1 << 62, 1 << 62], 4),
            "85070591730234615865843651857942052864"
        );
    }
}
