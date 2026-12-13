//! Replays tests/data/argparse.json (recorded from CPython 3.14 by
//! the generator script; see tests/data/README) against pycompat::argparse.

use pycompat::argparse::{Arg, ArgumentParser, Ctx, Nargs, Type, TypeError, Value};
use serde_json::Value as J;

fn jval(v: &J) -> Value {
    match v {
        J::Null => Value::None,
        J::Bool(b) => Value::Bool(*b),
        J::Number(n) => {
            if let Some(i) = n.as_i64() {
                Value::Int(i)
            } else {
                Value::Float(n.as_f64().unwrap())
            }
        }
        J::String(s) => Value::Str(s.clone()),
        J::Array(a) => Value::List(a.iter().map(jval).collect()),
        J::Object(_) => panic!("object value"),
    }
}

fn typ(name: &str) -> Type {
    match name {
        "int" => Type::Int,
        "float" => Type::Float,
        "str" => Type::Str,
        "positive_seconds" => Type::custom("positive_seconds", |s| {
            let msg =
                || TypeError::ArgumentType("must be a positive, finite number of seconds".into());
            let f = pycompat::argparse::py_float(s).ok_or_else(msg)?;
            if !f.is_finite() || f <= 0.0 {
                return Err(msg());
            }
            Ok(Value::Float(f))
        }),
        "no_x" => Type::custom("no_x", |s| {
            if s.contains('x') {
                Err(TypeError::Value)
            } else {
                Ok(Value::Str(s.to_uppercase()))
            }
        }),
        other => panic!("type {other}"),
    }
}

fn arg(a: &J) -> Arg {
    let names: Vec<&str> = a["names"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n.as_str().unwrap())
        .collect();
    let mut r = if names.len() == 1 && !names[0].starts_with('-') {
        Arg::positional(names[0])
    } else {
        Arg::option(&names)
    };
    let empty = serde_json::Map::new();
    let kw = a.get("kw").and_then(|k| k.as_object()).unwrap_or(&empty);
    if let Some(act) = kw.get("action").and_then(|x| x.as_str()) {
        r = match act {
            "store_true" => r.store_true(),
            "store_false" => r.store_false(),
            "count" => r.count(),
            "append" => r.append(),
            "extend" => r.extend(),
            "boolean_optional" => r.boolean_optional(),
            "store_const" => r.store_const(jval(&kw["const"])),
            "append_const" => r.append_const(jval(&kw["const"])),
            "version" => r.version(kw["version"].as_str().unwrap()),
            other => panic!("action {other}"),
        };
    } else if let Some(c) = kw.get("const") {
        r = r.const_value(jval(c));
    }
    if let Some(n) = kw.get("nargs") {
        r = r.nargs(match n {
            J::String(s) => match s.as_str() {
                "?" => Nargs::Optional,
                "*" => Nargs::ZeroOrMore,
                "+" => Nargs::OneOrMore,
                "..." => Nargs::Remainder,
                o => panic!("nargs {o}"),
            },
            J::Number(k) => Nargs::Exactly(k.as_u64().unwrap() as usize),
            _ => panic!(),
        });
    }
    if let Some(t) = kw.get("type") {
        r = r.typ(typ(t.as_str().unwrap()));
    }
    if let Some(d) = kw.get("default") {
        r = if d.as_str() == Some("__SUPPRESS__") {
            r.default_suppress()
        } else {
            r.default_value(jval(d))
        };
    }
    if let Some(h) = kw.get("help") {
        r = if h.as_str() == Some("__SUPPRESS__") {
            r.help_suppress()
        } else {
            r.help(h.as_str().unwrap())
        };
    }
    if let Some(m) = kw.get("metavar") {
        r = match m {
            J::Array(t) => {
                r.metavar_tuple(&t.iter().map(|x| x.as_str().unwrap()).collect::<Vec<_>>())
            }
            _ => r.metavar(m.as_str().unwrap()),
        };
    }
    if let Some(d) = kw.get("dest") {
        r = r.dest(d.as_str().unwrap());
    }
    if let Some(c) = kw.get("choices") {
        r = r.choices_values(c.as_array().unwrap().iter().map(jval).collect());
    }
    if let Some(b) = kw.get("required") {
        r = r.required(b.as_bool().unwrap());
    }
    r
}

