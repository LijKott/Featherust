//! `python3 scripts/lane.py list | up <name> [...] | check <name>` (lane.py `main`, with
//! `clone_at_pin` and `cmd_up`).

use super::py::{self, PyResult, system_exit, truthy};
use super::{cmd_check_v, env_for_v, lane_config_vector_v, load_lane_v, proc, work_dir};
use pycompat::argparse::{Arg, ArgumentParser, Type};
use serde_json::{Map, Value, json};
use std::io::Write;

fn parser() -> ArgumentParser {
    let mut p = ArgumentParser::new("weightless lane")
        .description("weightless lane — deploy a serving recipe with a GLP vector.");
    let sub = p.add_subparsers("cmd");
    sub.required(true);
    sub.add_parser("list", None);
    let up = sub.add_parser("up", None);
    up.add(Arg::positional("name"));
    up.add(Arg::option(&["--ref"]).default_str(""));
    up.add(Arg::option(&["--vector"]).default_str(""));
    up.add(Arg::option(&["--alpha"]).typ(Type::Float).default_none());
    up.add(Arg::option(&["--dry-run"]).store_true());
    let ck = sub.add_parser("check", None);
    ck.add(Arg::positional("name"));
    p
}

/// lane.py `main`; `argv[0]` is `"lane"`.
pub fn main(argv: &[String]) -> i32 {
    let args = argv.get(1..).unwrap_or(&[]);
    let ns = match parser().parse_args(args) {
        Ok(ns) => ns,
        Err(exit) => return exit.emit(),
    };
    let mut out = String::new();
    let cmd = ns.get_str("cmd").unwrap_or_default();
    let name = Value::String(ns.get_str("name").unwrap_or_default());
    let r = match cmd.as_str() {
        "list" => super::list_lanes(&mut out).map(|_| 0),
        "up" => {
            let vector = ns.get_str("vector").filter(|v| !v.is_empty());
            let alpha = ns.get_float("alpha");
            cmd_up(
                &name,
                &ns.get_str("ref").unwrap_or_default(),
                vector.as_deref(),
                alpha,
                ns.get_bool("dry_run"),
                &mut out,
            )
        }
        "check" => cmd_check_v(&name, &mut out).map(|c| c as i32),
        _ => Ok(0),
    };
    let mut o = std::io::stdout().lock();
    let _ = o.write_all(out.as_bytes());
    let _ = o.flush();
    match r {
        Ok(c) => c,
        Err(e) => {
            let mut stderr = std::io::stderr().lock();
            match e.strip_prefix("SystemExit: ") {
                Some(msg) => {
                    let _ = writeln!(stderr, "{msg}");
                }
                None => {
                    let _ = writeln!(stderr, "Traceback (most recent call last):\n{e}");
                }
            }
            1
        }
    }
}

fn s(v: &Value) -> String {
    py::str(v)
}

/// `clone_at_pin(lane, ref, dry)`.
fn clone_at_pin(lane: &Value, r: &str, dry: bool, out: &mut String) -> PyResult<String> {
    let home = s(py::getitem(lane, "homepage")?);
    let work = work_dir();
    let checkout = py::get_or(lane, "checkout", Value::Null)?;
    let mut dest = if truthy(&checkout) {
        super::expanduser(&s(&checkout))
    } else {
        super::expanduser(&py::pjoin(&[&work, &s(py::getitem(lane, "name")?)]))
    };
    if !py::isdir(&py::pjoin(&[&dest, ".git"])) {
        dest = py::pjoin(&[&work, &s(py::getitem(lane, "name")?)]);
    }
    let run = |argv: Value, out: &mut String| proc::run(&argv, None, None, true, true, out);
    if py::isdir(&py::pjoin(&[&dest, ".git"])) {
        if dry {
            out.push_str(&format!(
                "  $ git -C {dest} fetch origin {r} && git checkout <pin> (existing checkout)\n"
            ));
            return Ok(dest);
        }
        run(
            json!(["git", "-C", dest, "fetch", "--depth", "200", "origin", r]),
            out,
        )?;
        run(
            json!(["git", "-C", dest, "checkout", "--detach", "FETCH_HEAD"]),
            out,
        )?;
        let rev = run(json!(["git", "-C", dest, "rev-parse", "HEAD"]), out)?;
        let rev = rev.stdout.unwrap_or_default();
        out.push_str(&format!(
            "  checkout {dest} pinned: {}\n",
            super::head(rev.trim(), 12)
        ));
        return Ok(dest);
    }
    if dry {
        out.push_str(&format!(
            "  $ git clone --depth 50 {home} {dest} (or fetch + checkout {r})\n"
        ));
        return Ok(dest);
    }
    proc::makedirs(&work)?;
    run(
        json!(["git", "clone", "--depth", "50", "--branch", r, home, dest]),
        out,
    )?;
    let rev = run(json!(["git", "-C", dest, "rev-parse", "HEAD"]), out)?;
    let rev = rev.stdout.unwrap_or_default();
    out.push_str(&format!("  pinned: {}\n", super::head(rev.trim(), 12)));
    Ok(dest)
}

