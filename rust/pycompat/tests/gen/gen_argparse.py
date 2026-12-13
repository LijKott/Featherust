#!/usr/bin/env python3
"""Record CPython 3.14 argparse behavior as JSON fixtures for pycompat's Rust tests.

Each parser is described by a JSON spec that the Rust test rebuilds with the
pycompat builder API. For every spec we record format_help/format_usage at
several terminal widths with and without color, and the outcome of many argvs.
"""
import argparse
import contextlib
import io
import json
import math
import os
import random
import sys

OUT = sys.argv[1]
random.seed(1234)


def positive_seconds(value):
    try:
        seconds = float(value)
    except ValueError:
        raise argparse.ArgumentTypeError("must be a positive, finite number of seconds")
    if not math.isfinite(seconds) or seconds <= 0:
        raise argparse.ArgumentTypeError("must be a positive, finite number of seconds")
    return seconds


def no_x(value):
    if "x" in value:
        raise ValueError("x")
    return value.upper()


TYPES = {"int": int, "float": float, "str": str, "positive_seconds": positive_seconds, "no_x": no_x}
FORMATTERS = {
    None: argparse.HelpFormatter,
    "raw_description": argparse.RawDescriptionHelpFormatter,
    "raw_text": argparse.RawTextHelpFormatter,
    "argument_defaults": argparse.ArgumentDefaultsHelpFormatter,
}
NARGS = {"?": "?", "*": "*", "+": "+", "...": argparse.REMAINDER}


def build(spec, parser=None):
    if parser is None:
        kw = {}
        for k in ("prog", "description", "epilog", "usage"):
            if k in spec:
                kw[k] = spec[k]
        kw["formatter_class"] = FORMATTERS[spec.get("formatter")]
        kw["allow_abbrev"] = spec.get("allow_abbrev", True)
        kw["add_help"] = spec.get("add_help", True)
        if "suggest_on_error" in spec:
            kw["suggest_on_error"] = spec["suggest_on_error"]
        parser = argparse.ArgumentParser(**kw)
    groups = {}
    for g in spec.get("groups", []):
        groups[g["id"]] = parser.add_argument_group(g.get("title"), g.get("description"))
    for a in spec.get("args", []):
        kw = dict(a.get("kw", {}))
        if "type" in kw:
            kw["type"] = TYPES[kw["type"]]
        if "nargs" in kw and kw["nargs"] in NARGS:
            kw["nargs"] = NARGS[kw["nargs"]]
        if kw.get("default") == "__SUPPRESS__":
            kw["default"] = argparse.SUPPRESS
        if kw.get("help") == "__SUPPRESS__":
            kw["help"] = argparse.SUPPRESS
        if "metavar" in kw and isinstance(kw["metavar"], list):
            kw["metavar"] = tuple(kw["metavar"])
        if kw.get("action") == "boolean_optional":
            kw["action"] = argparse.BooleanOptionalAction
        target = groups[a["group"]] if "group" in a else parser
        target.add_argument(*a["names"], **kw)
    sp = spec.get("subparsers")
    if sp:
        kw = {}
        if "dest" in sp:
            kw["dest"] = sp["dest"]
        for k in ("required", "title", "description", "help", "metavar"):
            if k in sp:
                kw[k] = sp[k]
        sub = parser.add_subparsers(**kw)
        for p in sp["parsers"]:
            pkw = {}
            if "help" in p:
                pkw["help"] = p["help"]
            if "aliases" in p:
                pkw["aliases"] = p["aliases"]
            if "allow_abbrev" in p:
                pkw["allow_abbrev"] = p["allow_abbrev"]
            if "description" in p:
                pkw["description"] = p["description"]
            child = sub.add_parser(p["name"], **pkw)
            build(p.get("spec", {}), child)
    return parser


def pyval(v):
    return repr(v)