fn fill(p: &mut ArgumentParser, s: &J) {
    let mut groups = std::collections::HashMap::new();
    for g in s
        .get("groups")
        .and_then(|g| g.as_array())
        .into_iter()
        .flatten()
    {
        let id = p.add_argument_group(
            g.get("title").and_then(|x| x.as_str()),
            g.get("description").and_then(|x| x.as_str()),
        );
        groups.insert(g["id"].as_str().unwrap().to_string(), id);
    }
    for a in s
        .get("args")
        .and_then(|a| a.as_array())
        .into_iter()
        .flatten()
    {
        match a.get("group").and_then(|g| g.as_str()) {
            Some(g) => {
                p.add_to(groups[g], arg(a));
            }
            None => {
                p.add(arg(a));
            }
        }
    }
    if let Some(sp) = s.get("subparsers") {
        let dest = sp.get("dest").and_then(|d| d.as_str()).unwrap_or("");
        let title = sp.get("title").and_then(|d| d.as_str());
        let desc = sp.get("description").and_then(|d| d.as_str());
        let subs = p.add_subparsers_titled(dest, title, desc);
        if let Some(r) = sp.get("required").and_then(|x| x.as_bool()) {
            subs.required(r);
        }
        if let Some(h) = sp.get("help").and_then(|x| x.as_str()) {
            subs.help(h);
        }
        if let Some(m) = sp.get("metavar").and_then(|x| x.as_str()) {
            subs.metavar(m);
        }
        for c in sp["parsers"].as_array().unwrap() {
            let aliases: Vec<&str> = c
                .get("aliases")
                .and_then(|a| a.as_array())
                .into_iter()
                .flatten()
                .map(|x| x.as_str().unwrap())
                .collect();
            let child = subs.add_parser_with(
                c["name"].as_str().unwrap(),
                c.get("help").and_then(|h| h.as_str()),
                &aliases,
            );
            if let Some(b) = c.get("allow_abbrev").and_then(|x| x.as_bool()) {
                child.set_allow_abbrev(b);
            }
            if let Some(d) = c.get("description").and_then(|x| x.as_str()) {
                child.set_description(d);
            }
            if let Some(cs) = c.get("spec") {
                fill(child, cs);
            }
        }
    }
}

fn build(s: &J) -> ArgumentParser {
    let mut p = ArgumentParser::new(s["prog"].as_str().unwrap());
    if let Some(d) = s.get("description").and_then(|x| x.as_str()) {
        p = p.description(d);
    }
    if let Some(d) = s.get("epilog").and_then(|x| x.as_str()) {
        p = p.epilog(d);
    }
    if let Some(d) = s.get("usage").and_then(|x| x.as_str()) {
        p = p.usage(d);
    }
    match s.get("formatter").and_then(|x| x.as_str()) {
        Some("raw_description") => p = p.formatter_raw_description(),
        Some("raw_text") => p = p.formatter_raw_text(),
        Some("argument_defaults") => p = p.formatter_argument_defaults(),
        _ => {}
    }
    if let Some(b) = s.get("allow_abbrev").and_then(|x| x.as_bool()) {
        p = p.allow_abbrev(b);
    }
    if let Some(b) = s.get("add_help").and_then(|x| x.as_bool()) {
        p = p.add_help(b);
    }
    if let Some(b) = s.get("suggest_on_error").and_then(|x| x.as_bool()) {
        p = p.suggest_on_error(b);
    }
    fill(&mut p, s);
    p
}

#[test]
fn argparse_matches_cpython() {
    let data: J = serde_json::from_str(include_str!("data/argparse.json")).unwrap();
    let mut failures = Vec::new();
    let mut total = 0;
    for case in data.as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let p = build(&case["spec"]);
        for h in case["help"].as_array().unwrap() {
            let ctx = Ctx {
                columns: h["columns"].as_u64().unwrap() as usize,
                colorize: h["color"].as_bool().unwrap(),
            };
            total += 2;
            let got = p.format_help_ctx(ctx);
            if got != h["help"].as_str().unwrap() {
                failures.push(format!(
                    "[{name}] help {ctx:?}\n--- want\n{}\n--- got\n{got}",
                    h["help"].as_str().unwrap()
                ));
            }
            let got = p.format_usage_ctx(ctx);
            if got != h["usage"].as_str().unwrap() {
                failures.push(format!(
                    "[{name}] usage {ctx:?}\n--- want\n{}\n--- got\n{got}",
                    h["usage"].as_str().unwrap()
                ));
            }
        }
        for c in case["parses"].as_array().unwrap() {
            total += 1;
            let argv: Vec<String> = c["argv"]
                .as_array()
                .unwrap()
                .iter()
                .map(|x| x.as_str().unwrap().to_string())
                .collect();
            let ctx = Ctx {
                columns: c["columns"].as_u64().unwrap() as usize,
                colorize: c["color"].as_bool().unwrap(),
            };
            let known = c["known"].as_bool().unwrap();
            let got = if known {
                p.parse_known_args_ctx(&argv, ctx)
                    .map(|(ns, ex)| (ns, Some(ex)))
            } else {
                p.parse_args_ctx(&argv, ctx).map(|ns| (ns, None))
            };
            let got_desc = match &got {
                Ok((ns, ex)) => {
                    let items: Vec<J> = ns
                        .items()
                        .iter()
                        .map(|(k, v)| serde_json::json!([k, v.py_repr()]))
                        .collect();
                    serde_json::json!({"ns": items, "extras": ex}).to_string()
                }
                Err(e) => {
                    serde_json::json!({"exit": e.code, "stdout": e.stdout, "stderr": e.stderr})
                        .to_string()
                }
            };
            let want_desc = if c.get("exit").is_some() {
                serde_json::json!({"exit": c["exit"], "stdout": c["stdout"], "stderr": c["stderr"]})
                    .to_string()
            } else {
                serde_json::json!({"ns": c["ns"], "extras": c["extras"]}).to_string()
            };
            if got_desc != want_desc {
                failures.push(format!("[{name}] argv {argv:?} {ctx:?} known={known}\n want {want_desc}\n got  {got_desc}"));
            }
        }
    }
    for f in failures.iter().take(15) {
        eprintln!("{f}\n");
    }
    assert!(
        failures.is_empty(),
        "{}/{} argparse checks differ from CPython",
        failures.len(),
        total
    );
}
