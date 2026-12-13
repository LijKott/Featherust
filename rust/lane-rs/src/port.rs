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

use py::{PyResult, getitem, system_exit, truthy};
use serde_json::{Map, Value, json};

/// `SCHEMA`.
pub(crate) const SCHEMA: &str = "weightless/lane/1";

/// `LANES_DIR`: `<root>/lanes`.
pub(crate) fn lanes_dir() -> String {
    py::pjoin(&[&pycompat::root().to_string_lossy(), "lanes"])
}

/// `WORK`: `~/.cache/weightless-lanes`.
pub(crate) fn work_dir() -> String {
    py::pjoin(&[&expanduser("~"), ".cache", "weightless-lanes"])
}

/// `os.path.expanduser` (HOME, else the password database).
pub(crate) fn expanduser(path: &str) -> String {
    if !path.starts_with('~') {
        return path.to_string();
    }
    let i = path[1..].find('/').map_or(path.len(), |i| i + 1);
    if i != 1 {
        // ~user: not reached by lane.py's own paths; leave it as Python does when unknown.
        return path.to_string();
    }
    let home = match std::env::var("HOME") {
        Ok(h) => h,
        Err(_) => return path.to_string(),
    };
    let home = if home == "/" {
        String::new()
    } else {
        home.trim_end_matches('/').to_string()
    };
    let out = format!("{home}{}", &path[i..]);
    if out.is_empty() { "/".to_string() } else { out }
}

/// `_merge(base, over)`: recursive dict merge, override values win.
fn merge(base: &mut Map<String, Value>, over: &Map<String, Value>) {
    for (k, v) in over {
        match (v, base.get_mut(k)) {
            (Value::Object(ov), Some(Value::Object(bv))) if py::is_dict(v) => merge(bv, ov),
            _ => {
                base.insert(k.clone(), v.clone());
            }
        }
    }
}

/// `load_lane(name)` for any value.
pub(crate) fn load_lane_v(name: &Value) -> PyResult<Value> {
    let ld = Value::String(lanes_dir());
    let path = py::join(&ld, &[name, &json!("weightless.json")])?;
    if !py::isfile(&path) {
        return Err(system_exit(format!("lane {}: no {path}", py::repr(name))));
    }
    let mut lane = py::json_load(&path)?;
    let local = py::join(&ld, &[name, &json!("weightless.local.json")])?;
    if py::isfile(&local) {
        let over = py::json_load(&local)?;
        if !py::is_dict(&lane) {
            return Err(format!(
                "AttributeError: '{}' object has no attribute 'get'",
                py::tname(&lane)
            ));
        }
        let Value::Object(over) = &over else {
            return Err(format!(
                "AttributeError: '{}' object has no attribute 'items'",
                py::tname(&over)
            ));
        };
        if let Value::Object(base) = &mut lane {
            merge(base, over);
        }
    }
    let schema = py::get(&lane, "schema")?;
    if schema.and_then(Value::as_str) != Some(SCHEMA) {
        return Err(system_exit(format!(
            "lane {}: schema {} != {} (refusing)",
            py::repr(name),
            py::repr(schema.unwrap_or(&Value::Null)),
            pycompat::str_repr(SCHEMA)
        )));
    }
    let dir = py::join(&ld, &[name])?;
    if let Value::Object(m) = &mut lane {
        m.insert("_dir".into(), Value::String(dir));
    }
    Ok(lane)
}

/// Port of `load_lane` (`weightless/scripts/lane.py:40`).
pub fn load_lane(name: serde_json::Value) -> Result<serde_json::Value, String> {
    load_lane_v(&name)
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
        other => Err(format!(
            "TypeError: unsupported format string passed to {}.__format__",
            py::tname(other)
        )),
    }
}

