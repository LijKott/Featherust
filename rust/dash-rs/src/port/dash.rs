//! The dash.py logic shared by the exported functions (`port.rs`) and the command (`cli`).

use super::http;
use super::obj::{
    self, Num, P, R, py_add, py_cmp, py_div, py_eq, py_int, py_max, py_mul, py_sub, py_sum,
};
use pycompat::traceback::{self as tb, Kind, Site};
use serde_json::Value;

/// dash.py's path, as Python names it in tracebacks (`__file__` under the toolkit root).
pub fn dash_py() -> String {
    pycompat::root()
        .join("scripts")
        .join("dash.py")
        .to_string_lossy()
        .into_owned()
}

/// The innermost frame of an exception dash.py raises at `line` (in function `func`), the
/// failing expression being the `nth` occurrence of `seg` on that line.
pub fn raised(e: String, func: &str, line: usize, seg: &str, kind: Kind, nth: usize) -> String {
    tb::at(e, &dash_py(), func, Site::find(line, seg, kind).nth(nth))
}

/// An outer frame: added only when the frames inside it are known (otherwise the error
/// keeps no frames and is reported without them).
pub fn through(e: String, func: &str, line: usize, seg: &str, kind: Kind) -> String {
    if tb::frames(&e).is_empty() {
        e
    } else {
        tb::at(e, &dash_py(), func, Site::find(line, seg, kind))
    }
}

pub const SPARK: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
pub const HIST: i64 = 60;
pub const WINDOW: f64 = 30.0;
pub const LONG_WINDOW: f64 = 300.0;
pub const WINDOWS: [f64; 4] = [10.0, 30.0, 60.0, 300.0];
pub const NA: &str = "—";

pub const PROMPT_TOK: &str = "vllm:prompt_tokens_total";
pub const GEN_TOK: &str = "vllm:generation_tokens_total";
pub const DRAFT_TOK: &str = "vllm:spec_decode_num_draft_tokens_total";
pub const ACC_TOK: &str = "vllm:spec_decode_num_accepted_tokens_total";
pub const DRAFTS: &str = "vllm:spec_decode_num_drafts_total";
pub const PER_POS: &str = "vllm:spec_decode_num_accepted_tokens_per_pos_total";
pub const CACHE_Q: &str = "vllm:prefix_cache_queries_total";
pub const CACHE_H: &str = "vllm:prefix_cache_hits_total";
pub const PREEMPT: &str = "vllm:num_preemptions_total";
pub const ITER_SUM: &str = "vllm:iteration_tokens_total_sum";
pub const ITER_CNT: &str = "vllm:iteration_tokens_total_count";
pub const KV_NAMES: [&str; 2] = ["vllm:kv_cache_usage_perc", "vllm:gpu_cache_usage_perc"];
pub const ITL_NAMES: [&str; 2] = [
    "vllm:inter_token_latency_seconds",
    "vllm:time_per_output_token_seconds",
];
pub const TTFT: &str = "vllm:time_to_first_token_seconds";
pub const E2E: &str = "vllm:e2e_request_latency_seconds";
pub const QUEUE_T: &str = "vllm:request_queue_time_seconds";
pub const PREF_T: &str = "vllm:request_prefill_time_seconds";
pub const DEC_T: &str = "vllm:request_decode_time_seconds";
pub const REQ_PROMPT: &str = "vllm:request_prompt_tokens";
pub const REQ_GEN: &str = "vllm:request_generation_tokens";
pub const SUCCESS: &str = "vllm:request_success_total";
pub const CACHE_CFG: &str = "vllm:cache_config_info";
pub const RUNNING: &str = "vllm:num_requests_running";
pub const WAITING: &str = "vllm:num_requests_waiting";

/// `SHORT`: counters rated over the short window.
pub fn short_names() -> Vec<String> {
    let mut v: Vec<String> = [
        PROMPT_TOK, GEN_TOK, DRAFT_TOK, ACC_TOK, DRAFTS, CACHE_Q, CACHE_H, PREEMPT, ITER_SUM,
        ITER_CNT,
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    v.extend(ITL_NAMES.iter().map(|n| format!("{n}_sum")));
    v
}

/// `LONG`: per-request histograms (sum/count), rated over the long window.
pub fn long_names() -> Vec<String> {
    let mut v = Vec::new();
    for n in [TTFT, E2E, QUEUE_T, PREF_T, DEC_T, REQ_PROMPT, REQ_GEN] {
        for s in ["_sum", "_count"] {
            v.push(format!("{n}{s}"));
        }
    }
    v
}

pub fn val(v: &Value) -> P {
    P::from_value(v)
}

// ------------------------------------------------------------------ palette ---

pub fn palette_p(enabled: bool) -> P {
    // "\033[<code>m" select-graphic-rendition sequences
    let codes = [
        ("r", "0"),
        ("b", "1"),
        ("d", "2"),
        ("pink", "38;5;170"),
        ("cyan", "38;5;80"),
        ("green", "32"),
        ("yellow", "33"),
        ("red", "31"),
    ];
    P::dict(codes.iter().map(|(k, code)| {
        let text = if enabled {
            format!("\x1b[{code}m")
        } else {
            String::new()
        };
        (*k, P::Str(text))
    }))
}

/// `f"{x}"`.
pub fn fs(x: &P) -> R<String> {
    x.format("")
}

pub fn gauge_p(c: &P, pct: &P) -> R<String> {
    let col = if py_cmp("<", pct, &P::Int(70))? {
        c.at("green")?
    } else if py_cmp("<", pct, &P::Int(90))? {
        c.at("yellow")?
    } else {
        c.at("red")?
    };
    Ok(format!(
        "{}{}%{}",
        fs(&col)?,
        pct.format(".0f")?,
        fs(&c.at("r")?)?
    ))
}

// ---------------------------------------------------------------- metrics ---

/// `url.rstrip("/")`.
pub fn rstrip_slash(url: &str) -> &str {
    url.trim_end_matches('/')
}

pub fn fetch_s(url: &str, timeout: f64) -> R<String> {
    let body = http::urlopen(&format!("{}/metrics", rstrip_slash(url)), None, timeout)?;
    http::decode_utf8(body)
}

/// One line against `^([a-zA-Z_:][a-zA-Z0-9_:]*)(\{[^}]*\})?\s+([0-9eE.+-]+)$`:
/// (name, labels with braces or "", value text).
fn match_line(line: &str) -> Option<(&str, &str, &str)> {
    let b = line.as_bytes();
    let first = *b.first()?;
    if !(first.is_ascii_alphabetic() || first == b'_' || first == b':') {
        return None;
    }
    let mut i = 1;
    while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_' || b[i] == b':') {
        i += 1;
    }
    let name = &line[..i];
    let mut labels = "";
    if i < b.len() && b[i] == b'{' {
        let close = line[i..].find('}')? + i;
        labels = &line[i..=close];
        i = close + 1;
    }
    let rest = &line[i..];
    let trimmed = rest.trim_start_matches(obj::is_py_space);
    if trimmed.len() == rest.len() || trimmed.is_empty() {
        return None;
    }
    if !trimmed
        .bytes()
        .all(|c| c.is_ascii_digit() || matches!(c, b'e' | b'E' | b'.' | b'+' | b'-'))
    {
        return None;
    }
    Some((name, labels, trimmed))
}

pub fn parse_metrics_p(text: &str) -> P {
    let mut out: Vec<(P, P)> = Vec::new();
    for line in obj::splitlines(text) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((name, labels, value)) = match_line(line) else {
            continue;
        };
        let Some(v) = obj::parse_float(value) else {
            continue;
        };
        if !v.is_finite() {
            continue;
        }
        let key = if labels.is_empty() {
            name.to_string()
        } else {
            format!("{name}|{}", &labels[1..labels.len() - 1])
        };
        match out
            .iter_mut()
            .find(|(k, _)| k.as_str() == Some(key.as_str()))
        {
            Some(slot) => slot.1 = P::Float(v),
            None => out.push((P::Str(key), P::Float(v))),
        }
    }
    P::Dict(out)
}

