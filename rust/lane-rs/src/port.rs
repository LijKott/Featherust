//! The Rust port of `weightless/scripts/lane.py`.
//!
//! Replace each `unimplemented!` with the port of the source function. Return `Err` where
//! the source throws or raises: the caller gets an error there too. After changing a
//! signature, run `rust-anything refresh` to regenerate the bindings. `rust-anything diff` checks
//! behavior against what the source recorded.

#![forbid(unsafe_code)]

pub mod cli;
pub mod proc;
pub mod py;
pub mod tb;

use py::{PyResult, getitem, system_exit, truthy};
use serde_json::{Map, Value, json};
use tb::{K, at};

/// `SCHEMA`.
pub(crate) const SCHEMA: &str = "weightless/lane/1";

/// `LANES_DIR`: `<root>/lanes`.
pub(crate) fn lanes_dir() -> String {
    py::pjoin(&[
        &pycompat::pystr::from_os(pycompat::root().as_os_str()),
        "lanes",
    ])
}

/// `WORK`: `~/.cache/weightless-lanes`.
pub(crate) fn work_dir() -> String {
    py::pjoin(&[&expanduser("~"), ".cache", "weightless-lanes"])
}

/// `os.path.expanduser` (HOME, else the password database; `~user`).
pub(crate) fn expanduser(path: &str) -> String {
    pycompat::ospath::expanduser(path).unwrap_or_else(|_| path.to_string())
}

/// Strips the frames: what the bindings raise.
fn plain(e: String) -> String {
    pycompat::traceback::message(&e).to_string()
}

/// `_merge(base, over)`: recursive dict merge, override values win.
fn merge(base: &mut Value, over: &Value) -> PyResult<()> {
    let Some(over_m) = py::dict_map(over).filter(|_| py::is_dict(over)) else {
        return Err(at(33, "_merge", "over.items", K::Plain)(format!(
            "AttributeError: '{}' object has no attribute 'items'",
            py::tname(over)
        )));
    };
    for (k, v) in over_m {
        if py::is_dict(v) {
            if !py::is_dict(base) {
                return Err(at(34, "_merge", "base.get", K::Plain)(format!(
                    "AttributeError: '{}' object has no attribute 'get'",
                    py::tname(base)
                )));
            }
            let both = py::dict_map(base)
                .and_then(|m| m.get(k))
                .is_some_and(py::is_dict);
            if both {
                if let Some(slot) = py::dict_map_mut(base).and_then(|m| m.get_mut(k)) {
                    merge(slot, v).map_err(at(35, "_merge", "_merge(base[k], v)", K::Call))?;
                }
                continue;
            }
        }
        let t = py::tname(base);
        match py::dict_map_mut(base).filter(|_| t == "dict") {
            Some(m) => {
                m.insert(k.clone(), v.clone());
            }
            None => {
                let msg = match t {
                    "list" => "TypeError: list indices must be integers or slices, not str".into(),
                    other => {
                        format!("TypeError: '{other}' object does not support item assignment")
                    }
                };
                return Err(at(37, "_merge", "base[k]", K::Sub)(msg));
            }
        }
    }
    let rewrapped = py::dict_map(base).cloned();
    if let Some(m) = rewrapped {
        *base = py::dict_value(m);
    }
    Ok(())
}

/// `json.load(open(path))` at a lane.py line: `open`'s errors fail at `open(...)`, the
/// others inside `json.load(...)`.
fn json_load_at(
    path: &str,
    line: usize,
    func: &str,
    open_seg: &str,
    load_seg: &str,
) -> PyResult<Value> {
    py::json_load(path).map_err(|e| {
        if tb::has_frames(&e) {
            at(line, func, load_seg, K::Call)(e)
        } else {
            at(line, func, open_seg, K::Call)(e)
        }
    })
}

