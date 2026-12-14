//! `subprocess.run(argv, cwd=, env=, capture_output=, text=True)` as lane.py calls it, with
//! CPython's argument checks, PATH search (`_fork_exec`) and error texts.

use super::py::{self, PyResult, system_exit};
use super::tb::{self, K, at};
use serde_json::{Value, json};
// SPAWNS: lane.py runs git and the recipe commands through subprocess.run.
use std::process::{Command, Stdio};

/// A `subprocess.CompletedProcess`.
pub struct Completed {
    pub args: Value,
    pub returncode: i32,
    pub stdout: Option<String>,
    pub stderr: Option<String>,
}

impl Completed {
    pub fn to_value(&self) -> Value {
        json!({"$object": "CompletedProcess", "attrs": {
            "args": self.args,
            "returncode": self.returncode,
            "stdout": self.stdout,
            "stderr": self.stderr,
        }})
    }
}

/// `os.access(path, os.X_OK)`.
pub fn access_x(path: &str) -> bool {
    rustix::fs::access(py::os(path).as_os_str(), rustix::fs::Access::EXEC_OK).is_ok()
}

/// `os.makedirs(dir, exist_ok=True)`.
pub fn makedirs(dir: &str) -> PyResult<()> {
    if dir.contains('\0') {
        return Err("ValueError: embedded null byte".into());
    }
    if dir.is_empty() {
        return Err("FileNotFoundError: [Errno 2] No such file or directory: ''".into());
    }
    match std::fs::create_dir_all(py::os(dir)) {
        Ok(()) => Ok(()),
        Err(e) => Err(py::os_error(&e, Some(dir))),
    }
}

/// Prints what a function without a `stdout` parameter printed.
pub fn flush_stdout(text: &str) {
    use std::io::Write;
    let mut out = std::io::stdout().lock();
    let _ = out.write_all(text.as_bytes());
    let _ = out.flush();
}

/// Text mode decoding: strict UTF-8 (the UnicodeDecodeError carries subprocess's frames)
/// and universal newlines.
fn decode(bytes: Vec<u8>, stderr: bool) -> PyResult<String> {
    let s = String::from_utf8(bytes).map_err(|e| {
        let msg = pycompat::codecs::utf8_decode_error(e.as_bytes()).unwrap_or_default();
        tb::decode_frames(format!("UnicodeDecodeError: {msg}"), stderr)
    })?;
    if !s.contains('\r') {
        return Ok(s);
    }
    Ok(s.replace("\r\n", "\n").replace('\r', "\n"))
}

/// `os.fsencode(v)` as `_execute_child` / `_fork_exec` need it.
fn path_like(v: &Value) -> Result<String, String> {
    match v {
        Value::String(s) => Ok(s.clone()),
        other => Err(format!(
            "TypeError: expected str, bytes or os.PathLike object, not {}",
            py::tname(other)
        )),
    }
}