/// `series(m, name)`: (labels, value) pairs.
pub fn series_p(m: &P, name: &str) -> R<Vec<(String, P)>> {
    let mut out = Vec::new();
    let key = P::s(name);
    if m.contains(&key)? {
        out.push((String::new(), m.getitem(&key)?));
    }
    let prefix = format!("{name}|");
    for (k, v) in m.items()? {
        let starts = match &k {
            P::Str(s) => s.starts_with(&prefix),
            P::Bytes(_) => {
                return Err(obj::type_error(
                    "startswith first arg must be bytes or a tuple of bytes, not str",
                ));
            }
            other => {
                return Err(format!(
                    "AttributeError: '{}' object has no attribute 'startswith'",
                    other.type_name()
                ));
            }
        };
        if starts {
            let s = k.as_str().unwrap_or_default();
            out.push((s.chars().skip(prefix.chars().count()).collect(), v));
        }
    }
    Ok(out)
}

pub fn has_p(m: &P, name: &str) -> R<bool> {
    Ok(!series_p(m, name)?.is_empty())
}

pub fn g_p(m: &P, name: &str, default: P) -> R<P> {
    let s = series_p(m, name)?;
    if s.is_empty() {
        return Ok(default);
    }
    py_sum(&s.into_iter().map(|(_, v)| v).collect::<Vec<_>>())
}

/// `g(m, name)` as a float, for metrics `parse_metrics` built (every value a float).
pub fn gf(m: &P, name: &str) -> R<f64> {
    num_f(&g_p(m, name, P::Float(0.0))?)
}

pub fn num_f(x: &P) -> R<f64> {
    x.num()
        .ok_or_else(|| obj::type_error(format!("must be real number, not {}", x.type_name())))?
        .f()
}

pub fn gmean_p(m: &P, name: &str, default: P) -> R<P> {
    let s = series_p(m, name)?;
    if s.is_empty() {
        return Ok(default);
    }
    let n = s.len();
    let total = py_sum(&s.into_iter().map(|(_, v)| v).collect::<Vec<_>>())?;
    py_div(&total, &P::Int(n as i128))
}

/// `re.search(r'(?:^|[|,])' + re.escape(key) + r'="([^"]*)"', labels)`.
pub fn label_s(labels: &str, key: &str) -> Option<String> {
    let needle = format!("{key}=\"");
    let try_at = |start: usize| -> Option<String> {
        let rest = labels.get(start..)?;
        let after = rest.strip_prefix(needle.as_str())?;
        let close = after.find('"')?;
        Some(after[..close].to_string())
    };
    if let Some(v) = try_at(0) {
        return Some(v);
    }
    for (i, c) in labels.char_indices() {
        if (c == '|' || c == ',')
            && let Some(v) = try_at(i + 1)
        {
            return Some(v);
        }
    }
    None
}

/// `pick(m, *names)`.
pub fn pick<'a>(m: &P, names: &[&'a str]) -> R<&'a str> {
    for name in names {
        if has_p(m, name)? {
            return Ok(name);
        }
    }
    Ok(names[0])
}

/// `buckets(m, name)`: (edge, cumulative count) in insertion order.
pub fn buckets_p(m: &P, name: &str) -> R<Vec<(f64, f64)>> {
    let mut out: Vec<(f64, P)> = Vec::new();
    for (labels, v) in series_p(m, &format!("{name}_bucket"))? {
        let Some(le) = label_s(&labels, "le") else {
            continue;
        };
        let Some(edge) = obj::parse_float(&le) else {
            continue;
        };
        match out.iter_mut().find(|(k, _)| *k == edge) {
            Some(slot) => slot.1 = py_add(&slot.1, &v)?,
            None => {
                let sum = py_add(&P::Float(0.0), &v)?;
                out.push((edge, sum));
            }
        }
    }
    out.into_iter().map(|(k, v)| Ok((k, num_f(&v)?))).collect()
}

// ----------------------------------------------------------------- render ---

/// Python slice start for `[-width:]`.
fn tail_start(len: usize, width: i128) -> usize {
    let n = len as i128;
    let mut s = -width;
    if s < 0 {
        s += n;
        if s < 0 {
            s = 0;
        }
    } else if s > n {
        s = n;
    }
    s as usize
}

pub fn spark_p(vals: &P, width: i128) -> R<String> {
    if !vals.truthy() {
        return Ok(String::new());
    }
    let all = vals.iter()?;
    let v = &all[tail_start(all.len(), width)..];
    let peak = py_max(v)?;
    let peak = if peak.truthy() { peak } else { P::Float(1.0) };
    let mut out = String::new();
    for x in v {
        let scaled = py_mul(&py_div(x, &peak)?, &P::Float(7.999))?;
        let k = match py_int(&scaled)? {
            P::Int(k) => k.min(7),
            _ => 7,
        };
        let idx = if k < 0 { k + 8 } else { k };
        if !(0..8).contains(&idx) {
            return Err("IndexError: string index out of range".into());
        }
        out.push(SPARK[idx as usize]);
    }
    Ok(out)
}

/// Byte ranges of `\x1b\[[0-9;]*m` matches.
fn ansi_matches(line: &str) -> Vec<(usize, usize)> {
    let b = line.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == 0x1b && b.get(i + 1) == Some(&b'[') {
            let mut j = i + 2;
            while j < b.len() && (b[j].is_ascii_digit() || b[j] == b';') {
                j += 1;
            }
            if b.get(j) == Some(&b'm') {
                out.push((i, j + 1));
                i = j + 1;
                continue;
            }
        }
        i += 1;
    }
    out
}

pub fn visible_s(line: &str) -> usize {
    let mut n = pycompat::pystr::py_len(line);
    for (a, z) in ansi_matches(line) {
        n -= line[a..z].len();
    }
    n
}

/// `s[:k]` of a Python str (escaped surrogates count as one character).
fn take_py(s: &str, k: usize) -> String {
    pycompat::pystr::from_code_points(pycompat::pystr::code_points(s).take(k))
}

pub fn clip_s(line: &str, width: Option<i64>) -> String {
    let Some(width) = width.filter(|w| *w > 0) else {
        return line.to_string();
    };
    let width = width as usize;
    if visible_s(line) <= width {
        return line.to_string();
    }
    let mut out = String::new();
    let mut n = 0usize;
    let mut i = 0usize;
    for (a, z) in ansi_matches(line) {
        let take = take_py(&line[i..a], width - n);
        n += pycompat::pystr::py_len(&take);
        out.push_str(&take);
        out.push_str(&line[a..z]);
        i = z;
        if n >= width {
            break;
        }
    }
    if n < width {
        out.push_str(&take_py(&line[i..], width - n));
    }
    let codes = ansi_matches(&out);
    if codes.last().is_none_or(|&(a, z)| &out[a..z] != "\x1b[0m") {
        out.push_str("\x1b[0m");
    }
    out
}

fn py_abs(n: &P) -> R<P> {
    match n.num() {
        Some(Num::I(i)) => Ok(match i.checked_abs() {
            Some(a) => P::Int(a),
            None => P::big(num_traits::Signed::abs(&num_bigint::BigInt::from(i))),
        }),
        Some(Num::B(b)) => Ok(P::big(num_traits::Signed::abs(&b))),
        Some(Num::F(x)) => Ok(P::Float(x.abs())),
        None => Err(obj::type_error(format!(
            "bad operand type for abs(): '{}'",
            n.type_name()
        ))),
    }
}

pub fn human_p(n: &P) -> R<String> {
    let a = py_abs(n)?;
    for (scale, suf) in [(1e9, "B"), (1e6, "M"), (1e3, "k")] {
        if py_cmp(">=", &a, &P::Float(scale * 0.99995))? {
            let q = py_div(n, &P::Float(scale))
                .map_err(|e| raised(e, "human", 514, "n / scale", Kind::BinOp(1), 0))?;
            return Ok(format!("{}{suf}", q.format(".1f")?));
        }
    }
    n.format(".0f")
}

pub fn fmt_rate_p(n: &P) -> R<String> {
    if matches!(n, P::None) {
        return Ok(NA.into());
    }
    if py_cmp(">=", n, &P::Int(1000))? {
        human_p(n)
    } else {
        n.format(".1f")
    }
}

