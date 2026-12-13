import json, math, os, sys, glob
ROOT = "/home/lijkott/Documents/github/Featherust"
sys.path.insert(0, ROOT + "/weightless/tools/captain-vector")
import captain_vector as cv
FX = ROOT + "/rust/app-fixtures/cv"

def enc(v):
    if isinstance(v, bool) or v is None or isinstance(v, str):
        return v
    if isinstance(v, int):
        return v if -2**63 <= v < 2**63 else {"$int": str(v)}
    if isinstance(v, float):
        if math.isnan(v): return {"$num": "NaN"}
        if math.isinf(v): return {"$num": "Infinity" if v > 0 else "-Infinity"}
        if v == 0 and math.copysign(1, v) < 0: return {"$num": "-0"}
        return v
    if isinstance(v, tuple):
        return {"$tuple": [enc(x) for x in v]}
    if isinstance(v, list):
        return [enc(x) for x in v]
    if isinstance(v, dict):
        if all(isinstance(k, str) for k in v):
            return {k: enc(x) for k, x in v.items()}
        return {"$dict": [[enc(k), enc(x)] for k, x in v.items()]}
    raise TypeError(type(v))

lines = []
def add(fn, *args):
    lines.append(json.dumps({"fn": fn, "args": [enc(a) for a in args]}))

files = sorted(glob.glob(FX + "/*.gguf"))
for i, f in enumerate(files):
    add("inspect_gguf", f, 5)
    add("audit_gguf", f, None)
    if i % 3 == 0:
        add("inspect_gguf", f, 0)
        add("inspect_gguf", f, 200)
    if i % 4 == 0:
        add("audit_gguf", f, "DEADBEEF")
    add("export_safetensors", f, f"/tmp/claude-1000/cv/out/{os.path.basename(f)}.safetensors")
    try:
        add("format_inspect", cv.inspect_gguf(f, 5))
    except Exception:
        pass
    try:
        rep = cv.audit_gguf(f)
        add("format_audit", rep)
        add("audit_gguf", f, rep.get("identity", {}).get("sha256", "x").upper())
    except Exception:
        pass
    try:
        meta, tensors = cv._read_gguf(f)
        layers = sorted({cv._parse_direction_name(t[0])[0] for t in tensors if cv._parse_direction_name(t[0])})
        add("glp_alphas", meta, layers, None)
        add("glp_alphas", meta, layers, 2.5)
    except Exception:
        pass
add("export_safetensors", FX + "/good-r1.gguf", "/tmp/claude-1000/cv/no/such/dir/x.safetensors")
add("inspect_gguf", FX, 5)
add("inspect_gguf", FX + "/missing.gguf", 5)
add("audit_gguf", FX + "/missing.gguf", None)
add("glp_alphas", {"glp.rank": "x"}, [1], None)
add("glp_alphas", {"glp.rank": 2, "glp.dir_scales": "1,nan"}, [1, 2, True, 1.0, "a"], None)
add("glp_alphas", {"glp.layer_scales": "1:2,1:3, 2 :inf"}, [2, 1], "1e3")
add("glp_alphas", {"glp.dir_scales": 5}, [1], None)
add("glp_alphas", {"glp.rank": [1]}, [1], None)
add("glp_alphas", {"glp.alpha_default": None}, [1], None)
add("glp_alphas", {}, [[1]], None)
add("glp_alphas", {}, 5, None)
add("glp_alphas", [], [1], None)
add("glp_alphas", {"glp.rank": 0.0, "glp.alpha_default": True}, [], 0)
open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "record-inputs.jsonl"), "w").write("\n".join(lines) + "\n")
print(len(lines))
