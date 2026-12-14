//! The Rust port of `weightless/scripts/dash.py`.
//!
//! The exported functions take and return the values the Python callers pass (rust-anything
//! markers included); they work on [`obj::P`], a model of the Python values with CPython's
//! semantics, so a wrong-typed argument fails with the same exception class as the original.
//! The logic lives in [`dash`]; the whole command (`Lane`, the windows, the live view,
//! `--once`, `--json`, `--bench`) is in [`cli`].

#![forbid(unsafe_code)]

pub mod cli;
pub mod dash;
pub mod http;
pub mod obj;

use dash::*;
use obj::P;

/// Port of `palette` (`weightless/scripts/dash.py:82`).
pub fn palette(enabled: bool) -> Result<serde_json::Value, String> {
    Ok(palette_p(enabled).to_value())
}

/// Port of `gauge` (`weightless/scripts/dash.py:93`).
pub fn gauge(c: serde_json::Value, pct: f64) -> Result<String, String> {
    gauge_p(&val(&c), &P::Float(pct))
}

/// Port of `fetch` (`weightless/scripts/dash.py:101`).
pub fn fetch(url: String, timeout: f64) -> Result<String, String> {
    fetch_s(&url, timeout)
}

/// Port of `parse_metrics` (`weightless/scripts/dash.py:106`).
pub fn parse_metrics(text: String) -> Result<serde_json::Value, String> {
    Ok(parse_metrics_p(&text).to_value())
}

/// Port of `series` (`weightless/scripts/dash.py:127`).
pub fn series(m: serde_json::Value, name: String) -> Result<Vec<serde_json::Value>, String> {
    Ok(series_p(&val(&m), &name)?
        .into_iter()
        .map(|(l, v)| P::Tuple(vec![P::Str(l), v]).to_value())
        .collect())
}

/// Port of `has` (`weightless/scripts/dash.py:140`).
pub fn has(m: serde_json::Value, name: String) -> Result<bool, String> {
    has_p(&val(&m), &name)
}

/// Port of `g` (`weightless/scripts/dash.py:144`).
pub fn g(m: serde_json::Value, name: String, default: f64) -> Result<serde_json::Value, String> {
    let default = P::Float(default);
    Ok(g_p(&val(&m), &name, default)?.to_value())
}

/// Port of `gmean` (`weightless/scripts/dash.py:152`).
pub fn gmean(
    m: serde_json::Value,
    name: String,
    default: f64,
) -> Result<serde_json::Value, String> {
    let default = P::Float(default);
    Ok(gmean_p(&val(&m), &name, default)?.to_value())
}

/// Port of `label` (`weightless/scripts/dash.py:158`).
pub fn label(labels: String, key: String) -> Result<Option<String>, String> {
    Ok(label_s(&labels, &key))
}

/// Port of `buckets` (`weightless/scripts/dash.py:172`).
pub fn buckets(m: serde_json::Value, name: String) -> Result<serde_json::Value, String> {
    let b = buckets_p(&val(&m), &name)?;
    Ok(P::Dict(
        b.into_iter()
            .map(|(k, v)| (P::Float(k), P::Float(v)))
            .collect(),
    )
    .to_value())
}

/// Port of `spark` (`weightless/scripts/dash.py:471`).
pub fn spark(vals: serde_json::Value, width: Option<i64>) -> Result<String, String> {
    spark_p(&val(&vals), i128::from(width.unwrap_or(HIST)))
}

/// Port of `visible` (`weightless/scripts/dash.py:482`).
pub fn visible(line: String) -> Result<i64, String> {
    Ok(visible_s(&line) as i64)
}

/// Port of `clip` (`weightless/scripts/dash.py:486`).
pub fn clip(line: String, width: Option<i64>) -> Result<String, String> {
    Ok(clip_s(&line, width))
}

/// Port of `human` (`weightless/scripts/dash.py:509`).
pub fn human(n: f64) -> Result<String, String> {
    human_p(&P::Float(n))
}

/// Port of `fmt_rate` (`weightless/scripts/dash.py:518`).
pub fn fmt_rate(n: Option<f64>) -> Result<String, String> {
    fmt_rate_p(&opt_f(n))
}

/// Port of `fmt_secs` (`weightless/scripts/dash.py:524`).
pub fn fmt_secs(s: Option<f64>) -> Result<String, String> {
    fmt_secs_p(&opt_f(s))
}

/// Port of `fmt_pct` (`weightless/scripts/dash.py:530`).
pub fn fmt_pct(p: Option<f64>) -> Result<String, String> {
    fmt_pct_p(&opt_f(p))
}

/// Port of `fmt_ctx` (`weightless/scripts/dash.py:534`).
pub fn fmt_ctx(n: i64) -> Result<String, String> {
    fmt_ctx_p(&P::Int(i128::from(n)))
}

/// Port of `fmt_dur` (`weightless/scripts/dash.py:543`).
pub fn fmt_dur(seconds: serde_json::Value) -> Result<String, String> {
    fmt_dur_p(&val(&seconds))
}