pub fn opt_f(x: Option<f64>) -> P {
    x.map_or(P::None, P::Float)
}

pub fn fmt_secs_p(s: &P) -> R<String> {
    if matches!(s, P::None) {
        return Ok(NA.into());
    }
    if py_cmp("<", s, &P::Int(1))? {
        Ok(format!("{}ms", py_mul(s, &P::Int(1000))?.format(".0f")?))
    } else {
        Ok(format!("{}s", s.format(".1f")?))
    }
}

pub fn fmt_pct_p(p: &P) -> R<String> {
    if matches!(p, P::None) {
        return Ok(NA.into());
    }
    Ok(format!("{}%", p.format(".0f")?))
}

fn py_mod(a: &P, b: i128) -> R<P> {
    match a.num() {
        Some(Num::I(x)) => Ok(P::Int(x.rem_euclid(b))),
        Some(Num::B(x)) => {
            use num_integer::Integer;
            Ok(P::big(x.mod_floor(&num_bigint::BigInt::from(b))))
        }
        Some(Num::F(x)) => {
            let y = b as f64;
            let m = x % y;
            Ok(P::Float(if m != 0.0 {
                if (y < 0.0) != (m < 0.0) { m + y } else { m }
            } else {
                0.0f64.copysign(y)
            }))
        }
        None => Err(obj::type_error(format!(
            "unsupported operand type(s) for %: '{}' and 'int'",
            a.type_name()
        ))),
    }
}

fn py_shr(a: &P, k: u32) -> R<P> {
    match a {
        P::Int(x) => Ok(P::Int(x >> k)),
        P::Big(x) => Ok(P::big(x >> k as usize)),
        P::Bool(b) => Ok(P::Int(i128::from(*b) >> k)),
        other => Err(obj::type_error(format!(
            "unsupported operand type(s) for >>: '{}' and 'int'",
            other.type_name()
        ))),
    }
}

pub fn fmt_ctx_p(n: &P) -> R<String> {
    if py_cmp(">=", n, &P::Int(1 << 20))? && py_eq(&py_mod(n, 1 << 20)?, &P::Int(0)) {
        return Ok(format!("{}M", py_shr(n, 20)?.str()));
    }
    if py_cmp(">=", n, &P::Int(1024))? && py_eq(&py_mod(n, 1024)?, &P::Int(0)) {
        return Ok(format!("{}k", py_shr(n, 10)?.str()));
    }
    human_p(n).map_err(|e| through(e, "fmt_ctx", 540, "human(n)", Kind::Call))
}

/// Python's float `x // y`.
fn float_floordiv(vx: f64, wx: f64) -> f64 {
    let m = vx % wx;
    let mut div = (vx - m) / wx;
    if m != 0.0 && ((wx < 0.0) != (m < 0.0)) {
        div -= 1.0;
    }
    if div != 0.0 {
        let mut fl = div.floor();
        if div - fl > 0.5 {
            fl += 1.0;
        }
        fl
    } else {
        0.0f64.copysign(vx / wx)
    }
}

/// Decimal digits of a non-negative integer divided by 60: (quotient, remainder).
fn decimal_divmod60(digits: &str) -> (String, u32) {
    let mut q = String::new();
    let mut r: u32 = 0;
    for c in digits.chars() {
        let d = c.to_digit(10).unwrap_or(0);
        let cur = r * 10 + d;
        q.push(char::from_digit(cur / 60, 10).unwrap_or('0'));
        r = cur % 60;
    }
    let q = q.trim_start_matches('0');
    (
        if q.is_empty() {
            "0".into()
        } else {
            q.to_string()
        },
        r,
    )
}

pub fn fmt_dur_p(seconds: &P) -> R<String> {
    // m = int(seconds // 60), as exact decimal digits
    let m: String = match seconds.num() {
        Some(Num::I(i)) => i.div_euclid(60).to_string(),
        Some(Num::B(b)) => {
            use num_integer::Integer;
            b.div_floor(&num_bigint::BigInt::from(60)).to_string()
        }
        Some(Num::F(x)) => {
            let q = float_floordiv(x, 60.0);
            if q.is_nan() {
                return Err("ValueError: cannot convert float NaN to integer".into());
            }
            if q.is_infinite() {
                return Err("OverflowError: cannot convert float infinity to integer".into());
            }
            let s = format!("{q:.0}");
            if s == "-0" { "0".into() } else { s }
        }
        None => {
            return Err(obj::type_error(format!(
                "unsupported operand type(s) for //: '{}' and 'int'",
                seconds.type_name()
            )));
        }
    };
    let negative = m.starts_with('-');
    let small = negative || m.len() < 2 || (m.len() == 2 && m.as_str() < "60");
    if small {
        return Ok(format!("{m}m"));
    }
    let (h, rem) = decimal_divmod60(&m);
    Ok(format!("{h}h{rem:02}m"))
}

/// Python `json.loads` into a [`P`].
pub fn json_loads(text: &str) -> R<P> {
    let v = pycompat::json::loads_exc(text).map_err(|e| e.text())?;
    Ok(from_pyjson(&v))
}

pub fn from_pyjson(v: &pycompat::json::PyJson) -> P {
    use pycompat::json::PyJson as J;
    match v {
        J::Null => P::None,
        J::Bool(b) => P::Bool(*b),
        J::Int(i) => P::Int(*i),
        J::BigInt(t) => P::int_text(t),
        J::Float(x) => P::Float(*x),
        J::Str(s) => P::Str(s.clone()),
        J::List(items) => P::List(items.iter().map(from_pyjson).collect()),
        J::Dict(items) => P::Dict(
            items
                .iter()
                .map(|(k, v)| (P::Str(k.clone()), from_pyjson(v)))
                .collect(),
        ),
    }
}

/// A value for `json.dumps` (`TypeError` for what JSON cannot encode).
pub fn to_pyjson(v: &P) -> R<pycompat::json::PyJson> {
    use pycompat::json::PyJson as J;
    Ok(match v {
        P::None => J::Null,
        P::Bool(b) => J::Bool(*b),
        P::Int(i) => J::Int(*i),
        P::Big(b) => J::BigInt(b.to_string()),
        P::Float(x) => J::Float(*x),
        P::Str(s) => J::Str(s.clone()),
        P::List(items) | P::Tuple(items) => {
            J::List(items.iter().map(to_pyjson).collect::<R<Vec<_>>>()?)
        }
        P::Dict(items) => {
            let mut out = Vec::new();
            for (k, v) in items {
                let key = match k {
                    P::Str(s) => s.clone(),
                    P::Int(i) => i.to_string(),
                    P::Big(b) => b.to_string(),
                    P::Float(x) => pycompat::json::float_str(*x),
                    P::Bool(true) => "true".into(),
                    P::Bool(false) => "false".into(),
                    P::None => "null".into(),
                    other => {
                        return Err(obj::type_error(format!(
                            "keys must be str, int, float, bool or None, not {}",
                            other.type_name()
                        )));
                    }
                };
                out.push((key, to_pyjson(v)?));
            }
            J::Dict(out)
        }
        other => {
            return Err(obj::type_error(format!(
                "Object of type {} is not JSON serializable",
                other.type_name()
            )));
        }
    })
}

pub fn fetch_json_p(base: &str, path: &str, timeout: f64) -> R<P> {
    let body = http::urlopen(&format!("{}{path}", rstrip_slash(base)), None, timeout)?;
    json_loads(&http::decode_utf8(body)?)
}

pub fn lane_info_p(base: &str, timeout: f64) -> P {
    let mut info: Vec<(&str, P)> = Vec::new();
    let models = (|| -> R<()> {
        let got = fetch_json_p(base, "/v1/models", timeout)?.get_str("data")?;
        let data = if got.truthy() { got } else { P::List(vec![]) };
        if data.truthy() {
            let first = data.getitem(&P::Int(0))?;
            if first.get_str("id")?.truthy() {
                info.push(("model", first.at("id")?));
            }
            if first.get_str("max_model_len")?.truthy() {
                info.push(("ctx", py_int(&first.at("max_model_len")?)?));
            }
        }
        Ok(())
    })();
    // lane_info is best-effort: every exception is swallowed, as the original does.
    drop(models);
    let version = (|| -> R<P> { fetch_json_p(base, "/version", timeout)?.get_str("version") })();
    if let Ok(ver) = version
        && ver.truthy()
    {
        info.push(("version", ver));
    }
    P::dict(info)
}