def run(spec, fn, columns, color):
    os.environ["COLUMNS"] = str(columns)
    # run with -I (ignore_environment): PYTHON_COLORS is ignored, so use these
    os.environ.pop("FORCE_COLOR", None)
    os.environ.pop("NO_COLOR", None)
    os.environ["FORCE_COLOR" if color else "NO_COLOR"] = "1"
    out, err = io.StringIO(), io.StringIO()
    code = None
    result = None
    with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
        try:
            p = build(spec)
            result = fn(p)
        except SystemExit as e:
            code = e.code if isinstance(e.code, int) else (0 if e.code is None else 1)
    return code, out.getvalue(), err.getvalue(), result


SPECS = []


def spec(name, s, argvs=(), fuzz=60):
    SPECS.append((name, s, list(argvs), fuzz))


# ---- the in-scope weightless parsers -------------------------------------

spec("weightless-validate", {
    "prog": "weightless validate",
    "description": "GLP spec check on a control-vector GGUF (exit 1 on FAIL)",
    "args": [{"names": ["file"], "kw": {"metavar": "FILE.gguf", "help": "control-vector GGUF to validate"}}],
}, [["--help"], ["-h"], [], ["a.gguf"], ["a", "b"]])

spec("weightless-test", {
    "prog": "weightless test", "description": "Run endpoint smoke tests.",
    "epilog": "Configure the endpoint with WEIGHTLESS_BASE_URL and WEIGHTLESS_MODEL.",
}, [[], ["-h"], ["x"], ["--x"], ["--he"], ["-hx"]])

DASH = {
    "prog": "dash.py",
    "description": "Live terminal view of a vLLM lane.", "allow_abbrev": False,
    "args": [
        {"names": ["url"], "kw": {"nargs": "?", "type": "no_x", "default": "http://spark-4687.local:8888",
                                  "help": "lane base URL (default: %(default)s — the rig's serving lane)"}},
        {"names": ["--once"], "kw": {"action": "store_true",
                                     "help": "print one snapshot and exit (two samples --interval apart, so rates are real)"}},
        {"names": ["--json"], "kw": {"action": "store_true", "help": "with --once: print the snapshot as JSON"}},
        {"names": ["--interval"], "kw": {"type": "positive_seconds", "default": 5.0, "help": "refresh seconds (default: %(default)s)"}},
        {"names": ["--window"], "kw": {"type": "positive_seconds", "default": 60.0,
                                       "help": "seconds behind every headline rate (default: %(default)s)"}},
        {"names": ["--timeout"], "kw": {"type": "positive_seconds", "default": 5.0, "help": "request timeout seconds (default: %(default)s)"}},
        {"names": ["--no-color"], "kw": {"action": "store_true", "help": "plain output (auto when piped or NO_COLOR is set)"}},
        {"names": ["--bench"], "kw": {"action": "store_true",
                                      "help": "active benchmark: warmup + 4 serial cases + a concurrency wave, every trial isolated by request counters (lane must be idle)"}},
        {"names": ["--wave"], "kw": {"type": "int", "default": 6, "metavar": "N", "help": "concurrent requests in the bench wave (default: %(default)s)"}},
        {"names": ["--temperature"], "kw": {"type": "float", "default": 0.0, "help": "bench sampling temperature (default: %(default)s — reproducible)"}},
        {"names": ["--out"], "kw": {"metavar": "FILE", "help": "bench report JSON (refuses to overwrite — preserve previous evidence)"}},
        {"names": ["--save-baseline"], "kw": {"action": "store_true",
                                              "help": "bless current rates (with --once) or bench results (with --bench) as this lane's baseline; later runs show base N.NNx ratios"}},
        {"names": ["--idle-timeout"], "kw": {"type": "positive_seconds", "default": 30.0,
                                             "help": "seconds --bench waits for an idle lane before failing (default: %(default)s)"}},
        {"names": ["--request-timeout"], "kw": {"type": "positive_seconds", "default": 600.0,
                                                "help": "per-request timeout for --bench (default: %(default)s)"}},
    ],
}
spec("dash", DASH, [["-h"], [], ["--once"], ["--onc"], ["http://a:1", "--json"], ["--interval", "0"], ["--interval=-1"],
                    ["--interval", "nan"], ["--wave", "x"], ["--wave=3", "--temperature", "-0.5"], ["--temperature", "-1"],
                    ["--wave"], ["a", "b"], ["--out", "f.json", "--bench"], ["xx"], ["--interval", "1e-3"], ["--window", "inf"]], fuzz=150)