/// Port of `list_lanes` (`weightless/scripts/lane.py:57`).
///
/// The original prints: write what it prints to `stdout`, which the caller then prints. `record` keeps the arguments after each call and the output; `diff` compares both.
pub fn list_lanes(stdout: &mut String) -> Result<serde_json::Value, String> {
    let dir = lanes_dir();
    let entries = std::fs::read_dir(&dir).map_err(|e| py::os_error(&e, Some(&dir)))?;
    let mut names: Vec<String> = entries
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|d| py::isfile(&py::pjoin(&[&dir, d, "weightless.json"])))
        .collect();
    names.sort();
    let mut rows = Vec::new();
    for n in &names {
        let lane = load_lane_v(&Value::String(n.clone()))?;
        let field = |k: &str, sub: &str| -> PyResult<Value> {
            let o = py::get_or(&lane, k, json!({}))?;
            py::get_or(&o, sub, json!("?"))
        };
        rows.push((
            n.clone(),
            field("pin", "ref")?,
            field("glp", "placement")?,
            py::get_or(&lane, "last_verified", json!("?"))?,
            py::get_or(&lane, "homepage", json!(""))?,
        ));
    }
    for (n, r, place, verified, home) in rows {
        stdout.push_str(&format!(
            "  {} pin={} {} verified={}  {}\n",
            pycompat::fmt::format_str("<22", &n),
            format_left(&r, 10)?,
            format_left(&place, 7)?,
            py::str(&verified),
            py::str(&home)
        ));
    }
    Ok(json!(0))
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

/// `sha256_file(path)` for any value.
pub(crate) fn sha256_v(path: &Value) -> PyResult<String> {
    use sha2::{Digest, Sha256};
    let bytes = match path {
        Value::String(p) => py::read_bytes(p)?,
        Value::Bool(b) => read_fd(i64::from(*b))?,
        Value::Number(n) if !n.is_f64() => read_fd(n.as_i64().unwrap_or(i64::MAX))?,
        other => {
            return Err(format!(
                "TypeError: expected str, bytes or os.PathLike object, not {}",
                py::tname(other)
            ));
        }
    };
    let digest = Sha256::digest(&bytes);
    Ok(digest.iter().map(|b| format!("{b:02x}")).collect())
}

/// `sha256_file` on a path string.
pub(crate) fn sha256_path(path: &str) -> PyResult<String> {
    sha256_v(&Value::String(path.to_string()))
}

/// Port of `sha256_file` (`weightless/scripts/lane.py:72`).
pub fn sha256_file(path: serde_json::Value) -> Result<serde_json::Value, String> {
    sha256_v(&path).map(Value::String)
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
    let r = proc::run(&argv, cwd.as_ref(), env.as_ref(), check, capture, stdout)?;
    Ok(r.to_value())
}

