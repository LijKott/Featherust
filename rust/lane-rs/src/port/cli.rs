//! `python3 scripts/lane.py list | up <name> [...] | check <name>` (lane.py `main`, with
//! `clone_at_pin` and `cmd_up`).

use super::py::{self, PyResult, system_exit, truthy};
use super::tb::{self, K, at};
use super::{
    PyDict, cmd_check_v, dict_set, env_for_v, lane_config_vector_v, load_lane_v, proc, work_dir,
};
use pycompat::argparse::{Arg, ArgumentParser, Type};
use serde_json::{Value, json};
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
        "list" => super::list_lanes_v(&mut out).map(|c| c as i32).map_err(at(
            304,
            "main",
            "list_lanes()",
            K::Call,
        )),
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
            .map_err(at(
                306,
                "main",
                "cmd_up(a.name, a.ref, a.vector or None, a.alpha, a.dry_run)",
                K::Call,
            ))
        }
        "check" => cmd_check_v(&name, &mut out).map(|c| c as i32).map_err(at(
            308,
            "main",
            "cmd_check(a.name)",
            K::Call,
        )),
        _ => Ok(0),
    };
    let mut o = std::io::stdout().lock();
    let _ = o.write_all(&py::stdout_bytes(&out));
    let _ = o.flush();
    match r {
        Ok(c) => c,
        Err(e) => {
            let mut stderr = std::io::stderr().lock();
            match e.strip_prefix("SystemExit: ") {
                Some(msg) => {
                    let msg = pycompat::traceback::message(msg);
                    let _ = writeln!(stderr, "{}", pycompat::pystr::backslashreplace(msg));
                }
                None => {
                    let e = at(312, "<module>", "main()", K::Call)(e);
                    let text = pycompat::traceback::report(&e);
                    let _ = stderr.write_all(pycompat::pystr::backslashreplace(&text).as_bytes());
                }
            }
            1
        }
    }
}

fn s(v: &Value) -> String {
    py::str(v)
}

/// `os.path.join(WORK, lane["name"])` at a line of `clone_at_pin`.
fn work_join(lane: &Value, line: usize) -> PyResult<String> {
    const F: &str = "clone_at_pin";
    let name = py::getitem(lane, "name").map_err(at(line, F, "lane[\"name\"]", K::Sub))?;
    py::join(&Value::String(work_dir()), &[name])
        .map_err(|e| at(line, F, "os.path.join(WORK, lane[\"name\"])", K::Call)(tb::join_frames(e)))
}

