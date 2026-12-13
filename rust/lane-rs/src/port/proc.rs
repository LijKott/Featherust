//! `subprocess.run(argv, cwd=, env=, capture_output=, text=True)` as lane.py calls it, with
//! CPython's argument checks, PATH search (`_fork_exec`) and error texts.

use super::py::{self, PyResult, system_exit};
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
    rustix::fs::access(path, rustix::fs::Access::EXEC_OK).is_ok()
}

/// `os.makedirs(dir, exist_ok=True)`.
pub fn makedirs(dir: &str) -> PyResult<()> {
    if dir.contains('\0') {
        return Err("ValueError: embedded null byte".into());
    }
    if dir.is_empty() {
        return Err("FileNotFoundError: [Errno 2] No such file or directory: ''".into());
    }
    match std::fs::create_dir_all(dir) {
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

/// Text mode decoding: strict UTF-8 and universal newlines.
fn decode(bytes: Vec<u8>) -> PyResult<String> {
    let s = String::from_utf8(bytes).map_err(|e| {
        let pos = e.utf8_error().valid_up_to();
        format!("UnicodeDecodeError: 'utf-8' codec can't decode byte in position {pos}: invalid start byte")
    })?;
    if !s.contains('\r') {
        return Ok(s);
    }
    Ok(s.replace("\r\n", "\n").replace('\r', "\n"))
}

fn str_arg<'a>(v: &'a Value, what: &str) -> PyResult<&'a str> {
    match v {
        Value::String(s) if s.contains('\0') => Err("ValueError: embedded null byte".into()),
        Value::String(s) => Ok(s),
        other => Err(format!(
            "TypeError: expected str, bytes or os.PathLike object, not {}{what}",
            py::tname(other)
        )),
    }
}

/// `run(argv, cwd, env, check, capture)` of lane.py.
pub fn run(
    argv: &Value,
    cwd: Option<&Value>,
    env: Option<&Value>,
    check: bool,
    capture: bool,
    stdout: &mut String,
) -> PyResult<Completed> {
    let (_, joined) = py::shlex_join(argv)?;
    stdout.push_str(&format!("  $ {joined}\n"));
    let args: Vec<String> = match argv {
        Value::String(s) => vec![s.clone()],
        other => py::iterate(other)?
            .into_iter()
            .map(|v| v.as_str().unwrap_or_default().to_string())
            .collect(),
    };
    let Some(program) = args.first().cloned() else {
        return Err("IndexError: list index out of range".into());
    };
    let mut env_pairs: Option<Vec<(String, String)>> = None;
    if let Some(env) = env {
        let Value::Object(m) = env else {
            return Err(format!(
                "AttributeError: '{}' object has no attribute 'items'",
                py::tname(env)
            ));
        };
        if !py::is_dict(env) {
            return Err(format!(
                "AttributeError: '{}' object has no attribute 'items'",
                py::tname(env)
            ));
        }
        let mut pairs = Vec::new();
        for (k, v) in m {
            if k.contains('=') {
                return Err("ValueError: illegal environment variable name".into());
            }
            pairs.push((k.clone(), str_arg(v, "")?.to_string()));
        }
        env_pairs = Some(pairs);
    }
    for a in &args {
        if a.contains('\0') {
            return Err("ValueError: embedded null byte".into());
        }
    }
    let cwd = match cwd {
        Some(c) => Some(str_arg(c, "")?.to_string()),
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
            None => std::env::var("PATH").unwrap_or_else(|_| "/bin:/usr/bin".into()),
        };
        path.split(':').map(|d| py::pjoin(&[d, &program])).collect()
    };
    if let Some(c) = &cwd {
        let fail = match std::fs::metadata(c) {
            Err(e) => Some(e.raw_os_error().unwrap_or(2)),
            Ok(m) if !m.is_dir() => Some(20),
            Ok(_) if !access_x(c) => Some(13),
            Ok(_) => None,
        };
        if let Some(errno) = fail {
            return Err(py::os_error(
                &std::io::Error::from_raw_os_error(errno),
                Some(c),
            ));
        }
    }
    let mut saved: Option<i32> = None;
    let mut last = 2;
    let mut child = None;
    for cand in &candidates {
        // SPAWNS: subprocess.run(argv) in lane.py `run`.
        let mut cmd = Command::new(cand);
        {
            use std::os::unix::process::CommandExt;
            cmd.arg0(&program);
        }
        cmd.args(&args[1..]);
        if let Some(c) = &cwd {
            cmd.current_dir(c);
        }
        if let Some(pairs) = &env_pairs {
            cmd.env_clear();
            cmd.envs(pairs.iter().map(|(k, v)| (k.as_str(), v.as_str())));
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
        return Err(py::os_error(
            &std::io::Error::from_raw_os_error(errno),
            Some(&program),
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
        (Some(decode(out.stdout)?), Some(decode(out.stderr)?))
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
    let args_v = match argv {
        Value::String(_) => argv.clone(),
        other => other.clone(),
    };
    Ok(Completed {
        args: args_v,
        returncode,
        stdout: so,
        stderr: se,
    })
}