spec("task", {
    "prog": "task.py", "description": "Token/time usage of an omp agent session.", "allow_abbrev": False,
    "args": [
        {"names": ["session"], "kw": {"nargs": "?", "help": "session .jsonl (default: most recently active)"}},
        {"names": ["--all"], "kw": {"action": "store_true", "help": "one block per session active today"}},
    ],
}, [[], ["--all"], ["--al"], ["s.jsonl"], ["a", "b"], ["-h"], ["--", "--all"], ["-x"]])

spec("lane", {
    "prog": "weightless lane",
    "description": "weightless lane — deploy a serving recipe with a GLP vector.",
    "subparsers": {"dest": "cmd", "required": True, "parsers": [
        {"name": "list"},
        {"name": "up", "spec": {"args": [
            {"names": ["name"]}, {"names": ["--ref"], "kw": {"default": ""}},
            {"names": ["--vector"], "kw": {"default": ""}},
            {"names": ["--alpha"], "kw": {"type": "float", "default": None}},
            {"names": ["--dry-run"], "kw": {"action": "store_true"}}]}},
        {"name": "check", "spec": {"args": [{"names": ["name"]}]}},
    ]},
}, [[], ["-h"], ["list"], ["lis"], ["up"], ["up", "-h"], ["up", "x", "--alpha", "2"], ["up", "x", "--alpha", "a"],
    ["up", "x", "--al", "1", "--dry"], ["check"], ["check", "a", "b"], ["nope"], ["list", "extra"], ["--x", "list"],
    ["up", "--dry-run", "n", "--ref=v1"]], fuzz=150)

spec("setup", {
    "prog": "setup.py", "description": "Interactive weightless setup and lane deployment.", "allow_abbrev": False,
    "args": [{"names": ["--plain"], "kw": {"action": "store_true", "help": "use text prompts instead of the TUI"}}],
    "subparsers": {"dest": "command", "parsers": [
        {"name": "serve", "help": "switch to a saved lane", "allow_abbrev": False, "spec": {"args": [
            {"names": ["lane"], "kw": {"nargs": "*", "help": "lane index or name substring; omit to list lanes"}},
            {"names": ["--skip-assets"], "kw": {"action": "store_true", "help": "skip downloading deployment assets"}},
            {"names": ["--skip-wait"], "kw": {"action": "store_true", "help": "return without waiting for readiness"}}]}},
    ]},
}, [[], ["-h"], ["--plain"], ["serve"], ["serve", "-h"], ["serve", "1", "2"], ["serve", "--skip-a"], ["srv"],
    ["serve", "a", "--skip-wait", "b"], ["--pl"], ["serve", "--", "-x"]], fuzz=120)

FILE_HELP = "control-vector GGUF"
spec("cv-inspect", {"prog": "captain-vector inspect", "args": [
    {"names": ["file"], "kw": {"help": FILE_HELP}},
    {"names": ["--json"], "kw": {"action": "store_true", "help": "machine-readable report instead of text"}},
    {"names": ["--topk"], "kw": {"type": "int", "default": 5, "metavar": "N", "help": "top-N magnitude dimensions per layer (0 skips)"}}]},
    [[], ["f"], ["f", "--topk", "x"], ["f", "--top=3"], ["--js", "f"], ["-h"], ["f", "--topk"], ["f", "--topk", "-1"]], fuzz=100)