/// Port of `fetch_json` (`weightless/scripts/dash.py:548`).
pub fn fetch_json(base: String, path: String, timeout: f64) -> Result<serde_json::Value, String> {
    Ok(fetch_json_p(&base, &path, timeout)?.to_value())
}

/// Port of `lane_info` (`weightless/scripts/dash.py:553`).
pub fn lane_info(base: String, timeout: f64) -> Result<serde_json::Value, String> {
    Ok(lane_info_p(&base, timeout).to_value())
}

/// Port of `ratio_txt` (`weightless/scripts/dash.py:575`).
pub fn ratio_txt(
    c: serde_json::Value,
    current: Option<f64>,
    base: Option<f64>,
) -> Result<String, String> {
    ratio_txt_p(&val(&c), &opt_f(current), &opt_f(base))
}

/// Port of `render` (`weightless/scripts/dash.py:584`).
#[expect(clippy::too_many_arguments, reason = "mirrors the original signature")]
pub fn render(
    target: String,
    s: serde_json::Value,
    c: serde_json::Value,
    info: Option<serde_json::Value>,
    width: Option<i64>,
    error: Option<String>,
    paused: bool,
    baseline: Option<serde_json::Value>,
) -> Result<String, String> {
    render_p(
        &target,
        &val(&s),
        &val(&c),
        &info.as_ref().map_or(P::None, val),
        width,
        error.as_deref(),
        paused,
        &baseline.as_ref().map_or(P::None, val),
    )
}

/// Port of `baseline_key` (`weightless/scripts/dash.py:697`).
pub fn baseline_key(info: serde_json::Value) -> Result<Option<String>, String> {
    baseline_key_p(&val(&info))
}

/// Port of `load_baselines` (`weightless/scripts/dash.py:705`).
pub fn load_baselines() -> Result<serde_json::Value, String> {
    Ok(load_baselines_p().to_value())
}

/// Port of `load_baseline` (`weightless/scripts/dash.py:714`).
pub fn load_baseline(info: serde_json::Value) -> Result<Option<serde_json::Value>, String> {
    let b = load_baseline_p(&val(&info))?;
    Ok(if is_none(&b) {
        None
    } else {
        Some(b.to_value())
    })
}

/// Port of `save_baseline` (`weightless/scripts/dash.py:720`).
pub fn save_baseline(info: serde_json::Value, fields: serde_json::Value) -> Result<String, String> {
    save_baseline_p(&val(&info), &val(&fields))
}

/// Port of `bench_passage` (`weightless/scripts/dash.py:761`).
pub fn bench_passage() -> Result<String, String> {
    Ok(bench_passage_s())
}

/// Port of `bench_cases` (`weightless/scripts/dash.py:767`).
pub fn bench_cases() -> Result<Vec<serde_json::Value>, String> {
    Ok(bench_cases_v()
        .into_iter()
        .map(|(l, p, n)| P::Tuple(vec![P::s(l), P::Str(p), P::Int(i128::from(n))]).to_value())
        .collect())
}

/// Port of `counter_snapshot` (`weightless/scripts/dash.py:782`).
pub fn counter_snapshot(m: serde_json::Value) -> Result<serde_json::Value, String> {
    Ok(counter_snapshot_p(&val(&m))?.to_value())
}

/// Port of `wait_idle` (`weightless/scripts/dash.py:795`).
pub fn wait_idle(url: String, timeout: f64, deadline_s: f64) -> Result<serde_json::Value, String> {
    Ok(wait_idle_p(&url, timeout, deadline_s)?.to_value())
}

/// Port of `await_counters` (`weightless/scripts/dash.py:808`).
pub fn await_counters(
    url: String,
    timeout: f64,
    before: serde_json::Value,
    n: i64,
    tries: i64,
    poll_s: f64,
) -> Result<serde_json::Value, String> {
    Ok(await_counters_p(&url, timeout, &val(&before), n, tries, poll_s)?.to_value())
}

/// Port of `check_isolation` (`weightless/scripts/dash.py:821`).
pub fn check_isolation(
    before: serde_json::Value,
    after: serde_json::Value,
    n: i64,
    gen_tokens: f64,
) -> Result<serde_json::Value, String> {
    Ok(check_isolation_p(&val(&before), &val(&after), n, &P::Float(gen_tokens))?.to_value())
}

/// Port of `chat_completion` (`weightless/scripts/dash.py:834`).
pub fn chat_completion(
    base: String,
    model: String,
    content: String,
    max_tokens: i64,
    temperature: f64,
    timeout: f64,
) -> Result<serde_json::Value, String> {
    let (usage, wall) =
        chat_completion_p(&base, &model, &content, max_tokens, temperature, timeout)?;
    Ok(P::Tuple(vec![usage, P::Float(wall)]).to_value())
}

/// Port of `trial_row` (`weightless/scripts/dash.py:851`).
pub fn trial_row(
    label: String,
    usage: serde_json::Value,
    wall: f64,
    delta: serde_json::Value,
) -> Result<serde_json::Value, String> {
    Ok(trial_row_p(&label, &val(&usage), wall, &val(&delta))?.to_value())
}