/// `run(argv, cwd, env, check, capture)` of lane.py. Errors carry the frames of lane.py's
/// `run` and of the standard library below it.
pub fn run(
    argv: &Value,
    cwd: Option<&Value>,
    env: Option<&[(Value, Value)]>,
    check: bool,
    capture: bool,
    stdout: &mut String,
) -> PyResult<Completed> {
    let (items, joined) =
        py::shlex_join(argv).map_err(at(81, "run", "shlex.join(argv)", K::Call))?;
    py::print(stdout, &format!("  $ {joined}")).map_err(at(
        81,
        "run",
        "print(\"  $ \" + shlex.join(argv))",
        K::Call,
    ))?;
    let sub = || tb::at_span(82, 8, 83, 57, "run");
    let popen = |e: String, site: tb::ChildSite| sub()(tb::popen_frames(e, site));
    let args: Vec<Value> = match argv {
        Value::String(_) => vec![argv.clone()],
        _ => items,
    };
    let Some(program) = args.first() else {
        return Err(popen(
            "IndexError: list index out of range".into(),
            tb::ChildSite::Dirname,
        ));
    };
    let program = match path_like(program) {
        Ok(p) => p,
        Err(e) => return Err(popen(e, tb::ChildSite::Dirname)),
    };
    let mut env_pairs: Option<Vec<(String, String)>> = None;
    if let Some(env) = env {
        let mut pairs = Vec::new();
        for (k, v) in env {
            let k = match path_like(k) {
                Ok(k) => k,
                Err(e) => return Err(popen(e, tb::ChildSite::EnvKey)),
            };
            if k.contains('=') {
                return Err(popen(
                    "ValueError: illegal environment variable name".into(),
                    tb::ChildSite::EnvEquals,
                ));
            }
            let v = match path_like(v) {
                Ok(v) => v,
                Err(e) => return Err(popen(e, tb::ChildSite::EnvValue)),
            };
            pairs.push((k, v));
        }
        env_pairs = Some(pairs);
    }
    let mut str_args = Vec::new();
    for a in &args {
        match path_like(a) {
            Ok(s) if s.contains('\0') => {
                return Err(popen(
                    "ValueError: embedded null byte".into(),
                    tb::ChildSite::ForkExec,
                ));
            }
            Ok(s) => str_args.push(s),
            Err(e) => return Err(popen(e, tb::ChildSite::ForkExec)),
        }
    }
    if let Some(pairs) = &env_pairs
        && pairs
            .iter()
            .any(|(k, v)| k.contains('\0') || v.contains('\0'))
    {
        return Err(popen(
            "ValueError: embedded null byte".into(),
            tb::ChildSite::ForkExec,
        ));
    }
    let cwd = match cwd {
        Some(c) => match path_like(c) {
            Ok(c) if c.contains('\0') => {
                return Err(popen(
                    "ValueError: embedded null byte".into(),
                    tb::ChildSite::ForkExec,
                ));
            }
            Ok(c) => Some(c),
            Err(e) => return Err(popen(e, tb::ChildSite::ForkExec)),
        },
        None => None,
    };
    // _execute_child: a name without a directory is tried in every PATH entry.
    let candidates: Vec<String> = if !py::dirname(&program).is_empty() {
        vec![program.clone()]
    } else {
        let path = match &env_pairs {
            Some(pairs) => pairs
                .iter()
                .find(|(k, _)| k == "PATH")
                .map(|(_, v)| v.clone())
                .unwrap_or_else(|| "/bin:/usr/bin".into()),
            None => pycompat::pystr::env("PATH").unwrap_or_else(|| "/bin:/usr/bin".into()),
        };
        path.split(':').map(|d| py::pjoin(&[d, &program])).collect()
    };
    if let Some(c) = &cwd {
        let fail = match std::fs::metadata(py::os(c)) {
            Err(e) => Some(e.raw_os_error().unwrap_or(2)),
            Ok(m) if !m.is_dir() => Some(20),
            Ok(_) if !access_x(c) => Some(13),
            Ok(_) => None,
        };
        if let Some(errno) = fail {
            return Err(popen(
                py::os_error(&std::io::Error::from_raw_os_error(errno), Some(c)),
                tb::ChildSite::Child,
            ));
        }
    }
    let mut saved: Option<i32> = None;
    let mut last = 2;
    let mut child = None;
    for cand in &candidates {
        // SPAWNS: subprocess.run(argv) in lane.py `run`.
        let mut cmd = Command::new(py::os(cand));
        {
            use std::os::unix::process::CommandExt;
            cmd.arg0(py::os(&program));
        }
        cmd.args(str_args[1..].iter().map(|a| py::os(a)));
        if let Some(c) = &cwd {
            cmd.current_dir(py::os(c));
        }
        if let Some(pairs) = &env_pairs {
            cmd.env_clear();
            cmd.envs(pairs.iter().map(|(k, v)| (py::os(k), py::os(v))));
        }
        if capture {
            cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
        }
        match cmd.spawn() {
            Ok(c) => {
                child = Some(c);
                break;
            }
            Err(e) => {
                let errno = e.raw_os_error().unwrap_or(2);
                last = errno;
                if errno != 2 && errno != 20 && saved.is_none() {
                    saved = Some(errno);
                }
            }
        }
    }
    let Some(child) = child else {
        let errno = saved.unwrap_or(last);
        return Err(popen(
            py::os_error(&std::io::Error::from_raw_os_error(errno), Some(&program)),
            tb::ChildSite::Child,
        ));
    };
    let out = child
        .wait_with_output()
        .map_err(|e| py::os_error(&e, None))?;
    let returncode = {
        use std::os::unix::process::ExitStatusExt;
        out.status
            .code()
            .or_else(|| out.status.signal().map(|s| -s))
            .unwrap_or(-1)
    };
    let (so, se) = if capture {
        (
            Some(decode(out.stdout, false).map_err(sub())?),
            Some(decode(out.stderr, true).map_err(sub())?),
        )
    } else {
        (None, None)
    };
    if let Some(s) = &so
        && !s.is_empty()
    {
        stdout.push_str(py::tail_chars(s, 4000));
    }
    if check && returncode != 0 {
        return Err(system_exit(format!(
            "FAILED ({returncode}): {joined}\n{}",
            py::tail_chars(se.as_deref().unwrap_or(""), 800)
        )));
    }
    Ok(Completed {
        args: argv.clone(),
        returncode,
        stdout: so,
        stderr: se,
    })
}
