//! Replays tests/data/misc.json (recorded from CPython 3.14) against pycompat's
//! fmt, json, difflib, shlex, textwrap and str_repr.

use pycompat::{difflib, fmt, json, shlex, textwrap};
use serde_json::Value as J;
use std::sync::OnceLock;

fn data() -> &'static J {
    static D: OnceLock<J> = OnceLock::new();
    D.get_or_init(|| serde_json::from_str(include_str!("data/misc.json")).unwrap())
}

fn f(hex: &J) -> f64 {
    f64::from_bits(u64::from_str_radix(hex.as_str().unwrap(), 16).unwrap())
}

fn s(v: &J) -> &str {
    v.as_str().unwrap()
}

fn report(name: &str, fails: Vec<String>, total: usize) {
    for x in fails.iter().take(20) {
        eprintln!("{x}");
    }
    assert!(
        fails.is_empty(),
        "{name}: {}/{} differ from CPython",
        fails.len(),
        total
    );
}

#[test]
fn float_repr() {
    let cases = data()["repr"].as_array().unwrap();
    let fails: Vec<String> = cases
        .iter()
        .filter_map(|c| {
            let got = fmt::float_repr(f(&c[0]));
            (got != s(&c[1])).then(|| format!("repr {} want {} got {got}", s(&c[0]), s(&c[1])))
        })
        .collect();
    report("float_repr", fails, cases.len());
}

#[test]
fn float_format() {
    let cases = data()["format"].as_array().unwrap();
    let fails: Vec<String> = cases
        .iter()
        .filter_map(|c| {
            let x = f(&c[1]);
            let got = fmt::format(s(&c[0]), x);
            (got != s(&c[2])).then(|| {
                format!(
                    "format({x:?}, {:?}) want {:?} got {got:?}",
                    s(&c[0]),
                    s(&c[2])
                )
            })
        })
        .collect();
    report("float_format", fails, cases.len());
}

#[test]
fn int_format() {
    let cases = data()["format_int"].as_array().unwrap();
    let fails: Vec<String> = cases
        .iter()
        .filter_map(|c| {
            let x = c[1].as_i64().unwrap();
            let got = fmt::format_int(s(&c[0]), x);
            (got != s(&c[2])).then(|| {
                format!(
                    "format({x}, {:?}) want {:?} got {got:?}",
                    s(&c[0]),
                    s(&c[2])
                )
            })
        })
        .collect();
    report("int_format", fails, cases.len());
}

#[test]
fn round() {
    let cases = data()["round"].as_array().unwrap();
    let fails: Vec<String> = cases
        .iter()
        .filter_map(|c| {
            let x = f(&c[0]);
            let nd = c[1].as_i64().unwrap() as i32;
            let want = f(&c[2]);
            let got = fmt::round_half_even(x, nd);
            (got.to_bits() != want.to_bits())
                .then(|| format!("round({x:?}, {nd}) want {want:?} got {got:?}"))
        })
        .collect();
    report("round", fails, cases.len());
}

#[test]
fn json_dumps() {
    let cases = data()["dumps"].as_array().unwrap();
    let fails: Vec<String> = cases
        .iter()
        .filter_map(|c| {
            let v: J = serde_json::from_str(s(&c["value"])).unwrap();
            let indent = c["indent"].as_u64().map(|i| i as usize);
            let sep = c["separators"].as_array().map(|a| (s(&a[0]), s(&a[1])));
            let got = json::dumps_with(
                &v,
                indent,
                c["ensure_ascii"].as_bool().unwrap(),
                c["sort_keys"].as_bool().unwrap(),
                sep,
            );
            (got != s(&c["out"])).then(|| format!("dumps {c}\n got {got}"))
        })
        .collect();
    report("json_dumps", fails, cases.len());
}

#[test]
fn json_dumps_defaults() {
    let v = serde_json::json!({"a": [1, 2.0, "é"], "b": {}});
    assert_eq!(
        json::dumps(&v, None),
        r#"{"a": [1, 2.0, "\u00e9"], "b": {}}"#
    );
    assert_eq!(
        json::dumps(&v, Some(2)),
        "{\n  \"a\": [\n    1,\n    2.0,\n    \"\\u00e9\"\n  ],\n  \"b\": {}\n}"
    );
    let p = json::PyJson::List(vec![
        json::PyJson::Float(f64::NAN),
        json::PyJson::Float(f64::INFINITY),
        json::PyJson::Float(f64::NEG_INFINITY),
    ]);
    assert_eq!(json::dumps_py(&p, None), "[NaN, Infinity, -Infinity]");
}

#[test]
fn json_loads() {
    let cases = data()["loads"].as_array().unwrap();
    let mut fails = Vec::new();
    for c in cases {
        let input = s(&c["in"]);
        if let Some(nf) = c.get("nonfinite") {
            let got = json::loads_py(input).map(|v| json::dumps_py(&v, None));
            if got.as_deref() != Ok(s(nf)) {
                fails.push(format!("loads_py {input:?} want {nf} got {got:?}"));
            }
            if json::loads(input).is_ok() {
                fails.push(format!("loads {input:?} should reject non-finite"));
            }
            continue;
        }
        let got = json::loads_py(input).map(|v| json::dumps_py(&v, None));
        let want: Result<String, String> = match c.get("ok") {
            Some(o) => Ok(s(o).to_string()),
            None => Err(s(&c["err"]).to_string()),
        };
        // Python big ints beyond i128 are out of scope; 1e400 is inf -> serde rejects, loads_py keeps it
        if got != want {
            fails.push(format!("loads {input:?}\n want {want:?}\n got  {got:?}"));
        }
    }
    report("json_loads", fails, cases.len());
}