/// `clone_at_pin(lane, ref, dry)`.
fn clone_at_pin(lane: &Value, r: &Value, dry: bool, out: &mut String) -> PyResult<String> {
    const F: &str = "clone_at_pin";
    let home = py::getitem(lane, "homepage")
        .map_err(at(97, F, "lane[\"homepage\"]", K::Sub))?
        .clone();
    let work = work_dir();
    let checkout = py::get_or(lane, "checkout", Value::Null)?;
    let target = if truthy(&checkout) {
        checkout
    } else {
        Value::String(work_join(lane, 98)?)
    };
    let mut dest = match &target {
        Value::String(t) => super::expanduser(t),
        other => {
            return Err(at(
                98,
                F,
                "os.path.expanduser(lane.get(\"checkout\") or os.path.join(WORK, lane[\"name\"]))",
                K::Call,
            )(tb::expanduser_frames(format!(
                "TypeError: expected str, bytes or os.PathLike object, not {}",
                py::tname(other)
            ))));
        }
    };
    if !py::isdir(&py::pjoin(&[&dest, ".git"])) {
        dest = work_join(lane, 101)?;
    }
    let dv = Value::String(dest.clone());
    let run = |argv: Value, line: usize, seg: &str, out: &mut String| {
        proc::run(&argv, None, None, true, true, out).map_err(at(line, F, seg, K::Call))
    };
    if py::isdir(&py::pjoin(&[&dest, ".git"])) {
        if dry {
            py::print(
                out,
                &format!(
                    "  $ git -C {dest} fetch origin {} && git checkout <pin> (existing checkout)",
                    s(r)
                ),
            )
            .map_err(at(
                104,
                F,
                "print(f\"  $ git -C {dest} fetch origin {ref} && git checkout <pin> (existing checkout)\")",
                K::Call,
            ))?;
            return Ok(dest);
        }
        run(
            json!(["git", "-C", dv, "fetch", "--depth", "200", "origin", r]),
            106,
            "run([\"git\", \"-C\", dest, \"fetch\", \"--depth\", \"200\", \"origin\", ref])",
            out,
        )?;
        run(
            json!(["git", "-C", dv, "checkout", "--detach", "FETCH_HEAD"]),
            107,
            "run([\"git\", \"-C\", dest, \"checkout\", \"--detach\", \"FETCH_HEAD\"])",
            out,
        )?;
        let rev = run(
            json!(["git", "-C", dv, "rev-parse", "HEAD"]),
            108,
            "run([\"git\", \"-C\", dest, \"rev-parse\", \"HEAD\"])",
            out,
        )?;
        let rev = rev.stdout.unwrap_or_default();
        out.push_str(&format!(
            "  checkout {dest} pinned: {}\n",
            super::head(pycompat::pyint::strip(&rev), 12)
        ));
        return Ok(dest);
    }
    if dry {
        py::print(
            out,
            &format!(
                "  $ git clone --depth 50 {} {dest} (or fetch + checkout {})",
                s(&home),
                s(r)
            ),
        )
        .map_err(at(
            112,
            F,
            "print(f\"  $ git clone --depth 50 {home} {dest} (or fetch + checkout {ref})\")",
            K::Call,
        ))?;
        return Ok(dest);
    }
    proc::makedirs(&work).map_err(at(114, F, "os.makedirs(WORK, exist_ok=True)", K::Call))?;
    run(
        json!(["git", "clone", "--depth", "50", "--branch", r, home, dv]),
        115,
        "run([\"git\", \"clone\", \"--depth\", \"50\", \"--branch\", ref, home, dest])",
        out,
    )?;
    let rev = run(
        json!(["git", "-C", dv, "rev-parse", "HEAD"]),
        116,
        "run([\"git\", \"-C\", dest, \"rev-parse\", \"HEAD\"])",
        out,
    )?;
    let rev = rev.stdout.unwrap_or_default();
    out.push_str(&format!(
        "  pinned: {}\n",
        super::head(pycompat::pyint::strip(&rev), 12)
    ));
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
    const F: &str = "cmd_up";
    let lane = load_lane_v(name).map_err(at(225, F, "load_lane(name)", K::Call))?;
    let r: Value = if r.is_empty() {
        let pin = py::get_or(&lane, "pin", json!({}))?;
        py::get_or(&pin, "ref", json!("main")).map_err(at(
            226,
            F,
            "lane.get(\"pin\", {}).get",
            K::Plain,
        ))?
    } else {
        Value::String(r.to_string())
    };
    py::print(
        out,
        &format!(
            "lane up: {} @ {}{}",
            s(name),
            s(&r),
            if dry { " [dry-run]" } else { "" }
        ),
    )
    .map_err(at(
        227,
        F,
        "print(f\"lane up: {name} @ {ref}\" + (\" [dry-run]\" if dry else \"\"))",
        K::Call,
    ))?;
    let repo_dir = clone_at_pin(&lane, &r, dry, out).map_err(at(
        228,
        F,
        "clone_at_pin(lane, ref, dry)",
        K::Call,
    ))?;
    let repo_v = Value::String(repo_dir.clone());
    let glp = py::get_or(&lane, "glp", json!({}))?;
    let place = py::get_or(&glp, "placement", Value::Null).map_err(at(
        229,
        F,
        "lane.get(\"glp\", {}).get",
        K::Plain,
    ))?;
    let mut env: PyDict = std::env::vars_os()
        .map(|(k, v)| {
            (
                Value::String(pycompat::pystr::from_os(&k)),
                Value::String(pycompat::pystr::from_os(&v)),
            )
        })
        .collect();
    let vec_v = vector_path.map_or(Value::Null, |v| Value::String(v.to_string()));
    let alpha_v = alpha.map_or(Value::Null, py::float_value);
    match place.as_str() {
        Some("config") => {
            if let Some(v) = vector_path {
                super::verify_vector_v(&Value::String(v.to_string()), &Value::Null, out)
                    .map_err(at(233, F, "verify_vector(vector_path, None)", K::Call))?;
            }
            super::render_config_v(&repo_v, &lane, &vec_v, &alpha_v, &json!(dry), out).map_err(
                at(
                    234,
                    F,
                    "render_config(repo_dir, lane, vector_path, alpha, dry)",
                    K::Call,
                ),
            )?;
        }
        Some("env") => {
            if let Some(v) = vector_path {
                super::verify_vector_v(&Value::String(v.to_string()), &Value::Null, out)
                    .map_err(at(237, F, "verify_vector(vector_path, None)", K::Call))?;
            }
            let e = env_for_v(&lane, &vec_v, &alpha_v).map_err(at(
                238,
                F,
                "env_for(lane, vector_path, alpha)",
                K::Call,
            ))?;
            for (k, v) in &e {
                dict_set(&mut env, k.clone(), v.clone());
            }
            let keys: Vec<Value> = e.iter().map(|(k, _)| k.clone()).collect();
            let keys = py::sorted(&keys).map_err(at(
                239,
                F,
                "sorted(k for k in env_for(lane, vector_path, alpha))",
                K::Call,
            ))?;
            py::print(out, &format!("  env: {}", py::repr(&Value::Array(keys)))).map_err(at(
                239,
                F,
                "print(f\"  env: {sorted(k for k in env_for(lane, vector_path, alpha))}\")",
                K::Call,
            ))?;
        }
        Some("self") => {
            let selfv = py::getitem(&lane, "glp")
                .and_then(|g| py::getitem(g, "self"))
                .map_err(at(241, F, "lane[\"glp\"][\"self\"]", K::Sub))?;
            let prep = py::get_or(selfv, "prepare", Value::Null).map_err(at(
                241,
                F,
                "lane[\"glp\"][\"self\"].get",
                K::Plain,
            ))?;
            if truthy(&prep) {
                let vdir = py::pjoin(&[&repo_dir, ".weightless"]);
                let mut argv = Vec::new();
                for a in py::iterate(&prep).map_err(at(244, F, "prep", K::Plain))? {
                    match a {
                        Value::String(a) => {
                            argv.push(Value::String(a.replace("{vector_dir}", &vdir)))
                        }
                        other => {
                            return Err(at(244, F, "a.replace", K::Plain)(format!(
                                "AttributeError: '{}' object has no attribute 'replace'",
                                py::tname(&other)
                            )));
                        }
                    }
                }
                if !dry {
                    proc::makedirs(&vdir).map_err(at(
                        246,
                        F,
                        "os.makedirs(vdir, exist_ok=True)",
                        K::Call,
                    ))?;
                }
                proc::run(
                    &Value::Array(argv),
                    Some(&repo_v),
                    Some(&env),
                    true,
                    true,
                    out,
                )
                .map_err(at(
                    247,
                    F,
                    "run(argv, cwd=repo_dir, env=env, check=True)",
                    K::Call,
                ))?;
            } else if let Some(cur) = lane_config_vector_v(&repo_v, &lane).map_err(at(
                249,
                F,
                "lane_config_vector(repo_dir, lane)",
                K::Call,
            ))? && !dry
            {
                super::fetch_vector_v(&cur[0], &cur[1], &cur[2], &cur[3], &repo_v, out).map_err(
                    at(
                        251,
                        F,
                        "fetch_vector(cur[0], cur[1], cur[2], cur[3], repo_dir)",
                        K::Call,
                    ),
                )?;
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
    let cmds = py::get_or(&lane, "commands", json!({}))?;
    let check =
        py::get_or(&cmds, "check", Value::Null).map_err(at(255, F, "cmds.get", K::Plain))?;
    if truthy(&check) {
        if dry {
            let joined = py::shlex_join(&check)
                .map_err(at(257, F, "shlex.join(cmds[\"check\"])", K::Call))?
                .1;
            py::print(out, &format!("  $ {joined}")).map_err(at(
                257,
                F,
                "print(\"  $ \" + shlex.join(cmds[\"check\"]))",
                K::Call,
            ))?;
        } else {
            proc::run(&check, Some(&repo_v), Some(&env), true, true, out).map_err(at(
                259,
                F,
                "run(cmds[\"check\"], cwd=repo_dir, env=env, check=True)",
                K::Call,
            ))?;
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
        let joined = py::shlex_join(&up)
            .map_err(at(263, F, "shlex.join(cmds[\"up\"])", K::Call))?
            .1;
        py::print(out, &format!("  $ {joined}")).map_err(at(
            263,
            F,
            "print(\"  $ \" + shlex.join(cmds[\"up\"]))",
            K::Call,
        ))?;
        out.push_str("dry-run: nothing executed\n");
        return Ok(0);
    }
    let res = proc::run(&up, Some(&repo_v), Some(&env), true, true, out).map_err(at(
        266,
        F,
        "run(cmds[\"up\"], cwd=repo_dir, env=env, check=True)",
        K::Call,
    ))?;
    let verify = py::get_or(&lane, "verify", json!({}))?;
    let boot = py::get_or(&verify, "boot_line", Value::Null).map_err(at(
        267,
        F,
        "lane.get(\"verify\", {}).get",
        K::Plain,
    ))?;
    if truthy(&boot) {
        let text = format!(
            "{}{}",
            res.stdout.unwrap_or_default(),
            res.stderr.unwrap_or_default()
        );
        let Value::String(b) = &boot else {
            return Err(at(271, F, "boot in text", K::Plain)(format!(
                "TypeError: 'in <string>' requires string as left operand, not {}",
                py::tname(&boot)
            )));
        };
        let found = text.contains(b.as_str());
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