/// Port of `run_trial` (`weightless/scripts/dash.py:874`).
pub fn run_trial(
    args: serde_json::Value,
    model: String,
    label: String,
    content: String,
    max_tokens: i64,
) -> Result<serde_json::Value, String> {
    let a = bench_args(&args, "url")?;
    Ok(run_trial_p(&a, &model, &label, &content, max_tokens)?.to_value())
}

/// Port of `run_wave` (`weightless/scripts/dash.py:884`).
pub fn run_wave(
    args: serde_json::Value,
    model: String,
    nonce: String,
) -> Result<serde_json::Value, String> {
    let a = bench_args(&args, "wave")?;
    Ok(run_wave_p(&a, &model, &nonce)?.to_value())
}

/// Port of `script_sha256` (`weightless/scripts/dash.py:918`).
pub fn script_sha256() -> Result<Option<String>, String> {
    Ok(script_sha256_s())
}

/// Port of `positive_seconds` (`weightless/scripts/dash.py:1064`).
pub fn positive_seconds(value: serde_json::Value) -> Result<serde_json::Value, String> {
    Ok(obj::float_value(positive_seconds_p(&val(&value))?))
}

/// Port of `metrics_base` (`weightless/scripts/dash.py:1074`).
pub fn metrics_base(value: serde_json::Value) -> Result<serde_json::Value, String> {
    let v = val(&value);
    match &v {
        P::Str(s) => Ok(serde_json::Value::String(metrics_base_s(s)?)),
        // urlsplit's lru_cache hashes the argument first
        P::Dict(_) | P::List(_) | P::Set(_) => Err(obj::type_error(format!(
            "unhashable type: '{}'",
            v.type_name()
        ))),
        P::Tuple(items)
            if items
                .iter()
                .any(|i| matches!(i, P::Dict(_) | P::List(_) | P::Set(_))) =>
        {
            Err(obj::type_error("unhashable type: 'list'"))
        }
        // bytes decode to a str whose scheme is never b"http"; falsy values become ''
        P::Bytes(_) => Err(BASE_ERR.into()),
        other if !other.truthy() => Err(BASE_ERR.into()),
        other => Err(format!(
            "AttributeError: '{}' object has no attribute 'decode'",
            other.type_name()
        )),
    }
}

/// Port of `sample` (`weightless/scripts/dash.py:1090`).
pub fn sample(url: String, timeout: f64) -> Result<serde_json::Value, String> {
    Ok(sample_p(&url, timeout)?.to_value())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metrics_parse_and_sum_across_engines() {
        let m = parse_metrics_p(
            "# HELP x\nvllm:a{engine=\"0\"} 1.5\nvllm:a{engine=\"1\"} 2\nvllm:b 1e\nvllm:c 1e999\n",
        );
        assert_eq!(gf(&m, "vllm:a").ok(), Some(3.5));
        assert_eq!(has_p(&m, "vllm:b").ok(), Some(false));
        assert_eq!(has_p(&m, "vllm:c").ok(), Some(false));
    }

    #[test]
    fn labels_need_a_boundary() {
        assert_eq!(
            label_s("engine=\"0\",xle=\"1\",le=\"2\"", "le").as_deref(),
            Some("2")
        );
        assert_eq!(label_s("le=\"+Inf\"", "le").as_deref(), Some("+Inf"));
        assert_eq!(label_s("position=\"x", "position"), None);
    }

    #[test]
    fn formatting_helpers() {
        assert_eq!(human(16_964_612.0).ok().as_deref(), Some("17.0M"));
        assert_eq!(human(999_999.0).ok().as_deref(), Some("1.0M"));
        assert_eq!(fmt_ctx(131072).ok().as_deref(), Some("128k"));
        assert_eq!(fmt_ctx(1048576).ok().as_deref(), Some("1M"));
        assert_eq!(fmt_secs(Some(0.392)).ok().as_deref(), Some("392ms"));
        assert_eq!(
            fmt_dur(serde_json::json!(3725.0)).ok().as_deref(),
            Some("1h02m")
        );
        assert_eq!(
            fmt_dur(serde_json::json!(9223372036854775807i64))
                .ok()
                .as_deref(),
            Some("2562047788015215h30m")
        );
    }

    #[test]
    fn clip_keeps_ansi_and_resets() {
        assert_eq!(clip_s("\x1b[1mabcdef\x1b[0m", Some(3)), "\x1b[1mabc\x1b[0m");
        assert_eq!(visible_s("\x1b[38;5;80mab\x1b[0m"), 2);
    }

    #[test]
    fn metrics_base_strips_suffixes() {
        assert_eq!(
            metrics_base_s("http://h:1/v1/").ok().as_deref(),
            Some("http://h:1")
        );
        assert_eq!(
            metrics_base_s("http://h:1/x/metrics").ok().as_deref(),
            Some("http://h:1/x")
        );
        assert!(metrics_base_s("ftp://h").is_err());
        assert!(metrics_base_s("http://h:99999").is_err());
    }
}