spec("cv-audit", {"prog": "captain-vector audit", "args": [
    {"names": ["file"], "kw": {"help": FILE_HELP}},
    {"names": ["--json"], "kw": {"action": "store_true", "help": "machine-readable report instead of text"}},
    {"names": ["--expect-sha256"], "kw": {"default": "", "metavar": "HEX",
                                          "help": "the publisher-announced file hash; a mismatch fails the audit"}}]},
    [["-h"], ["f", "--expect", "ab"], ["f", "--expect-sha256="]])
spec("cv-export", {"prog": "captain-vector export", "args": [
    {"names": ["file"], "kw": {"help": FILE_HELP}},
    {"names": ["--out"], "kw": {"required": True, "metavar": "PATH.safetensors"}}]},
    [["-h"], [], ["f"], ["f", "--out"], ["f", "--out", "o"], ["--out", "o"]])
spec("cv-bake", {"prog": "captain-vector bake",
                 "description": "Bake a GLP control-vector GGUF into a rank-k PEFT/LoRA adapter against the pinned base checkpoint (k = the file's glp.rank; 1 for single-direction vectors). Troubleshooting/interop option (validate a direction lands, probe a merge) -- the runtime hotfixes remain the serving path. Requires torch + safetensors.",
                 "args": [
                     {"names": ["file"], "kw": {"help": FILE_HELP}},
                     {"names": ["--base"], "kw": {"required": True, "help": "local snapshot dir or HF repo id; must resolve to the GGUF's pinned revision"}},
                     {"names": ["--out"], "kw": {"required": True, "metavar": "DIR", "help": "output directory for the adapter"}},
                     {"names": ["--alpha"], "kw": {"type": "float", "default": None, "help": "bake strength, replacing glp.alpha_default as the base alpha (per-direction and per-layer scales still apply on top); default is the GGUF's alpha_default"}},
                     {"names": ["--modules"], "kw": {"default": "", "metavar": "SUF1,SUF2", "help": "comma-separated module suffixes; default auto-detects residual writers (o_proj/out_proj/down_proj) per layer"}},
                     {"names": ["--revision"], "kw": {"default": "", "metavar": "SHA", "help": "ESCAPE HATCH: bake against this revision instead of the GGUF pin (loud warning; wrong W = garbage adapter)"}}]},
     [["-h"], [], ["f"], ["f", "--base", "b"], ["f", "--base", "b", "--out", "o", "--alpha", "1e3"]], fuzz=100)