/// `load_lane(name)` for any value.
pub(crate) fn load_lane_v(name: &Value) -> PyResult<Value> {
    let ld = Value::String(lanes_dir());
    let path = py::join(&ld, &[name, &json!("weightless.json")])?;
    if !py::isfile(&path) {
        return Err(system_exit(format!("lane {}: no {path}", py::repr(name))));
    }
    let mut lane = json_load_at(
        &path,
        44,
        "load_lane",
        "open(path)",
        "json.load(open(path))",
    )?;
    let local = py::join(&ld, &[name, &json!("weightless.local.json")])?;
    if py::isfile(&local) {
        let over = json_load_at(
            &local,
            49,
            "load_lane",
            "open(local)",
            "json.load(open(local))",
        )?;
        merge(&mut lane, &over).map_err(at(
            49,
            "load_lane",
            "_merge(lane, json.load(open(local)))",
            K::Call,
        ))?;
    }
    let schema = py::get(&lane, "schema").map_err(at(50, "load_lane", "lane.get", K::Plain))?;
    if schema.and_then(Value::as_str) != Some(SCHEMA) {
        return Err(system_exit(format!(
            "lane {}: schema {} != {} (refusing)",
            py::repr(name),
            py::repr(schema.unwrap_or(&Value::Null)),
            pycompat::str_repr(SCHEMA)
        )));
    }
    let dir = py::join(&ld, &[name])?;
    if let Some(m) = py::dict_map_mut(&mut lane) {
        m.insert("_dir".into(), Value::String(dir));
    }
    let m = py::dict_map(&lane).cloned().unwrap_or_default();
    Ok(py::dict_value(m))
}

/// Port of `load_lane` (`weightless/scripts/lane.py:40`).
pub fn load_lane(name: serde_json::Value) -> Result<serde_json::Value, String> {
    load_lane_v(&name).map_err(plain)
}

/// `format(v, spec)` for the `<N` specs of `list_lanes`.
fn format_left(v: &Value, width: usize) -> PyResult<String> {
    let spec = format!("<{width}");
    match v {
        Value::String(s) => Ok(pycompat::fmt::format_str(&spec, s)),
        Value::Bool(b) => Ok(pycompat::fmt::format_int(&spec, i64::from(*b))),
        Value::Number(n) if !n.is_f64() => match n.as_i64() {
            Some(i) => Ok(pycompat::fmt::format_int(&spec, i)),
            None => Ok(pycompat::fmt::format_str(&spec, &py::repr(v))),
        },
        Value::Number(n) => Ok(pycompat::fmt::format(&spec, n.as_f64().unwrap_or(0.0))),
        other if py::tname(other) == "int" => {
            Ok(pycompat::fmt::format_str(&spec, &py::repr(other)))
        }
        other => Err(format!(
            "TypeError: unsupported format string passed to {}.__format__",
            py::tname(other)
        )),
    }
}

/// `list_lanes()`, printing into `stdout`.
pub(crate) fn list_lanes_v(stdout: &mut String) -> PyResult<i64> {
    let dir = lanes_dir();
    let entries = std::fs::read_dir(py::os(&dir)).map_err(|e| py::os_error(&e, Some(&dir)))?;
    let mut names: Vec<String> = entries
        .filter_map(|e| e.ok())
        .map(|e| pycompat::pystr::from_os(&e.file_name()))
        .filter(|d| py::isfile(&py::pjoin(&[&dir, d, "weightless.json"])))
        .collect();
    names.sort_by(|a, b| pycompat::pystr::cmp(a, b));
    let mut rows = Vec::new();
    for n in &names {
        let lane = load_lane_v(&Value::String(n.clone())).map_err(at(
            62,
            "list_lanes",
            "load_lane(n)",
            K::Call,
        ))?;
        let field = |k: &str, sub: &str, line: usize| -> PyResult<Value> {
            let o = py::get_or(&lane, k, json!({}))?;
            py::get_or(&o, sub, json!("?")).map_err(at(
                line,
                "list_lanes",
                &format!("lane.get(\"{k}\", {{}}).get"),
                K::Plain,
            ))
        };
        rows.push((
            n.clone(),
            field("pin", "ref", 63)?,
            field("glp", "placement", 64)?,
            py::get_or(&lane, "last_verified", json!("?"))?,
            py::get_or(&lane, "homepage", json!(""))?,
        ));
    }
    let print_at = at(
        68,
        "list_lanes",
        "print(f\"  {n:<22} pin={ref:<10} {place:<7} verified={verified}  {home}\")",
        K::Call,
    );
    let mut lines = Vec::new();
    for (n, r, place, verified, home) in rows {
        let line = format!(
            "  {} pin={} {} verified={}  {}",
            pycompat::fmt::format_str("<22", &n),
            format_left(&r, 10).map_err(at(68, "list_lanes", "ref", K::Plain))?,
            format_left(&place, 7).map_err(at(68, "list_lanes", "place", K::Plain))?,
            py::str(&verified),
            py::str(&home)
        );
        lines.push(line);
    }
    for line in lines {
        if let Err(e) = py::print(stdout, &line) {
            return Err(print_at(e));
        }
    }
    Ok(0)
}

