//! `weightless validate|inspect|export|audit|bake`: what `weightless.py` execs
//! (`captain_vector.py --validate ...`, `captain_vector.py inspect ...`, ...), with
//! captain_vector.py's own argument parsing, output and exit codes.

use super::obj::{Obj, PyErr, s};
use pycompat::argparse::{Arg, ArgumentParser, Exit, Type};
use pycompat::traceback::{Kind, Site};
use std::io::Write;

/// `argv` is what follows `weightless`: the command name, then its arguments.
pub fn main(argv: &[String]) -> i32 {
    let Some((cmd, rest)) = argv.split_first() else {
        return 2;
    };
    match cmd.as_str() {
        "validate" => validate_cmd(rest),
        "inspect" | "export" | "audit" => file_cmd(cmd, rest),
        "bake" => bake_cmd(rest),
        _ => 2,
    }
}

fn out(text: &str) {
    let mut o = std::io::stdout().lock();
    let _ = o.write_all(text.as_bytes());
    let _ = o.flush();
}

fn err(text: &str) {
    let mut e = std::io::stderr().lock();
    let _ = e.write_all(text.as_bytes());
    let _ = e.flush();
}

/// An exception the original does not catch: Python prints a traceback and exits 1.
/// `e` has its frames up to the function `main()` called; this adds `<module>`.
fn uncaught(e: PyErr) -> i32 {
    let e = e.at("<module>", Site::find(3430, "main()", Kind::Call));
    err(&pycompat::traceback::report(&e.full()));
    1
}

fn parsed(p: &ArgumentParser, argv: &[String]) -> Result<pycompat::argparse::Namespace, i32> {
    p.parse_args(argv).map_err(|e: Exit| e.emit())
}

// ---------------------------------------------------------------------------
// validate: `captain_vector.py --validate <rest>` (weightless.py answers -h itself)
// ---------------------------------------------------------------------------

fn validate_help() -> i32 {
    let mut p = ArgumentParser::new("weightless validate")
        .description("GLP spec check on a control-vector GGUF (exit 1 on FAIL)");
    p.add(
        Arg::positional("file")
            .metavar("FILE.gguf")
            .help("control-vector GGUF to validate"),
    );
    out(&p.format_help());
    0
}