#[test]
fn difflib_close_matches() {
    let cases = data()["difflib"].as_array().unwrap();
    let fails: Vec<String> = cases
        .iter()
        .filter_map(|c| {
            let poss: Vec<&str> = c["poss"].as_array().unwrap().iter().map(s).collect();
            let got = difflib::get_close_matches(
                s(&c["word"]),
                &poss,
                c["n"].as_u64().unwrap() as usize,
                c["cutoff"].as_f64().unwrap(),
            );
            let want: Vec<String> = c["out"]
                .as_array()
                .unwrap()
                .iter()
                .map(|x| s(x).to_string())
                .collect();
            (got != want).then(|| format!("close {:?} want {want:?} got {got:?}", s(&c["word"])))
        })
        .collect();
    report("difflib", fails, cases.len());
}

#[test]
fn difflib_ratio_and_blocks() {
    let cases = data()["ratio"].as_array().unwrap();
    let fails: Vec<String> = cases
        .iter()
        .filter_map(|c| {
            let sm = difflib::SequenceMatcher::new(s(&c["a"]), s(&c["b"]));
            let blocks: Vec<J> = sm
                .get_matching_blocks()
                .iter()
                .map(|&(a, b, k)| serde_json::json!([a, b, k]))
                .collect();
            let ok = sm.ratio().to_bits() == f(&c["ratio"]).to_bits()
                && J::Array(blocks.clone()) == c["blocks"];
            (!ok).then(|| format!("ratio {:?} {:?}", s(&c["a"]), s(&c["b"])))
        })
        .collect();
    report("difflib ratio", fails, cases.len());
}

#[test]
fn shlex_all() {
    let d = &data()["shlex"];
    let mut fails = Vec::new();
    let mut total = 0;
    for c in d["quote"].as_array().unwrap() {
        total += 1;
        if shlex::quote(s(&c[0])) != s(&c[1]) {
            fails.push(format!("quote {:?}", s(&c[0])));
        }
    }
    for c in d["join"].as_array().unwrap() {
        total += 1;
        let args: Vec<&str> = c[0].as_array().unwrap().iter().map(s).collect();
        if shlex::join(&args) != s(&c[1]) {
            fails.push(format!("join {args:?}"));
        }
    }
    for c in d["split"].as_array().unwrap() {
        total += 1;
        let got = shlex::split_with(s(&c["in"]), c["comments"].as_bool().unwrap());
        let want: Result<Vec<String>, String> = match c.get("out") {
            Some(o) => Ok(o
                .as_array()
                .unwrap()
                .iter()
                .map(|x| s(x).to_string())
                .collect()),
            None => Err(s(&c["err"]).to_string()),
        };
        if got != want {
            fails.push(format!("split {c}\n got {got:?}"));
        }
    }
    report("shlex", fails, total);
}

#[test]
fn textwrap_wrap() {
    let cases = data()["wrap"].as_array().unwrap();
    let fails: Vec<String> = cases
        .iter()
        .filter_map(|c| {
            let o = textwrap::Options {
                width: c["width"].as_u64().unwrap() as usize,
                initial_indent: c.get("ii").map(|x| s(x).to_string()).unwrap_or_default(),
                subsequent_indent: c.get("si").map(|x| s(x).to_string()).unwrap_or_default(),
                ..Default::default()
            };
            let got = textwrap::wrap_with(s(&c["text"]), &o);
            let want: Vec<String> = c["out"]
                .as_array()
                .unwrap()
                .iter()
                .map(|x| s(x).to_string())
                .collect();
            (got != want).then(|| format!("wrap {c}\n got {got:?}"))
        })
        .collect();
    report("textwrap", fails, cases.len());
}

#[test]
fn str_repr() {
    let cases = data()["str_repr"].as_array().unwrap();
    let fails: Vec<String> = cases
        .iter()
        .filter_map(|c| {
            let got = pycompat::str_repr(s(&c[0]));
            (got != s(&c[1])).then(|| format!("repr {:?} want {} got {got}", s(&c[0]), s(&c[1])))
        })
        .collect();
    report("str_repr", fails, cases.len());
}

#[test]
fn str_format() {
    let cases = data()["str_format"].as_array().unwrap();
    let fails: Vec<String> = cases
        .iter()
        .filter_map(|c| {
            let got = fmt::format_str(s(&c[0]), s(&c[1]));
            (got != s(&c[2])).then(|| {
                format!(
                    "format({:?}, {:?}) want {:?} got {got:?}",
                    s(&c[1]),
                    s(&c[0]),
                    s(&c[2])
                )
            })
        })
        .collect();
    report("str_format", fails, cases.len());
}

#[test]
fn root_points_at_submodule() {
    // WEIGHTLESS_ROOT is not set under cargo test unless the caller sets it.
    if std::env::var_os("WEIGHTLESS_ROOT").is_none() {
        assert!(pycompat::root().join("weightless.py").is_file());
    }
}