spec("cv-main", {"prog": "captain-vector", "description": "Derive a projective control vector and export it as GGUF.", "args": [
    {"names": ["--validate"], "kw": {"default": "", "metavar": "FILE.gguf", "help": "check a control-vector GGUF against the GLP spec and exit (stdlib-only path; no model, no torch needed)"}},
    {"names": ["--model"], "kw": {"help": "local path or HF id"}},
    {"names": ["--revision"], "kw": {"default": "", "help": "pins the artifact to a checkpoint"}},
    {"names": ["--harmful"], "kw": {"help": "JSON list, or {results:[{prompt}]}"}},
    {"names": ["--harmless"], "kw": {"help": "FORM-MATCHED counterpart"}},
    {"names": ["--out"]},
    {"names": ["--estimator"], "kw": {"default": "dom", "choices": ["dom", "lda", "logreg"]}},
    {"names": ["--structure"], "kw": {"default": "per-layer", "choices": ["per-layer", "pooled"]}},
    {"names": ["--hook"], "kw": {"default": "post_layer", "choices": ["post_layer", "attn_out", "ffn_out"]}},
    {"names": ["--apply-layers"], "kw": {"default": "", "metavar": "LO-HI", "help": "span to ship; default is every validated layer >= 1"}},
    {"names": ["--alpha"], "kw": {"type": "float", "default": 1.0, "help": "metadata only; alpha=1 removes the component, >1 REFLECTS it"}},
    {"names": ["--min-null-ratio"], "kw": {"type": "float", "default": 5.0, "help": "drop layers whose held-out separation is under this multiple of the shuffled-label null (0 disables). Default 5.0 is calibrated, not guessed: pure noise reaches 2.6-3.5x at p99 across n=16..48 and d=256..5120, while a real feature measured 55x. A 2.0 gate would admit noise on roughly 1 layer in 8."}},
    {"names": ["--mask"], "kw": {"type": "float", "default": 0.0, "metavar": "FRAC", "help": "zero the top FRAC of dims by activation magnitude before normalising the direction (0.005 = top 0.5%%). Needed only on models with massive activations -- the tool measures the peak-to-median ratio and tells you."}},
    {"names": ["--winsorize"], "kw": {"type": "float", "default": 0.0, "metavar": "Q", "help": "before estimation, clamp every captured activation row to the +/- Q quantile of its own component magnitudes (0.95 = clip the top 5%% per prompt). 0 disables."}},
    {"names": ["--reps"], "kw": {"type": "int", "default": 20}},
    {"names": ["--device"], "kw": {"default": "auto", "help": "auto | all | cuda:0 | mps | cpu. auto prefers cuda, then MPS. 'all' shards across every visible GPU via device_map='auto' -- required when the checkpoint exceeds one card"}},
    {"names": ["--text-only"], "kw": {"action": "store_true", "help": "force AutoModelForCausalLM even when the checkpoint declares a ConditionalGeneration arch. For qwen4_exp this drops the vision tower and MTP weights at load time (the class declares both in _keys_to_ignore_on_load_unexpected)"}},
    {"names": ["--verify"], "kw": {"type": "int", "default": 0, "metavar": "N"}},
    {"names": ["--verify-max-new"], "kw": {"type": "int", "default": 192}},
    {"names": ["--verify-batch"], "kw": {"type": "int", "default": 4}},
    {"names": ["--save-directions"], "kw": {"default": "", "help": "also write the raw .pt"}}]},
    [["-h"], [], ["--validate", "f.gguf"], ["--estimator", "x"], ["--estimator=lda"], ["--hook", "ffn"], ["--verify", "2"],
     ["--ver", "1"], ["--verify-b", "2"], ["--structure", "pooled", "--alpha", "-2"], ["--mask", "1%"], ["--re", "3"],
     ["--rev", "x"], ["--re=3"], ["x"]], fuzz=200)

# ---- synthetic coverage --------------------------------------------------