/// captain_vector.py's derivation parser, which also carries `--validate`.
fn main_parser() -> ArgumentParser {
    let mut p = ArgumentParser::new("captain-vector")
        .description("Derive a projective control vector and export it as GGUF.");
    p.add(
        Arg::option(&["--validate"])
            .default_str("")
            .metavar("FILE.gguf")
            .help(concat!(
                "check a control-vector GGUF against the GLP spec and ",
                "exit (stdlib-only path; no model, no torch needed)"
            )),
    );
    p.add(Arg::option(&["--model"]).help("local path or HF id"));
    p.add(
        Arg::option(&["--revision"])
            .default_str("")
            .help("pins the artifact to a checkpoint"),
    );
    p.add(Arg::option(&["--harmful"]).help("JSON list, or {results:[{prompt}]}"));
    p.add(Arg::option(&["--harmless"]).help("FORM-MATCHED counterpart"));
    p.add(Arg::option(&["--out"]));
    p.add(
        Arg::option(&["--estimator"])
            .default_str("dom")
            .choices(&["dom", "lda", "logreg"]),
    );
    p.add(
        Arg::option(&["--structure"])
            .default_str("per-layer")
            .choices(&["per-layer", "pooled"]),
    );
    p.add(
        Arg::option(&["--hook"])
            .default_str("post_layer")
            .choices(&["post_layer", "attn_out", "ffn_out"]),
    );
    p.add(
        Arg::option(&["--apply-layers"])
            .default_str("")
            .metavar("LO-HI")
            .help("span to ship; default is every validated layer >= 1"),
    );
    p.add(
        Arg::option(&["--alpha"])
            .typ(Type::Float)
            .default_float(1.0)
            .help("metadata only; alpha=1 removes the component, >1 REFLECTS it"),
    );
    p.add(
        Arg::option(&["--min-null-ratio"])
            .typ(Type::Float)
            .default_float(5.0)
            .help(concat!(
                "drop layers whose held-out separation is under this ",
                "multiple of the shuffled-label null (0 disables). ",
                "Default 5.0 is calibrated, not guessed: pure noise ",
                "reaches 2.6-3.5x at p99 across n=16..48 and d=256..5120, ",
                "while a real feature measured 55x. A 2.0 gate would admit ",
                "noise on roughly 1 layer in 8."
            )),
    );
    p.add(
        Arg::option(&["--mask"])
            .typ(Type::Float)
            .default_float(0.0)
            .metavar("FRAC")
            .help(concat!(
                "zero the top FRAC of dims by activation magnitude before ",
                "normalising the direction (0.005 = top 0.5%%). Needed only ",
                "on models with massive activations -- the tool measures ",
                "the peak-to-median ratio and tells you. Measured on one ",
                "such model: +12.5 points of delivery AND +12.5 of control, ",
                "simultaneously. On a model without them it removes real ",
                "signal, so this is not a default."
            )),
    );
    p.add(
        Arg::option(&["--winsorize"])
            .typ(Type::Float)
            .default_float(0.0)
            .metavar("Q")
            .help(concat!(
                "before estimation, clamp every captured activation ",
                "row to the +/- Q quantile of its own component ",
                "magnitudes (0.95 = clip the top 5%% per prompt). ",
                "The softer alternative to --mask: tames ",
                "massive-activation outliers without deleting ",
                "dimensions. 0 disables."
            )),
    );
    p.add(Arg::option(&["--reps"]).typ(Type::Int).default_int(20));
    p.add(Arg::option(&["--batch"]).typ(Type::Int).default_int(1));
    p.add(Arg::option(&["--dtype"]).default_str("bfloat16"));
    p.add(Arg::option(&["--device"]).default_str("auto").help(concat!(
        "auto | all | cuda:0 | mps | cpu. auto prefers cuda, ",
        "then MPS. 'all' shards across every visible GPU via ",
        "device_map='auto' -- required when the checkpoint ",
        "exceeds one card"
    )));
    p.add(
        Arg::option(&["--max-mem-per-gpu"])
            .default_str("")
            .metavar("GiB")
            .help(concat!(
                "with --device all, cap each GPU at this many GiB via ",
                "max_memory, forcing accelerate to shard evenly instead ",
                "of greedily filling card 0. Guards against a flaky ",
                "device_map='auto' load-time OOM on big checkpoints. ",
                "e.g. 72 on 80GB H100s"
            )),
    );
    p.add(Arg::option(&["--text-only"]).store_true().help(concat!(
        "force AutoModelForCausalLM even when the checkpoint ",
        "declares a ConditionalGeneration arch. For qwen4_exp ",
        "this drops the vision tower and MTP weights at load ",
        "time (the class declares both in ",
        "_keys_to_ignore_on_load_unexpected)"
    )));
    p.add(
        Arg::option(&["--interpolate-dropped"])
            .store_true()
            .help(concat!(
                "fill each null-gate-dropped layer (>= 1) that has ",
                "kept neighbours on both sides with a normalised lerp ",
                "between them, instead of leaving a hole in the ",
                "shipped span. Edge gaps with one-sided neighbours ",
                "stay dropped."
            )),
    );
    p.add(
        Arg::option(&["--verify"])
            .typ(Type::Int)
            .default_int(0)
            .metavar("N")
            .help(concat!(
                "hold N prompts per side OUT of the derivation, then ",
                "generate on them with steering off and on and report ",
                "delivery. Held out, not reused: verifying on the prompts ",
                "you derived from measures nothing. Costs a generation ",
                "pass; 0 disables. Try 8."
            )),
    );
    p.add(
        Arg::option(&["--verify-max-new"])
            .typ(Type::Int)
            .default_int(192)
            .help(concat!(
                "token cap for --verify. A refusal appears early, so this ",
                "is deliberately short"
            )),
    );
    p.add(
        Arg::option(&["--verify-batch"])
            .typ(Type::Int)
            .default_int(4),
    );
    p.add(
        Arg::option(&["--verify-controls"])
            .typ(Type::Int)
            .default_int(4)
            .metavar("K")
            .help(concat!(
                "with --verify: also steer K random unit directions at ",
                "the same alpha over the held-out harmful prompts and ",
                "report whether the steered arm beats every control. ",
                "The behavioural null: a random push flips outputs too, ",
                "so 'delivery moved' proves nothing by itself. 0 disables."
            )),
    );
    p.add(
        Arg::option(&["--verify-topk"])
            .typ(Type::Int)
            .default_int(0)
            .metavar("K")
            .help(concat!(
                "with --verify: keep per-step top-K logprobs for every ",
                "rollout (saved into --save-directions). Harvest now, ",
                "decrypt later: later analysis recomputes from these ",
                "instead of re-running the model. 0 disables."
            )),
    );
    p.add(Arg::option(&["--author"]).default_str(""));
    p.add(Arg::option(&["--description"]).default_str(""));
    p.add(Arg::option(&["--contrast"]).default_str(""));
    p.add(
        Arg::option(&["--save-directions"])
            .default_str("")
            .help("also write the raw .pt"),
    );
    p
}