/// Port of `list_lanes` (`weightless/scripts/lane.py:57`).
///
/// The original prints: write what it prints to `stdout`, which the caller then prints. `record` keeps the arguments after each call and the output; `diff` compares both.
pub fn list_lanes(stdout: &mut String) -> Result<serde_json::Value, String> {
    list_lanes_v(stdout).map(Value::from).map_err(plain)
}

static CLOSED_FDS: std::sync::Mutex<Vec<i64>> = std::sync::Mutex::new(Vec::new());

/// `open(fd, "rb")` for an int path: Python reads the descriptor and closes it after.
fn read_fd(fd: i64) -> PyResult<Vec<u8>> {
    use std::io::Read;
    if fd < 0 {
        return Err("ValueError: negative file descriptor".into());
    }
    let mut closed = CLOSED_FDS
        .lock()
        .map_err(|_| "OSError: [Errno 9] Bad file descriptor")?;
    let was_closed = closed.contains(&fd);
    if !was_closed && fd <= 2 {
        closed.push(fd);
    }
    if was_closed || fd != 0 {
        return Err("OSError: [Errno 9] Bad file descriptor".into());
    }
    let mut buf = Vec::new();
    std::io::stdin()
        .read_to_end(&mut buf)
        .map_err(|e| py::os_error(&e, None))?;
    Ok(buf)
}

/// `sha256_file(path)` for any value; errors carry the frame of `sha256_file`.
pub(crate) fn sha256_v(path: &Value) -> PyResult<String> {
    use sha2::{Digest, Sha256};
    let bytes = match path {
        Value::String(p) => py::read_bytes(p),
        Value::Bool(b) => read_fd(i64::from(*b)),
        Value::Number(n) if !n.is_f64() => read_fd(n.as_i64().unwrap_or(i64::MAX)),
        other => Err(format!(
            "TypeError: expected str, bytes or os.PathLike object, not {}",
            py::tname(other)
        )),
    }
    .map_err(at(74, "sha256_file", "open(path, \"rb\")", K::Call))?;
    let digest = Sha256::digest(&bytes);
    Ok(digest.iter().map(|b| format!("{b:02x}")).collect())
}

/// `sha256_file` on a path string.
pub(crate) fn sha256_path(path: &str) -> PyResult<String> {
    sha256_v(&Value::String(path.to_string()))
}

/// Port of `sha256_file` (`weightless/scripts/lane.py:72`).
pub fn sha256_file(path: serde_json::Value) -> Result<serde_json::Value, String> {
    sha256_v(&path).map(Value::String).map_err(plain)
}