/// `cmd_up(name, ref, vector_path, alpha, dry)`.
fn cmd_up(
    name: &Value,
    r: &str,
    vector_path: Option<&str>,
    alpha: Option<f64>,
    dry: bool,
    out: &mut String,
) -> PyResult<i32> {
    let lane = load_lane_v(name)?;
    let r = if r.is_empty() {
        let pin = py::get_or(&lane, "pin", json!({}))?;
        s(&py::get_or(&pin, "ref", json!("main"))?)
    } else {
        r.to_string()
    };
    out.push_str(&format!(
        "lane up: {} @ {r}{}\n",
        s(name),
        if dry { " [dry-run]" } else { "" }
    ));
    let repo_dir = clone_at_pin(&lane, &r, dry, out)?;
    let repo_v = Value::String(repo_dir.clone());
    let glp = py::get_or(&lane, "glp", json!({}))?;
    let place = py::get_or(&glp, "placement", Value::Null)?;
    let mut env = Map::new();
    for (k, v) in std::env::vars_os() {
        env.insert(
            k.to_string_lossy().into_owned(),
            Value::String(v.to_string_lossy().into_owned()),
        );
    }
    let vec_v = vector_path.map_or(Value::Null, |v| Value::String(v.to_string()));
    let alpha_v = alpha.map_or(Value::Null, py::float_value);
    match place.as_str() {
        Some("config") => {
            if let Some(v) = vector_path {
                super::verify_vector_v(&Value::String(v.to_string()), &Value::Null, out)?;
            }
            super::render_config_v(&repo_v, &lane, &vec_v, &alpha_v, &json!(dry), out)?;
        }
        Some("env") => {
            if let Some(v) = vector_path {
                super::verify_vector_v(&Value::String(v.to_string()), &Value::Null, out)?;
            }
            let e = env_for_v(&lane, &vec_v, &alpha_v)?;
            let mut keys: Vec<&String> = e.keys().collect();
            keys.sort();
            out.push_str(&format!(
                "  env: [{}]\n",
                keys.iter()
                    .map(|k| pycompat::str_repr(k))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
            for (k, v) in e {
                env.insert(k, v);
            }
        }
        Some("self") => {
            let selfv = py::getitem(&glp, "self")?;
            let prep = py::get_or(selfv, "prepare", Value::Null)?;
            if truthy(&prep) {
                let vdir = py::pjoin(&[&repo_dir, ".weightless"]);
                let mut argv = Vec::new();
                for a in py::iterate(&prep)? {
                    match a {
                        Value::String(a) => {
                            argv.push(Value::String(a.replace("{vector_dir}", &vdir)))
                        }
                        other => {
                            return Err(format!(
                                "AttributeError: '{}' object has no attribute 'replace'",
                                py::tname(&other)
                            ));
                        }
                    }
                }
                if !dry {
                    proc::makedirs(&vdir)?;
                }
                proc::run(
                    &Value::Array(argv),
                    Some(&repo_v),
                    Some(&Value::Object(env.clone())),
                    true,
                    true,
                    out,
                )?;
            } else if let Some(cur) = lane_config_vector_v(&repo_v, &lane)?
                && !dry
            {
                super::fetch_vector_v(&cur[0], &cur[1], &cur[2], &cur[3], &repo_v, out)?;
            }
        }
        _ => {
            return Err(system_exit(format!(
                "lane {}: unknown placement {}",
                s(name),
                py::repr(&place)
            )));
        }
    }
    let env_v = Value::Object(env);
    let cmds = py::get_or(&lane, "commands", json!({}))?;
    let check = py::get_or(&cmds, "check", Value::Null)?;
    if truthy(&check) {
        if dry {
            out.push_str(&format!("  $ {}\n", py::shlex_join(&check)?.1));
        } else {
            proc::run(&check, Some(&repo_v), Some(&env_v), true, true, out)?;
        }
    }
    let up = py::get_or(&cmds, "up", Value::Null)?;
    if !truthy(&up) {
        return Err(system_exit(format!(
            "lane {}: no commands.up declared",
            s(name)
        )));
    }
    if dry {
        out.push_str(&format!("  $ {}\n", py::shlex_join(&up)?.1));
        out.push_str("dry-run: nothing executed\n");
        return Ok(0);
    }
    let res = proc::run(&up, Some(&repo_v), Some(&env_v), true, true, out)?;
    let verify = py::get_or(&lane, "verify", json!({}))?;
    let boot = py::get_or(&verify, "boot_line", Value::Null)?;
    if truthy(&boot) {
        let text = format!(
            "{}{}",
            res.stdout.unwrap_or_default(),
            res.stderr.unwrap_or_default()
        );
        let found = text.contains(&s(&boot));
        out.push_str(&format!(
            "  verify: boot line {} {}\n",
            py::repr(&boot),
            if found {
                "FOUND — steering armed"
            } else {
                "ABSENT — the boot is stock"
            }
        ));
    }
    Ok(0)
}