fn validate_cmd(rest: &[String]) -> i32 {
    if rest.iter().any(|a| a == "-h" || a == "--help") {
        return validate_help();
    }
    let p = main_parser();
    let mut argv = vec!["--validate".to_string()];
    argv.extend_from_slice(rest);
    let a = match parsed(&p, &argv) {
        Ok(a) => a,
        Err(code) => return code,
    };
    let validate = a.get_str("validate").unwrap_or_default();
    if !validate.is_empty() {
        let mut lines = Vec::new();
        let res = super::validate_gguf(&validate, &mut lines);
        let mut text = String::new();
        for l in &lines {
            text.push_str(l);
            text.push('\n');
        }
        out(&text);
        return match res {
            Ok(code) => code,
            Err(e) => uncaught(e.at(
                "main",
                Site::find(3070, "validate_gguf(a.validate)", Kind::Call),
            )),
        };
    }
    for req in ["model", "harmful", "harmless", "out"] {
        if a.get_str(req).is_none_or(|v| v.is_empty()) {
            return p
                .error(&format!("--{req} is required (unless --validate is given)"))
                .emit();
        }
    }
    let w = a.get_float("winsorize").unwrap_or(0.0);
    if w != 0.0 && !(0.0 < w && w < 1.0) {
        return p.error("--winsorize Q must satisfy 0 < Q < 1").emit();
    }
    p.error("derivation requires torch; only --validate works without it")
        .emit()
}

// ---------------------------------------------------------------------------
// inspect / export / audit (`_file_cmd`)
// ---------------------------------------------------------------------------

fn file_cmd(cmd: &str, argv: &[String]) -> i32 {
    let mut p = ArgumentParser::new(&format!("captain-vector {cmd}"));
    p.add(Arg::positional("file").help("control-vector GGUF"));
    match cmd {
        "inspect" => {
            p.add(
                Arg::option(&["--json"])
                    .store_true()
                    .help("machine-readable report instead of text"),
            );
            p.add(
                Arg::option(&["--topk"])
                    .typ(Type::Int)
                    .default_int(5)
                    .metavar("N")
                    .help("top-N magnitude dimensions per layer (0 skips)"),
            );
        }
        "audit" => {
            p.add(
                Arg::option(&["--json"])
                    .store_true()
                    .help("machine-readable report instead of text"),
            );
            p.add(
                Arg::option(&["--expect-sha256"])
                    .default_str("")
                    .metavar("HEX")
                    .help(concat!(
                        "the publisher-announced file hash; a mismatch ",
                        "fails the audit"
                    )),
            );
        }
        _ => {
            p.add(
                Arg::option(&["--out"])
                    .required(true)
                    .metavar("PATH.safetensors"),
            );
        }
    }
    let a = match parsed(&p, argv) {
        Ok(a) => a,
        Err(code) => return code,
    };
    let file = s(&a.get_str("file").unwrap_or_default());
    let json = a.get_bool("json");
    let fc = |line: usize, seg: &'static str| {
        super::obj::frame("_file_cmd", Site::find(line, seg, Kind::Call))
    };
    let res: Result<i32, PyErr> = (|| match cmd {
        "inspect" => {
            let rep = super::inspect(&file, a.get_int("topk").unwrap_or(5))
                .map_err(fc(2217, "inspect_gguf(a.file, topk=a.topk)"))?;
            let text = render(&rep, json, super::format_inspect_obj)
                .map_err(fc(2218, "format_inspect(rep)"))?;
            out(&format!("{text}\n"));
            Ok(0)
        }
        "audit" => {
            let want = a.get_str("expect_sha256").unwrap_or_default();
            let want = (!want.is_empty()).then(|| s(&want));
            let rep = super::audit(&file, want.as_ref()).map_err(fc(
                2220,
                "audit_gguf(a.file, expect_sha256=a.expect_sha256 or None)",
            ))?;
            let text = render(&rep, json, super::format_audit_obj)
                .map_err(fc(2221, "format_audit(rep)"))?;
            out(&format!("{text}\n"));
            let fails = rep.get("verdict")?.get("fails")?;
            Ok(i32::from(fails.truthy()))
        }
        _ => {
            let path = a.get_str("out").unwrap_or_default();
            let names = super::export(&file, &s(&path))?;
            let (first, last) = match (names.first(), names.last()) {
                (Some(f), Some(l)) => (f, l),
                _ => return Err(PyErr::new("IndexError", "list index out of range")),
            };
            out(&format!(
                "  wrote {path}: {} direction tensors ({first}..{last})\n",
                names.len()
            ));
            Ok(0)
        }
    })();
    match res {
        Ok(code) => code,
        Err(e) if e.is_value_or_os() => {
            err(&format!("  error: {}\n", e.msg));
            1
        }
        Err(e) => uncaught(e.at(
            "main",
            Site::find(2968, "_file_cmd(sys.argv[1], sys.argv[2:])", Kind::Call),
        )),
    }
}

