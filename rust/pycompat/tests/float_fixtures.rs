//! Replays tests/data/float.json (CPython 3.14 `float(str)`, recorded by
//! tests/gen/gen_float.py) against `pycompat::argparse::py_float`.

use serde_json::Value as J;

#[test]
fn py_float_matches_cpython() {
    let text = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/float.json"
    ))
    .expect("tests/data/float.json");
    let cases: Vec<J> = serde_json::from_str(&text).expect("json");
    let mut fails = Vec::new();
    for c in &cases {
        let s = c[0].as_str().unwrap_or_default();
        let want = c[1].as_str().map(str::to_string);
        let got = pycompat::argparse::py_float(s).map(pycompat::fmt::float_repr);
        if got != want {
            fails.push(format!("{s:?}: want {want:?} got {got:?}"));
        }
    }
    assert!(
        fails.is_empty(),
        "{} of {} differ:\n{}",
        fails.len(),
        cases.len(),
        fails[..fails.len().min(20)].join("\n")
    );
}