/// `lane_config_vector(repo_dir, lane)` for any values: `Some([repo, revision, file, sha])`.
pub(crate) fn lane_config_vector_v(repo_dir: &Value, lane: &Value) -> PyResult<Option<Vec<Value>>> {
    let glp = py::get_or(lane, "glp", json!({}))?;
    let cfg = py::get_or(&glp, "config", json!({}))?;
    let rel = py::get_or(&cfg, "path", json!(""))?;
    let path = py::join(repo_dir, &[&rel])?;
    let key = py::get_or(&cfg, "key", Value::Null)?;
    let fields = py::get_or(&cfg, "fields", json!({}))?;
    if !py::isfile(&path) || !truthy(&key) {
        return Ok(None);
    }
    let doc = match py::json_load(&path) {
        Ok(d) => d,
        Err(e) if e.starts_with("json.decoder.JSONDecodeError") => return Ok(None),
        Err(e) => return Err(e),
    };
    let block = py::get_any(&doc, &key)?
        .cloned()
        .unwrap_or_else(|| json!({}));
    let mut out = Vec::new();
    for w in ["repo", "revision", "file", "sha256"] {
        let wv = json!(w);
        let name = py::get_or(&fields, w, wv)?;
        match py::get_any(&block, &name)? {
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
    Ok(match lane_config_vector_v(&repo_dir, &lane)? {
        Some(t) => json!({"$tuple": t}),
        None => Value::Null,
    })
}

/// `shutil_which(prog)`: the first executable regular file named `prog` on PATH.
pub(crate) fn shutil_which(prog: &str) -> Option<String> {
    let path = std::env::var("PATH").unwrap_or_default();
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
    let dest = py::join(work, &[&json!("vectors"), fname])?;
    if py::isfile(&dest) && Value::String(sha256_path(&dest)?) == *sha {
        return Ok(dest);
    }
    let dir = py::dirname(&dest);
    proc::makedirs(&dir)?;
    match shutil_which("hf") {
        Some(cli) => {
            let argv = json!([cli, repo, fname, "--revision", revision, "--local-dir", dir]);
            let mut argv = argv;
            if let Value::Array(a) = &mut argv {
                a.insert(1, json!("download"));
            }
            proc::run(&argv, None, None, true, true, stdout)?;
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
    let got = sha256_path(&dest)?;
    if Value::String(got.clone()) != *sha {
        let sha_s = match sha {
            Value::String(s) => s.clone(),
            other => {
                return Err(format!(
                    "TypeError: '{}' object is not subscriptable",
                    py::tname(other)
                ));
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
    r.map(Value::String)
}

/// `verify_vector` for any values.
pub(crate) fn verify_vector_v(
    path: &Value,
    expected_sha: &Value,
    stdout: &mut String,
) -> PyResult<String> {
    let got = sha256_v(path)?;
    if truthy(expected_sha) && Value::String(got.clone()) != *expected_sha {
        let exp = match expected_sha {
            Value::String(s) => head(s, 16).to_string(),
            Value::Array(a) => py::repr(&Value::Array(a.iter().take(16).cloned().collect())),
            other => {
                return Err(format!(
                    "TypeError: '{}' object is not subscriptable",
                    py::tname(other)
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
    verify_vector_v(&path, &expected_sha, stdout).map(Value::String)
}

/// `sorted(values)` of strings (other mixes are not orderable here: TypeError).
fn sorted_values(fields: &Value) -> PyResult<Vec<Value>> {
    let Value::Object(m) = fields else {
        return Err(format!(
            "AttributeError: '{}' object has no attribute 'values'",
            py::tname(fields)
        ));
    };
    if !py::is_dict(fields) {
        return Err(format!(
            "AttributeError: '{}' object has no attribute 'values'",
            py::tname(fields)
        ));
    }
    let mut vals: Vec<Value> = m.values().cloned().collect();
    if vals.iter().all(|v| v.is_string()) {
        vals.sort_by(|a, b| a.as_str().cmp(&b.as_str()));
        return Ok(vals);
    }
    let nums: Option<Vec<f64>> = vals
        .iter()
        .map(|v| match v {
            Value::Number(n) => n.as_f64(),
            Value::Bool(b) => Some(f64::from(u8::from(*b))),
            _ => None,
        })
        .collect();
    if let Some(nums) = nums {
        let mut idx: Vec<usize> = (0..vals.len()).collect();
        idx.sort_by(|&a, &b| {
            nums[a]
                .partial_cmp(&nums[b])
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        return Ok(idx.into_iter().map(|i| vals[i].clone()).collect());
    }
    if vals.len() <= 1 {
        return Ok(vals);
    }
    Err(format!(
        "TypeError: '<' not supported between instances of '{}' and '{}'",
        py::tname(&vals[1]),
        py::tname(&vals[0])
    ))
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
    let cfg = getitem(getitem(lane, "glp")?, "config")?;
    let cfg_path = getitem(cfg, "path")?;
    let path = py::join(repo_dir, &[cfg_path])?;
    let key = getitem(cfg, "key")?;
    let fields = getitem(cfg, "fields")?;
    if truthy(dry) {
        let vals = sorted_values(fields)?;
        stdout.push_str(&format!(
            "  $ verify {}#{} has fields {}{}\n",
            py::str(cfg_path),
            py::str(key),
            py::repr(&Value::Array(vals)),
            if truthy(vector_path) {
                "; render file+sha from the vector"
            } else {
                ""
            }
        ));
        return Ok(());
    }
    if !py::isfile(&path) {
        return Err(system_exit(format!("lane config missing: {path}")));
    }
    let doc = py::json_load(&path)?;
    let has_key = match &doc {
        Value::Object(m) if py::is_dict(&doc) => match key {
            Value::String(k) => m.contains_key(k),
            Value::Array(_) => return Err("TypeError: unhashable type: 'list'".into()),
            k if py::is_dict(k) => return Err("TypeError: unhashable type: 'dict'".into()),
            _ => false,
        },
        Value::Array(a) => a.contains(key),
        Value::String(s) => match key {
            Value::String(k) => s.contains(k.as_str()),
            other => {
                return Err(format!(
                    "TypeError: 'in <string>' requires string as left operand, not {}",
                    py::tname(other)
                ));
            }
        },
        other => {
            return Err(format!(
                "TypeError: argument of type '{}' is not a container or iterable",
                py::tname(other)
            ));
        }
    };
    if !has_key {
        return Err(system_exit(format!(
            "{path} has no {} block (refusing)",
            py::repr(key)
        )));
    }
    if vector_path.is_null() && alpha.is_null() {
        let cur = lane_config_vector_v(repo_dir, lane)?;
        let Some(cur) = cur else {
            return Err(system_exit(format!(
                "{path}: glp block incomplete (need repo/revision/file/sha256)"
            )));
        };
        stdout.push_str(&format!(
            "  config glp: {} @ {} (recipe's own pin)\n",
            py::str(&cur[2]),
            slice12(&cur[1])?
        ));
        return Ok(());
    }
    if vector_path.is_null() {
        return Err(system_exit(
            "--alpha without --vector is refused: a new alpha belongs to a new vector (alpha lives in the file's alpha_default)",
        ));
    }
    let sha = sha256_v(vector_path)?;
    stdout.push_str("  NOTE: config render records the vector path + sha; repo/revision must be supplied by the vector's publisher fields, kept as-is\n");
    let vp = py::fspath(vector_path)?;
    let base = py::basename(vp).to_string();
    let mut doc = doc;
    let file_key = py::get_or(fields, "file", json!("file"))?;
    let sha_key = py::get_or(fields, "sha256", json!("sha256"))?;
    let block = match (&mut doc, key) {
        (Value::Object(m), Value::String(k)) => m.get_mut(k),
        _ => None,
    };
    let Some(block) = block else {
        return Err("TypeError: 'NoneType' object does not support item assignment".into());
    };
    let Value::Object(bm) = block else {
        return Err(format!(
            "TypeError: '{}' object does not support item assignment",
            py::tname(block)
        ));
    };
    for (k, v) in [(&file_key, base.clone()), (&sha_key, sha.clone())] {
        match k {
            Value::String(k) => {
                bm.insert(k.clone(), Value::String(v));
            }
            Value::Array(_) => return Err("TypeError: unhashable type: 'list'".into()),
            other => {
                // A non-str key becomes a str key in JSON output.
                bm.insert(py::str(other), Value::String(v));
            }
        }
    }
    let text = pycompat::json::dumps_py_with(&py::to_pyjson(&doc), Some(2), true, false, None);
    std::fs::write(&path, format!("{text}\n")).map_err(|e| py::os_error(&e, Some(&path)))?;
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
    render_config_v(&repo_dir, &lane, &vector_path, &alpha, &dry, stdout)
}

/// `env_for` for any values, as ordered (key, value) pairs.
pub(crate) fn env_for_v(
    lane: &Value,
    vector_path: &Value,
    alpha: &Value,
) -> PyResult<Map<String, Value>> {
    let glp = py::get_or(lane, "glp", json!({}))?;
    let e = py::get_or(&glp, "env", json!({}))?;
    let mut out = Map::new();
    let key_of = |k: &Value| -> PyResult<String> {
        match k {
            Value::String(s) => Ok(s.clone()),
            Value::Array(_) => Err("TypeError: unhashable type: 'list'".into()),
            k if py::is_dict(k) => Err("TypeError: unhashable type: 'dict'".into()),
            other => Ok(py::repr(other)),
        }
    };
    if let Some(p) = py::get(&e, "path")?.filter(|p| truthy(p)) {
        let v = if truthy(vector_path) {
            vector_path.clone()
        } else {
            json!("")
        };
        out.insert(key_of(p)?, v);
    }
    if !alpha.is_null()
        && let Some(a) = py::get(&e, "alpha")?.filter(|a| truthy(a))
    {
        out.insert(key_of(a)?, Value::String(py::str(alpha)));
    }
    let extra = py::get_or(&e, "extra", Value::Null)?;
    if truthy(&extra) {
        let Value::Object(m) = &extra else {
            return Err(format!(
                "AttributeError: '{}' object has no attribute 'items'",
                py::tname(&extra)
            ));
        };
        if !py::is_dict(&extra) {
            return Err(format!(
                "AttributeError: '{}' object has no attribute 'items'",
                py::tname(&extra)
            ));
        }
        for (k, v) in m {
            out.insert(k.clone(), v.clone());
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
    env_for_v(&lane, &vector_path, &alpha).map(Value::Object)
}

/// `cmd_check` for any value.
pub(crate) fn cmd_check_v(name: &Value, stdout: &mut String) -> PyResult<i64> {
    let lane = load_lane_v(name)?;
    let work = work_dir();
    let dest = py::join(&Value::String(work.clone()), &[name])?;
    if !py::isdir(&dest) {
        return Err(system_exit(format!(
            "lane {}: not cloned yet (run `lane up --dry-run` first or clone into {work})",
            py::str(name)
        )));
    }
    let cmds = py::get_or(&lane, "commands", json!({}))?;
    let check = py::get_or(&cmds, "check", Value::Null)?;
    if truthy(&check) {
        proc::run(&check, Some(&Value::String(dest)), None, true, true, stdout)?;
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
    cmd_check_v(&name, stdout).map(Value::from)
}