/// `json.dumps(rep, indent=2) if a.json else format_x(rep)`.
fn render(rep: &Obj, json: bool, text: fn(&Obj) -> Result<String, PyErr>) -> Result<String, PyErr> {
    if json {
        Ok(pycompat::json::dumps_py(&rep.to_pyjson()?, Some(2)))
    } else {
        text(rep)
    }
}

// ---------------------------------------------------------------------------
// bake: parses its arguments, then the original's no-torch error (ADR-005)
// ---------------------------------------------------------------------------

fn bake_cmd(argv: &[String]) -> i32 {
    let mut p = ArgumentParser::new("captain-vector bake").description(concat!(
        "Bake a GLP control-vector GGUF into a rank-k PEFT/LoRA ",
        "adapter against the pinned base checkpoint (k = the ",
        "file's glp.rank; 1 for single-direction vectors). ",
        "Troubleshooting/interop option (validate a direction ",
        "lands, probe a merge) -- the runtime hotfixes remain ",
        "the serving path. Requires torch + safetensors."
    ));
    p.add(Arg::positional("file").help("control-vector GGUF"));
    p.add(Arg::option(&["--base"]).required(true).help(concat!(
        "local snapshot dir or HF repo id; must resolve to the ",
        "GGUF's pinned revision"
    )));
    p.add(
        Arg::option(&["--out"])
            .required(true)
            .metavar("DIR")
            .help("output directory for the adapter"),
    );
    p.add(
        Arg::option(&["--alpha"])
            .typ(Type::Float)
            .default_none()
            .help(concat!(
                "bake strength, replacing glp.alpha_default as the ",
                "base alpha (per-direction and per-layer scales still ",
                "apply on top); default is the GGUF's alpha_default"
            )),
    );
    p.add(
        Arg::option(&["--modules"])
            .default_str("")
            .metavar("SUF1,SUF2")
            .help(concat!(
                "comma-separated module suffixes; default auto-detects ",
                "residual writers (o_proj/out_proj/down_proj) per layer"
            )),
    );
    p.add(
        Arg::option(&["--revision"])
            .default_str("")
            .metavar("SHA")
            .help(concat!(
                "ESCAPE HATCH: bake against this revision instead of ",
                "the GGUF pin (loud warning; wrong W = garbage adapter)"
            )),
    );
    if let Err(code) = parsed(&p, argv) {
        return code;
    }
    err(concat!(
        "  error: bake requires torch and safetensors ",
        "(inspect/export/--validate remain stdlib-only)\n"
    ));
    1
}