pub fn ratio_txt_p(c: &P, current: &P, base: &P) -> R<String> {
    if !base.truthy() || matches!(current, P::None) || py_cmp("<=", current, &P::Int(0))? {
        return Ok(String::new());
    }
    let ratio = py_div(current, base)
        .map_err(|e| raised(e, "ratio_txt", 579, "current / base", Kind::BinOp(7), 0))?;
    let col = if py_cmp(">=", &ratio, &P::Float(0.97))? {
        c.at("green")?
    } else if py_cmp(">=", &ratio, &P::Float(0.90))? {
        c.at("yellow")?
    } else {
        c.at("red")?
    };
    let d = fs(&c.at("d")?)?;
    let colt = fs(&col)?;
    let rt = ratio.format(".2f")?;
    Ok(format!("  {d}base {colt}{rt}×{}", fs(&c.at("r")?)?))
}

/// `time.strftime('%H:%M:%S')` in local time.
pub fn clock_hms() -> String {
    chrono::Local::now().format("%H:%M:%S").to_string()
}

/// A stable merge sort whose comparison may fail (Python's `sorted` with `<`).
fn sort_by_lt(items: Vec<P>) -> R<Vec<P>> {
    if items.len() <= 1 {
        return Ok(items);
    }
    let mut v = items;
    let right = v.split_off(v.len() / 2);
    let left = sort_by_lt(v)?;
    let right = sort_by_lt(right)?;
    let mut out = Vec::with_capacity(left.len() + right.len());
    let (mut i, mut j) = (0, 0);
    while i < left.len() && j < right.len() {
        if py_cmp("<", &right[j], &left[i])? {
            out.push(right[j].clone());
            j += 1;
        } else {
            out.push(left[i].clone());
            i += 1;
        }
    }
    out.extend_from_slice(&left[i..]);
    out.extend_from_slice(&right[j..]);
    Ok(out)
}

pub fn is_none(x: &P) -> bool {
    matches!(x, P::None)
}