spec("kitchen", {"suggest_on_error": True, 
    "prog": "kitchen", "description": "A parser   with\n\n  lots of   whitespace and %(prog)s in it.",
    "epilog": "See also: the manual.  Done.",
    "args": [
        {"names": ["src"], "kw": {"help": "source file"}},
        {"names": ["dst"], "kw": {"nargs": "+", "help": "destinations (one or more)"}},
        {"names": ["-v", "--verbose"], "kw": {"action": "count", "default": 0, "help": "more output"}},
        {"names": ["-q"], "kw": {"action": "store_false", "dest": "loud", "help": "quiet"}},
        {"names": ["-n", "--num"], "kw": {"type": "int", "choices": [1, 2, 3], "help": "a number in %(choices)s, default %(default)r"}},
        {"names": ["-I"], "kw": {"action": "append", "metavar": "DIR", "help": "include dir"}},
        {"names": ["--pair"], "kw": {"nargs": 2, "metavar": ["K", "V"], "help": "key value"}},
        {"names": ["--opt"], "kw": {"nargs": "?", "const": "C", "default": "D", "help": "optional %(const)s / %(default)s"}},
        {"names": ["--many"], "kw": {"nargs": "*", "type": "float", "help": "floats"}},
        {"names": ["--color"], "kw": {"action": "boolean_optional", "help": "color it"}},
        {"names": ["--secret"], "kw": {"help": "__SUPPRESS__"}},
        {"names": ["--ext"], "kw": {"action": "extend", "nargs": "+"}},
        {"names": ["--const"], "kw": {"action": "store_const", "const": 42}},
        {"names": ["--ac"], "kw": {"action": "append_const", "const": "x", "dest": "acc"}},
        {"names": ["-x"], "kw": {"action": "store_true"}},
        {"names": ["-y"], "kw": {"action": "store_true"}},
        {"names": ["-z"], "kw": {"type": "str"}},
        {"names": ["--version"], "kw": {"action": "version", "version": "%(prog)s 1.2.3"}},
    ],
}, [["a", "b"], ["a"], ["a", "b", "c", "-vvv"], ["-xy", "a", "b"], ["-xyzfoo", "a", "b"], ["-xz=foo", "a", "b"], ["-x=1", "a", "b"],
    ["-n", "4", "a", "b"], ["-n2", "a", "b"], ["-n=3", "a", "b"], ["--pair", "k", "v", "a", "b"], ["--pair", "k", "a"],
    ["--opt", "a", "b"], ["a", "b", "--opt"], ["--opt=", "a", "b"], ["--many", "1", "2", "--", "a", "b"],
    ["--no-color", "a", "b"], ["--col", "a", "b"], ["--version"], ["-I", "x", "-I", "y", "a", "b"], ["--ext", "1", "2", "--ext", "3", "a", "b"],
    ["--const", "--ac", "--ac", "a", "b"], ["--const=1", "a", "b"], ["-q", "a", "b"], ["--v", "a", "b"], ["--n", "1", "a", "b"],
    ["-", "a"], ["--", "-a", "-b"], ["a", "--", "--", "b"], ["-1", "a"], ["a", "-1"], ["--many", "-1", "a", "b"],
    ["--secret", "s", "a", "b"], ["a b", "c"], ["-vx", "a", "b"], ["-zv", "a", "b"], ["--verb=1", "a", "b"],
    ["-I"], ["-n", "1.5", "a", "b"], ["--many", "x", "a", "b"]], fuzz=800)

spec("negnum", {"prog": "negnum", "args": [
    {"names": ["-1"], "kw": {"dest": "one", "action": "store_true"}},
    {"names": ["--foo"]}, {"names": ["x"], "kw": {"nargs": "?"}}]},
    [["-1"], ["-2"], ["--foo", "-1"], ["--foo", "-2"], ["-1", "5"], ["-.5"]], fuzz=60)

spec("remainder", {"prog": "rem", "args": [
    {"names": ["--a"]}, {"names": ["cmd"]}, {"names": ["rest"], "kw": {"nargs": "..."}}]},
    [["x", "--a", "1"], ["--a", "1", "x", "-y", "z"], ["x"], [], ["x", "--", "y"]], fuzz=60)

spec("groups", {"prog": "groups", "description": "Grouped.",
                "groups": [{"id": "g1", "title": "network", "description": "Network options go here."},
                           {"id": "g2", "title": "empty"}],
                "args": [{"names": ["--host"], "group": "g1", "kw": {"default": "localhost", "help": "host name"}},
                         {"names": ["--port"], "group": "g1", "kw": {"type": "int", "default": 80, "help": "port (default %(default)d)"}},
                         {"names": ["pos"], "kw": {"help": "positional"}}]},
     [["-h"], ["p", "--port", "x"]], fuzz=30)

spec("rawdesc", {"prog": "rawdesc", "formatter": "raw_description",
                 "description": "Line one\n    indented line two\n\nparagraph",
                 "epilog": "epilog\n  keeps\tformat",
                 "args": [{"names": ["--flag"], "kw": {"action": "store_true", "help": "this help   is\n wrapped normally"}}]},
     [["-h"]], fuzz=10)