/// Port of `run` (`weightless/scripts/lane.py:80`).
///
/// The original prints: write what it prints to `stdout`, which the caller then prints. `record` keeps the arguments after each call and the output; `diff` compares both.
///
/// `cwd` defaults to `None` in the source.
///
/// `env` defaults to `None` in the source.
///
/// `check` defaults to `True` in the source.
///
/// `capture` defaults to `True` in the source.
pub fn run(
    argv: serde_json::Value,
    cwd: Option<serde_json::Value>,
    env: Option<serde_json::Value>,
    check: Option<bool>,
    capture: Option<bool>,
    stdout: &mut String,
) -> Result<serde_json::Value, String> {
    let (check, capture) = (check.unwrap_or(true), capture.unwrap_or(true));
    let cwd = cwd.filter(|c| !c.is_null());
    let env = env.filter(|e| !e.is_null());
    let env = env.map(|e| {
        py::dict_map(&e)
            .map(|m| {
                m.iter()
                    .map(|(k, v)| (Value::String(k.clone()), v.clone()))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default()
    });
    let r =
        proc::run(&argv, cwd.as_ref(), env.as_deref(), check, capture, stdout).map_err(plain)?;
    Ok(r.to_value())
}

/// `lane_config_vector(repo_dir, lane)` for any values: `Some([repo, revision, file, sha])`.
pub(crate) fn lane_config_vector_v(repo_dir: &Value, lane: &Value) -> PyResult<Option<Vec<Value>>> {
    const F: &str = "lane_config_vector";
    let glp = py::get_or(lane, "glp", json!({})).map_err(at(123, F, "lane.get", K::Plain))?;
    let cfg = py::get_or(&glp, "config", json!({})).map_err(at(
        123,
        F,
        "lane.get(\"glp\", {}).get",
        K::Plain,
    ))?;
    let rel = py::get_or(&cfg, "path", json!("")).map_err(at(124, F, "cfg.get", K::Plain))?;
    let path = py::join(repo_dir, &[&rel]).map_err(|e| {
        at(
            124,
            F,
            "os.path.join(repo_dir, cfg.get(\"path\", \"\"))",
            K::Call,
        )(tb::join_frames(e))
    })?;
    let key = py::get_or(&cfg, "key", Value::Null)?;
    let fields = py::get_or(&cfg, "fields", json!({}))?;
    if !py::isfile(&path) || !truthy(&key) {
        return Ok(None);
    }
    let doc = match json_load_at(&path, 130, F, "open(path)", "json.load(open(path))") {
        Ok(d) => d,
        Err(e) if pycompat::traceback::message(&e).starts_with("json.decoder.JSONDecodeError") => {
            return Ok(None);
        }
        Err(e) => return Err(e),
    };
    let block = match py::get_any(&doc, &key) {
        Ok(b) => b.cloned().unwrap_or_else(|| json!({})),
        Err(e) if e.starts_with("AttributeError") => {
            return Err(at(130, F, "json.load(open(path)).get", K::Plain)(e));
        }
        Err(e) => return Err(at(130, F, "json.load(open(path)).get(key, {})", K::Call)(e)),
    };
    let all_at = at(
        134,
        F,
        "all(block.get(fields.get(w, w)) for w in want)",
        K::Call,
    );
    let mut out = Vec::new();
    for w in ["repo", "revision", "file", "sha256"] {
        let genf = |e: String, seg: &str, kind: K| -> String {
            pycompat::traceback::at(
                e,
                &tb::lane_py(),
                "<genexpr>",
                pycompat::traceback::Site::find(134, seg, kind),
            )
        };
        let name = match py::get_or(&fields, w, json!(w)) {
            Ok(n) => n,
            Err(e) => return Err(all_at(genf(e, "fields.get", K::Plain))),
        };
        let got = match py::get_any(&block, &name) {
            Ok(v) => v,
            Err(e) if e.starts_with("AttributeError") => {
                return Err(all_at(genf(e, "block.get", K::Plain)));
            }
            Err(e) => return Err(all_at(genf(e, "block.get(fields.get(w, w))", K::Call))),
        };
        match got {
            Some(v) if truthy(v) => out.push(v.clone()),
            _ => return Ok(None),
        }
    }
    Ok(Some(out))
}

/// Port of `lane_config_vector` (`weightless/scripts/lane.py:121`).
pub fn lane_config_vector(
    repo_dir: serde_json::Value,
    lane: serde_json::Value,
) -> Result<serde_json::Value, String> {
    Ok(
        match lane_config_vector_v(&repo_dir, &lane).map_err(plain)? {
            Some(t) => json!({"$tuple": t}),
            None => Value::Null,
        },
    )
}

/// `shutil_which(prog)`: the first executable regular file named `prog` on PATH.
pub(crate) fn shutil_which(prog: &str) -> Option<String> {
    let path = pycompat::pystr::env("PATH").unwrap_or_default();
    for d in path.split(':') {
        let p = py::pjoin(&[d, prog]);
        if py::isfile(&p) && proc::access_x(&p) {
            return Some(p);
        }
    }
    None
}

/// `fetch_vector` for any values.
pub(crate) fn fetch_vector_v(
    repo: &Value,
    revision: &Value,
    fname: &Value,
    sha: &Value,
    work: &Value,
    stdout: &mut String,
) -> PyResult<String> {
    const F: &str = "fetch_vector";
    let dest = py::join(work, &[&json!("vectors"), fname]).map_err(|e| {
        at(140, F, "os.path.join(work, \"vectors\", fname)", K::Call)(tb::join_frames(e))
    })?;
    if py::isfile(&dest)
        && py::eq(
            &Value::String(sha256_path(&dest).map_err(at(141, F, "sha256_file(dest)", K::Call))?),
            sha,
        )
    {
        return Ok(dest);
    }
    let dir = py::dirname(&dest);
    proc::makedirs(&dir).map_err(at(
        143,
        F,
        "os.makedirs(os.path.dirname(dest), exist_ok=True)",
        K::Call,
    ))?;
    match shutil_which("hf") {
        Some(cli) => {
            let argv = json!([
                cli,
                "download",
                repo,
                fname,
                "--revision",
                revision,
                "--local-dir",
                dir
            ]);
            proc::run(&argv, None, None, true, true, stdout)
                .map_err(tb::at_span(146, 8, 147, 50, F))?;
        }
        None => {
            return Err(system_exit(format!(
                "vector missing at {dest} and no `hf` CLI to fetch it. Get it manually: hf download {} {} --revision {}",
                py::str(repo),
                py::str(fname),
                py::str(revision)
            )));
        }
    }
    let got = sha256_path(&dest).map_err(at(151, F, "sha256_file(dest)", K::Call))?;
    if !py::eq(&Value::String(got.clone()), sha) {
        let sha_s = match sha {
            Value::String(s) => s.clone(),
            other => {
                return Err(at(153, F, "sha[:16]", K::Sub)(format!(
                    "TypeError: '{}' object is not subscriptable",
                    py::tname(other)
                )));
            }
        };
        return Err(system_exit(format!(
            "vector sha256 mismatch: file {}… != pinned {}… (refusing)",
            head(&got, 16),
            head(&sha_s, 16)
        )));
    }
    Ok(dest)
}

/// `s[:n]` by characters.
pub(crate) fn head(s: &str, n: usize) -> &str {
    s.char_indices().nth(n).map_or(s, |(i, _)| &s[..i])
}

/// Port of `fetch_vector` (`weightless/scripts/lane.py:139`).
pub fn fetch_vector(
    repo: serde_json::Value,
    revision: serde_json::Value,
    fname: serde_json::Value,
    sha: serde_json::Value,
    work: serde_json::Value,
) -> Result<serde_json::Value, String> {
    let mut out = String::new();
    let r = fetch_vector_v(&repo, &revision, &fname, &sha, &work, &mut out);
    proc::flush_stdout(&out);
    r.map(Value::String).map_err(plain)
}

/// `verify_vector` for any values.
pub(crate) fn verify_vector_v(
    path: &Value,
    expected_sha: &Value,
    stdout: &mut String,
) -> PyResult<String> {
    let got = sha256_v(path).map_err(at(167, "verify_vector", "sha256_file(path)", K::Call))?;
    if truthy(expected_sha) && !py::eq(&Value::String(got.clone()), expected_sha) {
        let exp = match expected_sha {
            Value::String(s) => head(s, 16).to_string(),
            Value::Array(a) => py::repr(&Value::Array(a.iter().take(16).cloned().collect())),
            other => {
                return Err(at(169, "verify_vector", "expected_sha[:16]", K::Sub)(
                    format!(
                        "TypeError: '{}' object is not subscriptable",
                        py::tname(other)
                    ),
                ));
            }
        };
        return Err(system_exit(format!(
            "vector sha256 mismatch: {}… != {exp}… (refusing)",
            head(&got, 16)
        )));
    }
    stdout.push_str(&format!("  vector sha256 ok ({}…)\n", head(&got, 16)));
    Ok(got)
}

/// Port of `verify_vector` (`weightless/scripts/lane.py:166`).
///
/// The original prints: write what it prints to `stdout`, which the caller then prints. `record` keeps the arguments after each call and the output; `diff` compares both.
pub fn verify_vector(
    path: serde_json::Value,
    expected_sha: serde_json::Value,
    stdout: &mut String,
) -> Result<serde_json::Value, String> {
    verify_vector_v(&path, &expected_sha, stdout)
        .map(Value::String)
        .map_err(plain)
}

/// `x in container` (`key not in doc`).
fn contains(container: &Value, key: &Value) -> PyResult<bool> {
    match py::tname(container) {
        "dict" => match key {
            Value::String(k) => Ok(py::dict_map(container).is_some_and(|m| m.contains_key(k))),
            k => match py::unhashable(k) {
                Some(e) => Err(e),
                None => Ok(false),
            },
        },
        "list" => Ok(container
            .as_array()
            .is_some_and(|a| a.iter().any(|v| py::eq(v, key)))),
        "str" => match key {
            Value::String(k) => Ok(container.as_str().is_some_and(|s| s.contains(k.as_str()))),
            other => Err(format!(
                "TypeError: 'in <string>' requires string as left operand, not {}",
                py::tname(other)
            )),
        },
        other => Err(format!(
            "TypeError: argument of type '{other}' is not a container or iterable"
        )),
    }
}

/// `render_config` for any values.
pub(crate) fn render_config_v(
    repo_dir: &Value,
    lane: &Value,
    vector_path: &Value,
    alpha: &Value,
    dry: &Value,
    stdout: &mut String,
) -> PyResult<()> {
    const F: &str = "render_config";
    let cfg = getitem(lane, "glp")
        .and_then(|g| getitem(g, "config"))
        .map_err(at(178, F, "lane[\"glp\"][\"config\"]", K::Sub))?;
    let cfg_path = getitem(cfg, "path").map_err(at(179, F, "cfg[\"path\"]", K::Sub))?;
    let path = py::join(repo_dir, &[cfg_path]).map_err(|e| {
        at(179, F, "os.path.join(repo_dir, cfg[\"path\"])", K::Call)(tb::join_frames(e))
    })?;
    let key = getitem(cfg, "key").map_err(at(180, F, "cfg[\"key\"]", K::Sub))?;
    let fields = getitem(cfg, "fields").map_err(at(181, F, "cfg[\"fields\"]", K::Sub))?;
    if truthy(dry) {
        let Some(m) = py::dict_map(fields).filter(|_| py::is_dict(fields)) else {
            return Err(at(183, F, "fields.values", K::Plain)(format!(
                "AttributeError: '{}' object has no attribute 'values'",
                py::tname(fields)
            )));
        };
        let vals: Vec<Value> = m.values().cloned().collect();
        let vals = py::sorted(&vals).map_err(at(183, F, "sorted(fields.values())", K::Call))?;
        let text = format!(
            "  $ verify {}#{} has fields {}{}",
            py::str(cfg_path),
            py::str(key),
            py::repr(&Value::Array(vals)),
            if truthy(vector_path) {
                "; render file+sha from the vector"
            } else {
                ""
            }
        );
        py::print(stdout, &text).map_err(tb::at_span(183, 8, 184, 82, F))?;
        return Ok(());
    }
    if !py::isfile(&path) {
        return Err(system_exit(format!("lane config missing: {path}")));
    }
    let doc = json_load_at(&path, 188, F, "open(path)", "json.load(open(path))")?;
    if !contains(&doc, key).map_err(at(189, F, "key not in doc", K::Plain))? {
        return Err(system_exit(format!(
            "{path} has no {} block (refusing)",
            py::repr(key)
        )));
    }
    if vector_path.is_null() && alpha.is_null() {
        let cur = lane_config_vector_v(repo_dir, lane).map_err(at(
            192,
            F,
            "lane_config_vector(repo_dir, lane)",
            K::Call,
        ))?;
        let Some(cur) = cur else {
            return Err(system_exit(format!(
                "{path}: glp block incomplete (need repo/revision/file/sha256)"
            )));
        };
        let rev = slice12(&cur[1]).map_err(at(195, F, "cur[1][:12]", K::Sub))?;
        let text = format!(
            "  config glp: {} @ {rev} (recipe's own pin)",
            py::str(&cur[2])
        );
        py::print(stdout, &text).map_err(at(
            195,
            F,
            "print(f\"  config glp: {cur[2]} @ {cur[1][:12]} (recipe's own pin)\")",
            K::Call,
        ))?;
        return Ok(());
    }
    if vector_path.is_null() {
        return Err(system_exit(
            "--alpha without --vector is refused: a new alpha belongs to a new vector (alpha lives in the file's alpha_default)",
        ));
    }
    let sha = sha256_v(vector_path).map_err(at(200, F, "sha256_file(vector_path)", K::Call))?;
    stdout.push_str("  NOTE: config render records the vector path + sha; repo/revision must be supplied by the vector's publisher fields, kept as-is\n");
    let vp = py::fspath(vector_path)?;
    let base = py::basename(vp).to_string();
    let mut doc = doc;
    let doc_t = py::tname(&doc);
    // block = doc[key]
    let block = match (doc_t, key) {
        ("dict", Value::String(k)) => py::dict_map_mut(&mut doc).and_then(|m| m.get_mut(k)),
        ("list", _) => {
            return Err(at(204, F, "doc[key]", K::Sub)(
                "TypeError: list indices must be integers or slices, not str".into(),
            ));
        }
        ("str", _) => {
            return Err(at(204, F, "doc[key]", K::Sub)(
                "TypeError: string indices must be integers, not 'str'".into(),
            ));
        }
        _ => None,
    };
    let Some(block) = block else {
        return Err(at(204, F, "doc[key]", K::Sub)(format!(
            "KeyError: {}",
            py::repr(key)
        )));
    };
    let file_key =
        py::get_or(fields, "file", json!("file")).map_err(at(205, F, "fields.get", K::Plain))?;
    let block_t = py::tname(block);
    for (line, k, v, seg) in [
        (
            205,
            &file_key,
            base.clone(),
            "block[fields.get(\"file\", \"file\")]",
        ),
        (
            206,
            &Value::Null,
            sha.clone(),
            "block[fields.get(\"sha256\", \"sha256\")]",
        ),
    ] {
        let k = if line == 206 {
            py::get_or(fields, "sha256", json!("sha256"))?
        } else {
            k.clone()
        };
        let err = |msg: String| at(line, F, seg, K::Sub)(msg);
        let Some(bm) = py::dict_map_mut(block).filter(|_| block_t == "dict") else {
            return Err(err(match block_t {
                "list" => "TypeError: list indices must be integers or slices, not str".into(),
                other => format!("TypeError: '{other}' object does not support item assignment"),
            }));
        };
        if let Some(e) = py::unhashable(&k) {
            return Err(err(e));
        }
        let key_text = match &k {
            Value::String(s) => s.clone(),
            Value::Null => "null".into(),
            Value::Bool(b) => b.to_string(),
            other => py::repr(other),
        };
        bm.insert(key_text, Value::String(v));
    }
    let text = pycompat::json::dumps_py_with(&py::to_pyjson(&doc), Some(2), true, false, None);
    std::fs::write(py::os(&path), format!("{text}\n"))
        .map_err(|e| at(207, F, "open(path, \"w\")", K::Call)(py::os_error(&e, Some(&path))))?;
    stdout.push_str(&format!(
        "  rendered {}#{}: file={base} sha={}…\n",
        py::str(cfg_path),
        py::str(key),
        head(&sha, 12)
    ));
    Ok(())
}

/// `v[:12]` for a str (or a list).
fn slice12(v: &Value) -> PyResult<String> {
    match v {
        Value::String(s) => Ok(head(s, 12).to_string()),
        Value::Array(a) => Ok(py::repr(&Value::Array(
            a.iter().take(12).cloned().collect(),
        ))),
        other => Err(format!(
            "TypeError: '{}' object is not subscriptable",
            py::tname(other)
        )),
    }
}

/// Port of `render_config` (`weightless/scripts/lane.py:174`).
///
/// The original prints: write what it prints to `stdout`, which the caller then prints. `record` keeps the arguments after each call and the output; `diff` compares both.
pub fn render_config(
    repo_dir: serde_json::Value,
    lane: serde_json::Value,
    vector_path: serde_json::Value,
    alpha: serde_json::Value,
    dry: serde_json::Value,
    stdout: &mut String,
) -> Result<(), String> {
    render_config_v(&repo_dir, &lane, &vector_path, &alpha, &dry, stdout).map_err(plain)
}

/// A Python dict with keys of any hashable value, in insertion order.
pub(crate) type PyDict = Vec<(Value, Value)>;

/// `d[k] = v` (an equal key keeps its first object).
pub(crate) fn dict_set(d: &mut PyDict, k: Value, v: Value) {
    match d.iter_mut().find(|(x, _)| py::eq(x, &k)) {
        Some(slot) => slot.1 = v,
        None => d.push((k, v)),
    }
}

/// `env_for` for any values, as ordered (key, value) pairs.
pub(crate) fn env_for_v(lane: &Value, vector_path: &Value, alpha: &Value) -> PyResult<PyDict> {
    const F: &str = "env_for";
    let glp = py::get_or(lane, "glp", json!({})).map_err(at(213, F, "lane.get", K::Plain))?;
    let e = py::get_or(&glp, "env", json!({})).map_err(at(
        213,
        F,
        "lane.get(\"glp\", {}).get",
        K::Plain,
    ))?;
    let mut out = PyDict::new();
    if let Some(p) = py::get(&e, "path")
        .map_err(at(215, F, "e.get", K::Plain))?
        .filter(|p| truthy(p))
    {
        if let Some(err) = py::unhashable(p) {
            return Err(at(216, F, "out[e[\"path\"]]", K::Sub)(err));
        }
        let v = if truthy(vector_path) {
            vector_path.clone()
        } else {
            json!("")
        };
        dict_set(&mut out, p.clone(), v);
    }
    if !alpha.is_null()
        && let Some(a) = py::get(&e, "alpha")?.filter(|a| truthy(a))
    {
        if let Some(err) = py::unhashable(a) {
            return Err(at(218, F, "out[e[\"alpha\"]]", K::Sub)(err));
        }
        dict_set(&mut out, a.clone(), Value::String(py::str(alpha)));
    }
    let extra = py::get_or(&e, "extra", Value::Null)?;
    if truthy(&extra) {
        let Some(m) = py::dict_map(&extra).filter(|_| py::is_dict(&extra)) else {
            return Err(at(219, F, "(e.get(\"extra\") or {}).items", K::Plain)(
                format!(
                    "AttributeError: '{}' object has no attribute 'items'",
                    py::tname(&extra)
                ),
            ));
        };
        for (k, v) in m {
            dict_set(&mut out, Value::String(k.clone()), v.clone());
        }
    }
    Ok(out)
}

/// Port of `env_for` (`weightless/scripts/lane.py:212`).
pub fn env_for(
    lane: serde_json::Value,
    vector_path: serde_json::Value,
    alpha: serde_json::Value,
) -> Result<serde_json::Value, String> {
    let d = env_for_v(&lane, &vector_path, &alpha).map_err(plain)?;
    Ok(Value::Object(
        d.into_iter().map(|(k, v)| (py::str(&k), v)).collect(),
    ))
}

/// `cmd_check` for any value.
pub(crate) fn cmd_check_v(name: &Value, stdout: &mut String) -> PyResult<i64> {
    const F: &str = "cmd_check";
    let lane = load_lane_v(name).map_err(at(276, F, "load_lane(name)", K::Call))?;
    let work = work_dir();
    let dest = py::join(&Value::String(work.clone()), &[name])?;
    if !py::isdir(&dest) {
        return Err(system_exit(format!(
            "lane {}: not cloned yet (run `lane up --dry-run` first or clone into {work})",
            py::str(name)
        )));
    }
    let cmds = py::get_or(&lane, "commands", json!({}))?;
    let check =
        py::get_or(&cmds, "check", Value::Null).map_err(at(282, F, "cmds.get", K::Plain))?;
    if truthy(&check) {
        proc::run(&check, Some(&Value::String(dest)), None, true, true, stdout).map_err(at(
            283,
            F,
            "run(cmds[\"check\"], cwd=dest, check=True)",
            K::Call,
        ))?;
    } else {
        stdout.push_str(&format!("lane {}: no check command\n", py::str(name)));
    }
    Ok(0)
}

/// Port of `cmd_check` (`weightless/scripts/lane.py:275`).
///
/// The original prints: write what it prints to `stdout`, which the caller then prints. `record` keeps the arguments after each call and the output; `diff` compares both.
pub fn cmd_check(
    name: serde_json::Value,
    stdout: &mut String,
) -> Result<serde_json::Value, String> {
    cmd_check_v(&name, stdout).map(Value::from).map_err(plain)
}