/// `render(...)` over Python values.
#[expect(clippy::too_many_arguments, reason = "mirrors the original signature")]
pub fn render_p(
    target: &str,
    s: &P,
    c: &P,
    info: &P,
    width: Option<i64>,
    error: Option<&str>,
    paused: bool,
    baseline: &P,
) -> R<String> {
    let d = fs(&c.at("d")?)?;
    let r = fs(&c.at("r")?)?;
    let b = fs(&c.at("b")?)?;
    let win = format!("{}s", s.at("window_s")?.format(".0f")?);
    let mut lines: Vec<String> = Vec::new();
    let state = if paused {
        format!("  {}PAUSED{r}", fs(&c.at("yellow")?)?)
    } else {
        String::new()
    };
    let pink = fs(&c.at("pink")?)?;
    let cyan = fs(&c.at("cyan")?)?;
    let dur = fmt_dur_p(&s.at("watching_s")?)?;
    lines.push(format!(
        "{pink}{b}weightless{r} {cyan}{b}dash{r} {d}— {target} · watching {dur} · window {win} · {}{r}{state}",
        clock_hms()
    ));
    if info.truthy() {
        let mut bits: Vec<String> = Vec::new();
        if info.get_str("model")?.truthy() {
            bits.push(info.at("model")?.str());
        }
        if info.get_str("ctx")?.truthy() {
            let ctx = fmt_ctx_p(&info.at("ctx")?)
                .map_err(|e| through(e, "render", 599, "fmt_ctx(info['ctx'])", Kind::Call))?;
            bits.push(format!("ctx {ctx}"));
        }
        if info.get_str("version")?.truthy() {
            bits.push(format!("vllm {}", fs(&info.at("version")?)?));
        }
        if !bits.is_empty() {
            lines.push(format!(
                "  {d}lane{r}  {}",
                bits.join(&format!("{d} · {r}"))
            ));
        }
    }
    if let Some(err) = error.filter(|e| !e.is_empty()) {
        lines.push(format!(
            "  {}error{r}  {err}  {d}(showing last good sample){r}",
            fs(&c.at("red")?)?
        ));
    }
    lines.push(String::new());

    let base_or = if baseline.truthy() {
        baseline.clone()
    } else {
        P::Dict(vec![])
    };
    let mut pre_extra = String::new();
    if !is_none(&s.at("prefill_admitted")?) {
        pre_extra = format!(
            "  {d}admitted {} · cached {}{r}",
            fmt_rate_p(&s.at("prefill_admitted")?)?,
            fmt_pct_p(&s.at("cached_pct")?)?
        );
    }
    pre_extra.push_str(
        &ratio_txt_p(c, &s.at("prefill")?, &base_or.get_str("prefill_tps")?).map_err(|e| {
            let seg = "ratio_txt(c, s[\"prefill\"], (baseline or {}).get(\"prefill_tps\"))";
            through(e, "render", 621, seg, Kind::Call)
        })?,
    );
    let mut dec_extra = String::new();
    if !is_none(&s.at("stream_per_req")?) {
        dec_extra = format!(
            "  {d}stream {}/req{r}",
            fmt_rate_p(&s.at("stream_per_req")?)?
        );
    }
    dec_extra.push_str(
        &ratio_txt_p(c, &s.at("decode")?, &base_or.get_str("decode_tps")?).map_err(|e| {
            let seg = "ratio_txt(c, s[\"decode\"], (baseline or {}).get(\"decode_tps\"))";
            through(e, "render", 625, seg, Kind::Call)
        })?,
    );
    let empty = P::Tuple(vec![]);
    for (name, colk, k, extra, hk) in [
        ("prefill", "cyan", "prefill", &pre_extra, "_hist_pre"),
        ("decode", "pink", "decode", &dec_extra, "_hist_dec"),
    ] {
        let col = fs(&c.at(colk)?)?;
        let rate = s.at(k)?;
        let now = s.at(&format!("{k}_now"))?;
        let peak = s.at(&format!("{k}_peak"))?;
        let avg = s.at(&format!("avg_{k}"))?;
        let hist = s.get(&P::s(hk), empty.clone())?;
        let mut head = format!(
            "  {col}{name:<7}{r} {b}{}{r} tok/s  {d}now {}  peak {}{r}",
            P::Str(fmt_rate_p(&rate)?).format(">7")?,
            P::Str(fmt_rate_p(&now)?).format(">6")?,
            P::Str(fmt_rate_p(&peak)?).format(">6")?,
        );
        if !is_none(&avg) {
            head.push_str(&format!("  {d}avg {}{r}", fmt_rate_p(&avg)?));
        }
        head.push_str(extra);
        let sw: i128 = match width.filter(|w| *w != 0) {
            Some(w) => (i128::from(w) - visible_s(&head) as i128 - 3).max(8),
            None => i128::from(HIST),
        };
        lines.push(format!("{head}  {col}{}{r}", spark_p(&hist, sw)?));
    }
    lines.push(String::new());

    let waiting = s.at("waiting")?;
    let wait_txt = if py_cmp(">", &waiting, &P::Int(0))? {
        let kv = s.at("kv_pct")?;
        let kv = if kv.truthy() { kv } else { P::Int(0) };
        let why = if py_cmp(">=", &kv, &P::Int(90))? {
            "KV full"
        } else {
            "raise MAX_NUM_SEQS"
        };
        format!(
            "{}{}{r}  {}← QUEUED ({why}){r}",
            fs(&c.at("yellow")?)?,
            fs(&waiting)?,
            fs(&c.at("red")?)?
        )
    } else {
        fs(&waiting)?
    };
    let per_req = if !is_none(&s.at("decode_per_req")?) {
        format!(
            "  {d}decode {} tok/s/req{r}",
            fmt_rate_p(&s.at("decode_per_req")?)?
        )
    } else {
        String::new()
    };
    lines.push(format!(
        "  {d}requests{r}   running {}  waiting {wait_txt}{per_req}",
        fs(&s.at("running")?)?
    ));

    let mut engine: Vec<String> = Vec::new();
    if !is_none(&s.at("steps_per_s")?) {
        engine.push(format!("steps {}/s", s.at("steps_per_s")?.format(".1f")?));
        if !is_none(&s.at("tok_per_step")?) {
            engine.push(format!("tok/step {}", s.at("tok_per_step")?.format(".1f")?));
        }
    }
    if !is_none(&s.at("busy")?) {
        engine.push(format!(
            "busy {}%",
            py_mul(&s.at("busy")?, &P::Int(100))?.format(".0f")?
        ));
    }
    if !is_none(&s.at("preempt_total")?) {
        let rate = s.at("preempt_rate")?;
        let rate_or = if rate.truthy() { rate } else { P::Int(0) };
        let col = if py_cmp(">", &rate_or, &P::Int(0))? {
            fs(&c.at("red")?)?
        } else {
            d.clone()
        };
        let total = fs(&s.at("preempt_total")?)?;
        engine.push(format!(
            "{col}preempt {total} (+{}/s){r}{d}",
            s.at("preempt_rate")?.format(".2f")?
        ));
    }
    if !engine.is_empty() {
        lines.push(format!("  {d}engine{r}     {d}{}{r}", engine.join("   ")));
    }

    let kv = if !is_none(&s.at("kv_pct")?) {
        gauge_p(c, &s.at("kv_pct")?)?
    } else {
        NA.to_string()
    };
    let cap = if s.at("kv_capacity_tok")?.truthy() {
        let cap = human_p(&s.at("kv_capacity_tok")?)
            .map_err(|e| through(e, "render", 656, "human(s['kv_capacity_tok'])", Kind::Call))?;
        format!(" of {cap} tok")
    } else {
        String::new()
    };
    let hit = if !is_none(&s.at("cached_pct")?) {
        format!(
            "{}{}{r}",
            fs(&c.at("green")?)?,
            fmt_pct_p(&s.at("cached_pct")?)?
        )
    } else {
        NA.to_string()
    };
    let life = if !is_none(&s.at("cache_hit_life_pct")?) {
        format!(
            "  {d}lifetime {}{r}",
            fmt_pct_p(&s.at("cache_hit_life_pct")?)?
        )
    } else {
        String::new()
    };
    lines.push(format!(
        "  {d}kv cache{r}   {kv} used{cap}    {d}prefix hit{r} {hit}{life}"
    ));
    let p50 = fmt_secs_p(&s.at("ttft_p50")?)?;
    let p90 = fmt_secs_p(&s.at("ttft_p90")?)?;
    let mean = fmt_secs_p(&s.at("ttft_mean")?)?;
    let tlife = fmt_secs_p(&s.at("ttft_life")?)?;
    lines.push(format!(
        "  {d}ttft{r}       p50 {p50}  p90 {p90}  mean {mean}   {d}lifetime {tlife} (incl. queue wait){r}"
    ));
    let mut all_phases = true;
    for k in ["queue_s", "prefill_s", "decode_s"] {
        if is_none(&s.at(k)?) {
            all_phases = false;
            break;
        }
    }
    if all_phases {
        let e2e = if !is_none(&s.at("e2e_s")?) {
            format!("   {d}e2e {}{r}", fmt_secs_p(&s.at("e2e_s")?)?)
        } else {
            String::new()
        };
        lines.push(format!(
            "  {d}lifecycle{r}  queue {} → prefill {} → decode {}{e2e}   {d}per request{r}",
            fmt_secs_p(&s.at("queue_s")?)?,
            fmt_secs_p(&s.at("prefill_s")?)?,
            fmt_secs_p(&s.at("decode_s")?)?
        ));
    }
    if !is_none(&s.at("req_prompt_tok")?) || !is_none(&s.at("req_gen_tok")?) {
        lines.push(format!(
            "  {d}request{r}    prompt {} tok   gen {} tok   {d}mean, finished requests{r}",
            fmt_rate_p(&s.at("req_prompt_tok")?)?,
            fmt_rate_p(&s.at("req_gen_tok")?)?
        ));
    }
    if s.at("spec")?.truthy() {
        let pos = s
            .at("per_pos_pct")?
            .iter()?
            .iter()
            .map(|p| p.format(".0f"))
            .collect::<R<Vec<_>>>()?
            .join(" ");
        let acc_len = if !is_none(&s.at("accept_len")?) {
            format!("   acc.len {}", s.at("accept_len")?.format(".2f")?)
        } else {
            String::new()
        };
        let step = if !is_none(&s.at("ms_per_step")?) {
            format!("   step {}ms", s.at("ms_per_step")?.format(".1f")?)
        } else {
            String::new()
        };
        let green = fs(&c.at("green")?)?;
        let acc = fmt_pct_p(&s.at("accept_pct")?)?;
        let draft = fmt_rate_p(&s.at("draft_rate")?)?;
        let accepted = fmt_rate_p(&s.at("accepted_rate")?)?;
        lines.push(format!(
            "  {d}spec dec{r}   accept {green}{acc}{r}{acc_len}{step}   draft {draft} → accepted {accepted} tok/s   {d}per-pos {pos}{r}"
        ));
    }
    lines.push(String::new());
    let done = s.at("done")?;
    let values: Vec<P> = match &done {
        P::Dict(items) => items.iter().map(|(_, v)| v.clone()).collect(),
        other => {
            return Err(format!(
                "AttributeError: '{}' object has no attribute 'values'",
                other.type_name()
            ));
        }
    };
    let total = fs(&py_sum(&values)?)?;
    let pairs: Vec<P> = done
        .items()?
        .into_iter()
        .map(|(k, v)| P::Tuple(vec![k, v]))
        .collect();
    let mut parts = Vec::new();
    for pair in sort_by_lt(pairs)? {
        if let P::Tuple(kv) = pair {
            parts.push(format!("{} {}", fs(&kv[0])?, fs(&kv[1])?));
        }
    }
    lines.push(format!("  {d}done {total}  ({}){r}", parts.join(", ")));
    let pt = human_p(&s.at("prompt_total")?)?;
    let gt = human_p(&s.at("gen_total")?)?;
    let sp = human_p(&s.at("session_prompt")?)?;
    let sg = human_p(&s.at("session_gen")?)?;
    lines.push(format!(
        "  {d}tokens{r}    prompt {pt}   gen {gt}   {d}this dash: +{sp} prompt   +{sg} gen{r}"
    ));
    if !s.at("warm")?.truthy() {
        lines.push(format!("  {d}rates need a second sample{r}"));
    }
    if width.is_some_and(|w| w != 0) {
        lines = lines.iter().map(|l| clip_s(l, width)).collect();
    }
    Ok(lines.join("\n"))
}

// --------------------------------------------------------------- baseline ---

/// `os.path.expanduser(path)` for a `~/...` path.
pub fn expanduser(path: &str) -> String {
    let Some(rest) = path.strip_prefix('~') else {
        return path.to_string();
    };
    let home = match pycompat::pystr::env("HOME") {
        Some(h) => h,
        None => match std::env::home_dir() {
            Some(h) => pycompat::pystr::from_os(h.as_os_str()),
            None => return path.to_string(),
        },
    };
    let home = home.trim_end_matches('/');
    let out = format!("{home}{rest}");
    if out.is_empty() { "/".into() } else { out }
}

pub fn baseline_file() -> String {
    match pycompat::pystr::env("WEIGHTLESS_DASH_BASELINES") {
        Some(v) if !v.is_empty() => v,
        _ => expanduser("~/.cache/weightless/dash/baselines.json"),
    }
}

/// A Python path str as the OS path `open()` and `os.*` use (`os.fsencode`).
pub fn os_path(p: &str) -> R<std::path::PathBuf> {
    pycompat::pystr::to_os(p)
        .map(std::path::PathBuf::from)
        .map_err(|m| format!("UnicodeEncodeError: {m}"))
}

pub fn baseline_key_p(info: &P) -> R<Option<String>> {
    if !info.get_str("model")?.truthy() {
        return Ok(None);
    }
    let mut parts = Vec::new();
    for k in ["model", "ctx", "version"] {
        parts.push(info.get(&P::s(k), P::s("?"))?.str());
    }
    Ok(Some(parts.join("|")))
}