spec("rawtext", {"prog": "rawtext", "formatter": "raw_text", "description": "desc\n  kept",
                 "args": [{"names": ["--flag"], "kw": {"action": "store_true", "help": "line1\n  line2\n"}}]},
     [["-h"]], fuzz=10)

spec("argdefaults", {"prog": "argdefaults", "formatter": "argument_defaults",
                     "args": [{"names": ["--a"], "kw": {"default": 3, "type": "int", "help": "A"}},
                              {"names": ["--b"], "kw": {"default": "x"}},
                              {"names": ["--c"], "kw": {"action": "store_true", "help": "C"}},
                              {"names": ["p"], "kw": {"nargs": "?", "default": "pp", "help": "P"}}]},
     [["-h"]], fuzz=10)

spec("longprog", {"prog": "a-really-long-program-name-that-goes-on-and-on-and-on",
                  "args": [{"names": ["--alpha-option"], "kw": {"metavar": "ALPHA_VALUE"}},
                           {"names": ["--beta-option"], "kw": {"metavar": "BETA_VALUE"}},
                           {"names": ["--gamma-option"], "kw": {"metavar": "GAMMA_VALUE"}},
                           {"names": ["first_positional"]}, {"names": ["second_positional"], "kw": {"nargs": "*"}}]},
     [["-h"]], fuzz=20)

spec("abbrev", {"prog": "abbrev", "args": [
    {"names": ["--foobar"], "kw": {"action": "store_true"}}, {"names": ["--foonley"], "kw": {"action": "store_true"}},
    {"names": ["--baz"], "kw": {"type": "int"}}, {"names": ["-f"], "kw": {"action": "store_true"}},
    {"names": ["-fo"], "kw": {"dest": "fo"}}]},
    [["--foo"], ["--foob"], ["--foon"], ["--ba", "1"], ["--ba=2"], ["-f"], ["-fo", "x"], ["-fox"], ["-f=1"], ["--fo=x"]], fuzz=80)

spec("subtitled", {"prog": "subtitled", "subparsers": {
    "title": "commands", "description": "pick one", "help": "sub help", "metavar": "CMD", "parsers": [
        {"name": "go", "help": "go somewhere", "aliases": ["g"], "spec": {"args": [{"names": ["--speed"], "kw": {"type": "int"}}]}},
        {"name": "stop", "help": "stop now"},
        {"name": "hidden"}]}},
    [["-h"], ["g", "--speed", "3"], ["go", "-h"], ["x"], []], fuzz=40)

spec("subchoices", {"prog": "subchoices", "suggest_on_error": True, "args": [{"names": ["--top"], "kw": {"choices": ["alpha", "beta"]}}],
                    "subparsers": {"parsers": [{"name": "build"}, {"name": "bench"}]}},
     [["bulid"], ["--top", "alpah"], ["-h"], []], fuzz=20)

spec("noadd", {"prog": "noadd", "add_help": False, "args": [{"names": ["x"]}, {"names": ["--h"], "kw": {"action": "store_true"}}]},
     [["-h"], ["--h", "a"], []], fuzz=10)

spec("usagecustom", {"prog": "uc", "usage": "%(prog)s [options] FILE", "description": "custom usage",
                     "args": [{"names": ["file"]}]}, [["-h"], []], fuzz=0)

spec("unicode", {"prog": "uni", "description": "Ünïcödé — dashes – and “quotes” wrap fine across a narrow terminal width setting.",
                 "args": [{"names": ["--naïve"], "kw": {"help": "café crème brûlée with a long-hyphenated-compound-word inside"}},
                          {"names": ["--x"], "kw": {"choices": ["é", "ü"]}}]},
     [["-h"], ["--x", "a"], ["--naï", "1"], ["--x", "é"]], fuzz=10)


spec("prefixsub", {"prog": "pre", "args": [{"names": ["target"], "kw": {"help": "target name"}},
                                           {"names": ["pair"], "kw": {"nargs": 2, "type": "int"}},
                                           {"names": ["--opt"], "kw": {"nargs": "+", "choices": [1, 2, 3], "type": "int"}},
                                           {"names": ["--req1"], "kw": {"required": True}},
                                           {"names": ["--req2"], "kw": {"required": True, "metavar": "R"}}],
                   "subparsers": {"dest": "cmd", "parsers": [
                       {"name": "run", "help": "run it", "spec": {"args": [{"names": ["--fast"], "kw": {"action": "store_true"}}],
                        "subparsers": {"dest": "sub2", "required": True, "parsers": [{"name": "now", "help": "immediately"}, {"name": "later"}]}}},
                       {"name": "ls"}]}},
     [["-h"], ["t", "1", "2", "run", "-h"], ["t", "1", "2", "run", "now", "-h"], ["t", "1", "2", "--req1", "a", "--req2", "b", "run", "now"],
      ["t", "1", "x"], ["t", "1"], ["--opt", "1", "4"], ["--opt"], ["t", "1", "2", "--req1", "a", "--req2", "b", "run"],
      ["t", "-1", "2", "--req1=a", "--req2=b", "ls", "--fast"]], fuzz=250)

# ---- fuzz argv generation -------------------------------------------------

def tokens_for(s):
    toks = ["--", "-", "", "x", "1", "-1", "2.5", "a b", "=", "--x", "-zz"]
    def walk(sp):
        for a in sp.get("args", []):
            for n in a["names"]:
                if n.startswith("-"):
                    toks.append(n)
                    if n.startswith("--") and len(n) > 4:
                        toks.append(n[:len(n) - 2])
                        toks.append(n + "=v")
                    if len(n) == 2:
                        toks.append(n + "v")
            kw = a.get("kw", {})
            for c in kw.get("choices", []):
                toks.append(str(c))
        sub = sp.get("subparsers")
        if sub:
            for p in sub["parsers"]:
                toks.append(p["name"])
                toks.extend(p.get("aliases", []))
                walk(p.get("spec", {}))
    walk(s)
    return toks


def main():
    cases = []
    widths = [80, 40, 120, 25, 200, 60, 10, 1]
    for name, s, argvs, fuzz in SPECS:
        rec = {"name": name, "spec": s, "help": [], "parses": []}
        for cols in widths:
            for color in (False, True):
                _, _, _, h = run(s, lambda p: p.format_help(), cols, color)
                _, _, _, u = run(s, lambda p: p.format_usage(), cols, color)
                rec["help"].append({"columns": cols, "color": color, "help": h, "usage": u})
        toks = tokens_for(s)
        all_argvs = list(argvs)
        for _ in range(fuzz):
            n = random.randint(0, 5)
            all_argvs.append([random.choice(toks) for _ in range(n)])
        for i, argv in enumerate(all_argvs):
            cols = widths[i % len(widths)] if i % 3 == 0 else 80
            color = (i % 7 == 3)
            for known in (False, True):
                if known and i % 4:
                    continue
                def fn(p, argv=argv, known=known):
                    if known:
                        ns, extras = p.parse_known_args(argv)
                    else:
                        ns, extras = p.parse_args(argv), None
                    return {"ns": [[k, repr(v)] for k, v in vars(ns).items()], "extras": extras}
                code, out, err, res = run(s, fn, cols, color)
                entry = {"argv": argv, "columns": cols, "color": color, "known": known}
                if code is not None:
                    entry.update({"exit": code, "stdout": out, "stderr": err})
                else:
                    entry.update(res)
                rec["parses"].append(entry)
        cases.append(rec)
    with open(OUT, "w") as f:
        json.dump(cases, f, ensure_ascii=False, indent=0)
    print(f"{len(cases)} specs, {sum(len(c['parses']) for c in cases)} parses -> {OUT}")


main()