pub fn load_baselines_p() -> P {
    let data = os_path(&baseline_file())
        .ok()
        .and_then(|p| std::fs::read(p).ok())
        .and_then(|b| String::from_utf8(b).ok())
        .and_then(|t| json_loads(&t).ok());
    match data {
        Some(d @ P::Dict(_)) => d,
        _ => P::Dict(vec![]),
    }
}

pub fn load_baseline_p(info: &P) -> R<P> {
    let key = baseline_key_p(info)?;
    let base = match &key {
        Some(k) => load_baselines_p().get(&P::s(k), P::None)?,
        None => P::None,
    };
    match base {
        P::Dict(mut items) => {
            let key = key.map_or(P::None, P::Str);
            match items.iter_mut().find(|(k, _)| k.as_str() == Some("key")) {
                Some(slot) => slot.1 = key,
                None => items.push((P::s("key"), key)),
            }
            Ok(P::Dict(items))
        }
        _ => Ok(P::None),
    }
}

fn split_path(p: &str) -> (&str, &str) {
    match p.rfind('/') {
        Some(i) => {
            let head = &p[..=i];
            let trimmed = head.trim_end_matches('/');
            (if trimmed.is_empty() { head } else { trimmed }, &p[i + 1..])
        }
        None => ("", p),
    }
}

/// `os.makedirs(name, exist_ok=True)`.
pub fn makedirs(name: &str) -> R<()> {
    let (mut head, mut tail) = split_path(name);
    if tail.is_empty() {
        (head, tail) = split_path(head);
    }
    if !head.is_empty() && !tail.is_empty() && !os_path(head)?.exists() {
        match makedirs(head) {
            Ok(()) => {}
            Err(e) if e.starts_with("FileExistsError") => {}
            Err(e) => return Err(e),
        }
        if tail == "." {
            return Ok(());
        }
    }
    let os_name = os_path(name)?;
    match std::fs::create_dir(&os_name) {
        Ok(()) => Ok(()),
        Err(_) if os_name.is_dir() => Ok(()),
        Err(e) => Err(http::os_error(&e, name)),
    }
}

pub fn now_secs() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64())
}

pub fn save_baseline_p(info: &P, fields: &P) -> R<String> {
    let Some(key) = baseline_key_p(info)? else {
        return Err(
            "RuntimeError: lane identity unknown (no /v1/models id) — cannot key a baseline".into(),
        );
    };
    let kept: Vec<(P, P)> = fields
        .items()?
        .into_iter()
        .filter(|(_, v)| !is_none(v))
        .collect();
    if kept.is_empty() {
        return Err("RuntimeError: no live rates to bless — run against a loaded lane".into());
    }
    let path = baseline_file();
    let (dir, _) = split_path(&path);
    if dir.is_empty() {
        return Err("FileNotFoundError: [Errno 2] No such file or directory: ''".into());
    }
    makedirs(dir)?;
    let mut all = match load_baselines_p() {
        P::Dict(items) => items,
        _ => Vec::new(),
    };
    let mut entry = vec![(P::s("saved_at"), P::Float(now_secs()))];
    for (k, v) in kept {
        match entry.iter_mut().find(|(ek, _)| py_eq(ek, &k)) {
            Some(slot) => slot.1 = v,
            None => entry.push((k, v)),
        }
    }
    match all
        .iter_mut()
        .find(|(k, _)| k.as_str() == Some(key.as_str()))
    {
        Some(slot) => slot.1 = P::Dict(entry),
        None => all.push((P::Str(key), P::Dict(entry))),
    }
    let text = pycompat::json::dumps_py_with(&to_pyjson(&P::Dict(all))?, Some(2), true, true, None);
    let tmp = format!("{path}.tmp");
    std::fs::write(os_path(&tmp)?, format!("{text}\n")).map_err(|e| http::os_error(&e, &tmp))?;
    std::fs::rename(os_path(&tmp)?, os_path(&path)?).map_err(|e| {
        format!(
            "OSError: {}: {} -> {}",
            http::errno_text(&e),
            pycompat::str_repr(&tmp),
            pycompat::str_repr(&path)
        )
    })?;
    Ok(path)
}

// ------------------------------------------------------------------- bench ---

const BENCH_SENTENCES: [&str; 8] = [
    "Throughput without latency is a number without a question.",
    "The cache holds keys and values for every token seen so far.",
    "A queue forms when the KV cache cannot admit another sequence.",
    "Prefill is parallel over positions; decode is one step per token.",
    "Speculative decoding spends draft tokens to save forward passes.",
    "A good benchmark isolates the trial from every other request.",
    "The tail of the latency distribution is where users actually live.",
    "Prefix caching turns repeated context into free context.",
];

pub fn bench_passage_s() -> String {
    (0..160)
        .map(|i| format!("Note {i}: {}", BENCH_SENTENCES[i % BENCH_SENTENCES.len()]))
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn bench_cases_v() -> Vec<(&'static str, String, i64)> {
    vec![
        (
            "short",
            "Briefly introduce yourself in two sentences.".into(),
            64,
        ),
        (
            "medium",
            "Explain how a transformer KV cache works, with a small worked example.".into(),
            256,
        ),
        (
            "long",
            concat!(
                "Write a detailed design document for a token-bucket rate limiter: ",
                "goals, architecture, edge cases, and a phased rollout plan."
            )
            .into(),
            1024,
        ),
        (
            "prefill",
            format!(
                "Summarize the following notes in one sentence.\n\n{}",
                bench_passage_s()
            ),
            32,
        ),
    ]
}

pub fn iso_counters() -> Vec<String> {
    let mut v: Vec<String> = [
        PROMPT_TOK, GEN_TOK, DRAFT_TOK, ACC_TOK, DRAFTS, PREEMPT, SUCCESS,
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    v.push(format!("{REQ_GEN}_count"));
    v.push(format!("{REQ_GEN}_sum"));
    for n in [TTFT, QUEUE_T, PREF_T, DEC_T, E2E] {
        v.push(format!("{n}_sum"));
    }
    v
}

pub fn counter_snapshot_p(m: &P) -> R<P> {
    let mut snap = Vec::new();
    for name in iso_counters() {
        let v = g_p(m, &name, P::Float(0.0))?;
        snap.push((name, v));
    }
    let finished = if has_p(m, &format!("{REQ_GEN}_count"))? {
        g_p(m, &format!("{REQ_GEN}_count"), P::Float(0.0))?
    } else {
        g_p(m, SUCCESS, P::Float(0.0))?
    };
    snap.push(("finished".to_string(), finished));
    Ok(P::dict(snap))
}

pub fn require_isolation_metrics(m: &P) -> R<()> {
    if !has_p(m, &format!("{REQ_GEN}_count"))? && !has_p(m, SUCCESS)? {
        return Err("RuntimeError: lane exposes no finished-request counters (vllm:request_generation_tokens) — bench cannot isolate trials".into());
    }
    Ok(())
}

pub fn sleep(secs: f64) {
    if secs > 0.0 && secs.is_finite() {
        std::thread::sleep(std::time::Duration::from_secs_f64(secs));
    }
}

pub fn wait_idle_p(url: &str, timeout: f64, deadline_s: f64) -> R<P> {
    let start = std::time::Instant::now();
    loop {
        let m = sample_p(url, timeout)?;
        let running = g_p(&m, RUNNING, P::Float(0.0))?;
        let waiting = g_p(&m, WAITING, P::Float(0.0))?;
        if py_eq(&running, &P::Int(0)) && py_eq(&waiting, &P::Int(0)) {
            return Ok(m);
        }
        if start.elapsed().as_secs_f64() >= deadline_s {
            return Err(format!(
                "RuntimeError: lane busy: {} running / {} waiting after {}s — bench needs the lane to itself",
                fs(&py_int(&running)?)?,
                fs(&py_int(&waiting)?)?,
                P::Float(deadline_s).format(".0f")?
            ));
        }
        sleep(1.0);
    }
}

pub fn await_counters_p(
    url: &str,
    timeout: f64,
    before: &P,
    n: i64,
    tries: i64,
    poll_s: f64,
) -> R<P> {
    for _ in 0..tries.max(0) {
        let snap = counter_snapshot_p(&sample_p(url, timeout)?)?;
        let diff = py_sub(&snap.at("finished")?, &before.at("finished")?)?;
        if py_cmp(">=", &diff, &P::Int(i128::from(n)))? {
            return Ok(snap);
        }
        sleep(poll_s);
    }
    let within = py_mul(&P::Int(i128::from(tries)), &P::Float(poll_s))?;
    Err(format!(
        "RuntimeError: metrics did not record {n} finished request(s) within {}s",
        within.format(".0f")?
    ))
}

pub fn check_isolation_p(before: &P, after: &P, n: i64, gen_tokens: &P) -> R<P> {
    let mut delta: Vec<(P, P)> = Vec::new();
    for k in before.iter()? {
        let v = py_sub(&after.getitem(&k)?, &before.getitem(&k)?)?;
        match delta.iter_mut().find(|(dk, _)| py_eq(dk, &k)) {
            Some(slot) => slot.1 = v,
            None => delta.push((k, v)),
        }
    }
    for (_, v) in &delta {
        if py_cmp("<", v, &P::Int(0))? {
            return Err(
                "RuntimeError: a counter went backwards mid-trial (engine restart?)".into(),
            );
        }
    }
    let delta = P::Dict(delta);
    let finished = delta.at("finished")?;
    if !py_eq(&finished, &P::Int(i128::from(n))) {
        return Err(format!(
            "RuntimeError: request counters do not isolate the trial: expected {n} finished, counted {} — other traffic on the lane?",
            finished.format("g")?
        ));
    }
    let gen_d = delta.at(GEN_TOK)?;
    if !py_eq(&gen_d, gen_tokens) {
        return Err(format!(
            "RuntimeError: generation counter does not isolate the trial: expected {} tokens, counted {}",
            gen_tokens.format("g")?,
            gen_d.format("g")?
        ));
    }
    Ok(delta)
}

/// `chat_completion(...)`: (usage, wall seconds).
pub fn chat_completion_p(
    base: &str,
    model: &str,
    content: &str,
    max_tokens: i64,
    temperature: f64,
    timeout: f64,
) -> R<(P, f64)> {
    let payload = P::dict([
        ("model", P::s(model)),
        (
            "messages",
            P::List(vec![P::dict([
                ("role", P::s("user")),
                ("content", P::s(content)),
            ])]),
        ),
        ("max_tokens", P::Int(i128::from(max_tokens))),
        ("temperature", P::Float(temperature)),
        ("top_p", P::Float(1.0)),
    ]);
    let data = pycompat::json::dumps_py(&to_pyjson(&payload)?, None);
    let url = format!("{}/v1/chat/completions", rstrip_slash(base));
    let t0 = std::time::Instant::now();
    let body = http::urlopen(&url, Some((data.as_bytes(), "application/json")), timeout)?;
    let body = json_loads(&http::decode_utf8(body)?)?;
    let usage = body.get_str("usage")?;
    let usage = if usage.truthy() {
        usage
    } else {
        P::Dict(vec![])
    };
    if !usage.contains(&P::s("completion_tokens"))? {
        return Err(
            "RuntimeError: chat response carried no usage block — cannot isolate the trial".into(),
        );
    }
    Ok((usage, t0.elapsed().as_secs_f64()))
}

fn or_none(x: P) -> P {
    if x.truthy() { x } else { P::None }
}

pub fn trial_row_p(label: &str, usage: &P, wall: f64, delta: &P) -> R<P> {
    let comp = usage.at("completion_tokens")?;
    let prompt = usage.get(&P::s("prompt_tokens"), P::Int(0))?;
    let decode_s = or_none(delta.at(&format!("{DEC_T}_sum"))?);
    let prefill_s = or_none(delta.at(&format!("{PREF_T}_sum"))?);
    let drafts = delta.at(DRAFTS)?;
    let ttft = or_none(delta.at(&format!("{TTFT}_sum"))?);
    let queue = or_none(delta.at(&format!("{QUEUE_T}_sum"))?);
    let e2e = or_none(delta.at(&format!("{E2E}_sum"))?);
    let decode_tps = if decode_s.truthy() {
        py_div(&comp, &decode_s)?
    } else {
        P::None
    };
    let prompt_tps = if prefill_s.truthy() {
        py_div(&prompt, &prefill_s)?
    } else {
        P::None
    };
    let accept = if py_cmp(">", &delta.at(DRAFT_TOK)?, &P::Int(0))? {
        py_mul(
            &py_div(&delta.at(ACC_TOK)?, &delta.at(DRAFT_TOK)?)?,
            &P::Int(100),
        )?
    } else {
        P::None
    };
    let tok_per_step = if py_cmp(">", &drafts, &P::Int(0))? {
        py_div(&comp, &drafts)?
    } else {
        P::None
    };
    let ms = if decode_s.truthy() && py_cmp(">", &drafts, &P::Int(0))? {
        py_div(&py_mul(&P::Int(1000), &decode_s)?, &drafts)?
    } else {
        P::None
    };
    Ok(P::dict([
        ("label", P::s(label)),
        ("prompt_tokens", prompt),
        ("completion_tokens", comp),
        ("wall_s", P::Float(pycompat::fmt::round_half_even(wall, 3))),
        ("ttft_s", ttft),
        ("queue_s", queue),
        ("prefill_s", prefill_s),
        ("decode_s", decode_s),
        ("e2e_s", e2e),
        ("decode_tps", decode_tps),
        ("prompt_tps", prompt_tps),
        ("accept_pct", accept),
        ("tok_per_step", tok_per_step),
        ("ms_per_step", ms),
    ]))
}

/// The bench settings `run_trial` and `run_wave` read from the parsed arguments.
#[derive(Clone, Debug)]
pub struct BenchArgs {
    pub url: String,
    pub timeout: f64,
    pub idle_timeout: f64,
    pub request_timeout: f64,
    pub temperature: f64,
    pub wave: i64,
}

/// `args.<name>` on a recorded value: only an object carrying attributes has them.
pub fn bench_args(args: &Value, first: &str) -> R<BenchArgs> {
    let attrs = args.get("attrs").filter(|_| args.get("$object").is_some());
    let Some(attrs) = attrs else {
        return Err(format!(
            "AttributeError: '{}' object has no attribute '{first}'",
            val(args).type_name()
        ));
    };
    let get = |k: &str| -> R<P> {
        attrs
            .get(k)
            .map(val)
            .ok_or_else(|| format!("AttributeError: 'Namespace' object has no attribute '{k}'"))
    };
    let f = |k: &str| -> R<f64> { num_f(&get(k)?) };
    Ok(BenchArgs {
        url: get("url")?.str(),
        timeout: f("timeout")?,
        idle_timeout: f("idle_timeout")?,
        request_timeout: f("request_timeout")?,
        temperature: f("temperature")?,
        wave: match get("wave")? {
            P::Int(i) => i as i64,
            other => num_f(&other)? as i64,
        },
    })
}

pub fn run_trial_p(
    args: &BenchArgs,
    model: &str,
    label: &str,
    content: &str,
    max_tokens: i64,
) -> R<P> {
    wait_idle_p(&args.url, args.timeout, args.idle_timeout)?;
    let before = counter_snapshot_p(&sample_p(&args.url, args.timeout)?)?;
    let (usage, wall) = chat_completion_p(
        &args.url,
        model,
        content,
        max_tokens,
        args.temperature,
        args.request_timeout,
    )?;
    let after = await_counters_p(&args.url, args.timeout, &before, 1, 20, 0.25)?;
    let gen_tokens = usage.at("completion_tokens")?;
    let delta = check_isolation_p(&before, &after, 1, &gen_tokens)?;
    trial_row_p(label, &usage, wall, &delta)
}

pub fn run_wave_p(args: &BenchArgs, model: &str, nonce: &str) -> R<P> {
    let n = args.wave;
    wait_idle_p(&args.url, args.timeout, args.idle_timeout)?;
    let before = counter_snapshot_p(&sample_p(&args.url, args.timeout)?)?;
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(n.max(0) as usize + 1));
    let mut handles = Vec::new();
    for i in 0..n {
        let barrier = barrier.clone();
        let url = args.url.clone();
        let model = model.to_string();
        let content = format!(
            "[bench {nonce} #{i}] Explain how a transformer KV cache works, with a small worked example."
        );
        let (temp, rt) = (args.temperature, args.request_timeout);
        handles.push(std::thread::spawn(move || {
            barrier.wait();
            chat_completion_p(&url, &model, &content, 256, temp, rt).map(|(u, w)| (u.to_value(), w))
        }));
    }
    let started = std::time::Instant::now();
    barrier.wait();
    let mut results = Vec::new();
    for h in handles {
        let r = h
            .join()
            .map_err(|_| "RuntimeError: bench worker thread panicked".to_string())??;
        results.push((val(&r.0), r.1));
    }
    let elapsed = started.elapsed().as_secs_f64();
    let tokens = py_sum(
        &results
            .iter()
            .map(|(u, _)| u.at("completion_tokens"))
            .collect::<R<Vec<_>>>()?,
    )?;
    let after = await_counters_p(&args.url, args.timeout, &before, n, 20, 0.25)?;
    let delta = check_isolation_p(&before, &after, n, &tokens)?;
    let accept = if py_cmp(">", &delta.at(DRAFT_TOK)?, &P::Int(0))? {
        py_mul(
            &py_div(&delta.at(ACC_TOK)?, &delta.at(DRAFT_TOK)?)?,
            &P::Int(100),
        )?
    } else {
        P::None
    };
    let dec = delta.at(&format!("{DEC_T}_sum"))?;
    let ms = if dec.truthy() && py_cmp(">", &delta.at(DRAFTS)?, &P::Int(0))? {
        py_div(&py_mul(&P::Int(1000), &dec)?, &delta.at(DRAFTS)?)?
    } else {
        P::None
    };
    let aggregate = if elapsed > 0.0 {
        py_div(&tokens, &P::Float(elapsed))?
    } else {
        P::None
    };
    Ok(P::dict([
        ("n", P::Int(i128::from(n))),
        (
            "elapsed_s",
            P::Float(pycompat::fmt::round_half_even(elapsed, 3)),
        ),
        ("completion_tokens", tokens),
        ("aggregate_tps", aggregate),
        (
            "wall_s_per_req",
            P::List(
                results
                    .iter()
                    .map(|(_, w)| P::Float(pycompat::fmt::round_half_even(*w, 3)))
                    .collect(),
            ),
        ),
        ("accept_pct", accept),
        ("ms_per_step", ms),
    ]))
}

pub fn script_sha256_s() -> Option<String> {
    use sha2::Digest;
    // `__file__`: dash.py under the toolkit root (ADR-003).
    let path = pycompat::root().join("scripts").join("dash.py");
    let bytes = std::fs::read(path).ok()?;
    let digest = sha2::Sha256::digest(&bytes);
    Some(digest.iter().map(|b| format!("{b:02x}")).collect())
}

// ------------------------------------------------------------------- main ---

pub const SECONDS_ERR: &str =
    "argparse.ArgumentTypeError: must be a positive, finite number of seconds";

pub fn positive_seconds_p(value: &P) -> R<f64> {
    let seconds = match value {
        P::Str(s) => obj::parse_float(s).ok_or_else(|| SECONDS_ERR.to_string())?,
        P::Float(x) => *x,
        P::Int(i) => *i as f64,
        P::Bool(b) => f64::from(u8::from(*b)),
        other => {
            return Err(obj::type_error(format!(
                "float() argument must be a string or a real number, not '{}'",
                other.type_name()
            )));
        }
    };
    if !seconds.is_finite() || seconds <= 0.0 {
        return Err(SECONDS_ERR.into());
    }
    Ok(seconds)
}

pub const BASE_ERR: &str =
    "argparse.ArgumentTypeError: use an http:// or https:// base URL without a query or fragment";

type Split = (String, String, String, Option<String>, Option<String>);

/// `urllib.parse.urlsplit` pieces: (scheme, netloc, path, query, fragment).
fn urlsplit(url: &str) -> R<Split> {
    let trimmed = url.trim_start_matches(|c: char| c <= ' ');
    let mut url: String = trimmed
        .chars()
        .filter(|c| !matches!(c, '\t' | '\r' | '\n'))
        .collect();
    let mut scheme = String::new();
    if let Some(i) = url.find(':')
        && i > 0
        && url.as_bytes()[0].is_ascii_alphabetic()
        && url[..i]
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
    {
        scheme = url[..i].to_ascii_lowercase();
        url = url[i + 1..].to_string();
    }
    let mut netloc = String::new();
    if let Some(rest) = url.strip_prefix("//") {
        let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        netloc = rest[..end].to_string();
        url = rest[end..].to_string();
        if netloc.contains('[') != netloc.contains(']') {
            return Err("ValueError: Invalid IPv6 URL".into());
        }
    }
    let mut fragment = None;
    if let Some(i) = url.find('#') {
        fragment = Some(url[i + 1..].to_string());
        url.truncate(i);
    }
    let mut query = None;
    if let Some(i) = url.find('?') {
        query = Some(url[i + 1..].to_string());
        url.truncate(i);
    }
    Ok((scheme, netloc, url, query, fragment))
}

/// `SplitResult.hostname`.
fn split_hostname(netloc: &str) -> Option<String> {
    let hostinfo = netloc.rsplit_once('@').map_or(netloc, |(_, h)| h);
    let host = if let Some(rest) = hostinfo.split_once('[').map(|(_, r)| r) {
        rest.split(']').next().unwrap_or("").to_string()
    } else {
        hostinfo.split(':').next().unwrap_or("").to_string()
    };
    if host.is_empty() {
        None
    } else {
        Some(host.to_lowercase())
    }
}

/// `SplitResult.port` validation.
fn split_port(netloc: &str) -> R<()> {
    let hostinfo = netloc.rsplit_once('@').map_or(netloc, |(_, h)| h);
    let port = if let Some((_, bracketed)) = hostinfo.split_once('[') {
        bracketed
            .split_once(']')
            .and_then(|(_, p)| p.split_once(':'))
            .map(|(_, p)| p)
    } else {
        hostinfo.split_once(':').map(|(_, p)| p)
    };
    if let Some(p) = port
        && !p.is_empty()
    {
        if !p.bytes().all(|b| b.is_ascii_digit()) {
            return Err(format!(
                "ValueError: Port could not be cast to integer value as {}",
                pycompat::str_repr(p)
            ));
        }
        let n: u128 = p.parse().unwrap_or(u128::MAX);
        if n > 65535 {
            return Err("ValueError: Port out of range 0-65535".into());
        }
    }
    Ok(())
}

pub fn metrics_base_s(value: &str) -> R<String> {
    let (scheme, netloc, path, query, fragment) =
        urlsplit(value).map_err(|_| BASE_ERR.to_string())?;
    if !(scheme == "http" || scheme == "https")
        || split_hostname(&netloc).is_none()
        || query.as_deref().is_some_and(|q| !q.is_empty())
        || fragment.as_deref().is_some_and(|f| !f.is_empty())
    {
        return Err(BASE_ERR.into());
    }
    split_port(&netloc).map_err(|_| BASE_ERR.to_string())?;
    let mut path = path.trim_end_matches('/').to_string();
    for suffix in ["/metrics", "/v1"] {
        if path.ends_with(suffix) {
            path.truncate(path.len() - suffix.len());
            break;
        }
    }
    if !path.is_empty() && !path.starts_with('/') {
        path = format!("/{path}");
    }
    Ok(format!("{scheme}://{netloc}{path}"))
}

pub fn sample_p(url: &str, timeout: f64) -> R<P> {
    let m = parse_metrics_p(&fetch_s(url, timeout)?);
    let any = match &m {
        P::Dict(items) => items
            .iter()
            .any(|(k, _)| k.as_str().is_some_and(|s| s.starts_with("vllm:"))),
        _ => false,
    };
    if !any {
        return Err("ValueError: endpoint returned no vLLM metrics".into());
    }
    Ok(m)
}
