#!/usr/bin/env python3
"""Write the GGUF fixtures for the captain-vector file-tool cases (stdlib only).

    python3 make_fixtures.py            writes every fixture next to this script
    python3 make_fixtures.py --big P    also writes a ~100 MB rank-12 file to P (timing)

Each fixture targets one reader/validate/inspect/export/audit path; the name says
which. Values come from seeded random.Random, so reruns write identical bytes.
"""
import hashlib
import math
import os
import random
import struct
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
pack = struct.pack


# --- encoders ----------------------------------------------------------------
def s(x):
    b = x if isinstance(x, bytes) else x.encode()
    return pack("<Q", len(b)) + b


def kv(k, vt, payload):
    return s(k) + pack("<I", vt) + payload


def kv_str(k, v):
    return kv(k, 8, s(v))


def kv_u32(k, v):
    return kv(k, 4, pack("<I", v))


def kv_i32(k, v):
    return kv(k, 5, pack("<i", v))


def kv_f32(k, v):
    return kv(k, 6, pack("<f", v))


def kv_bool(k, v):
    return kv(k, 7, pack("<B", v))


def kv_u64(k, v):
    return kv(k, 10, pack("<Q", v))


def kv_i64(k, v):
    return kv(k, 11, pack("<q", v))


def kv_f64(k, v):
    return kv(k, 12, pack("<d", v))


def kv_arr(k, et, n, payload):
    return kv(k, 9, pack("<IQ", et, n) + payload)


def f32(vals):
    return pack(f"<{len(vals)}f", *vals)


def f16(vals):
    return pack(f"<{len(vals)}e", *vals)


def tensor(name, vals=None, dims=None, dtype=0, raw=None, offset=None):
    if raw is None:
        raw = f16(vals) if dtype == 1 else f32(vals)
    if dims is None:
        dims = (len(vals),)
    return {"name": name, "dims": tuple(dims), "dtype": dtype, "raw": raw,
            "offset": offset}


def gguf(kvs, tensors, version=3, tail=b"", data=None, n_tensors=None, n_kv=None):
    """Assemble a GGUF v3 blob. Tensors without an explicit offset are laid
    out back to back; with `data`, offsets are explicit and `data` is the
    whole tensor-data region."""
    nt = len(tensors) if n_tensors is None else n_tensors
    nk = len(kvs) if n_kv is None else n_kv
    blob = b"GGUF" + pack("<IQQ", version, nt, nk) + b"".join(kvs)
    infos, region, off = b"", b"", 0
    for t in tensors:
        o = t["offset"] if t["offset"] is not None else off
        name = t["name"]
        infos += s(name) + pack("<I", len(t["dims"]))
        infos += pack(f"<{len(t['dims'])}Q", *t["dims"])
        infos += pack("<I", t["dtype"]) + pack("<Q", o)
        if t["offset"] is None:
            region += t["raw"]
            off += len(t["raw"])
    blob += infos
    blob += b"\0" * ((32 - len(blob) % 32) % 32)
    return blob + (region if data is None else data) + tail


def unit(v):
    n = math.sqrt(sum(x * x for x in v))
    return [x / n for x in v]


def rand_unit(rng, n):
    return unit([rng.gauss(0.0, 1.0) for _ in range(n)])


def smooth_stack(rng, layers, n, drift=0.3):
    """Unit directions that drift slowly across depth (positive adjacent cos)."""
    base = [rng.gauss(0.0, 1.0) for _ in range(n)]
    out = {}
    for L in layers:
        base = [b + drift * rng.gauss(0.0, 1.0) for b in base]
        out[L] = unit(base)
    return out


def orthonormal(rng, k, n):
    basis = []
    while len(basis) < k:
        v = [rng.gauss(0.0, 1.0) for _ in range(n)]
        for b in basis:
            d = sum(x * y for x, y in zip(v, b))
            v = [x - d * y for x, y in zip(v, b)]
        basis.append(unit(v))
    return basis


def content_sha(tensors):
    """glp.content_sha256 as the writer computes it: raw bytes by (layer, j)."""
    import re
    keyed = []
    for t in tensors:
        m = re.fullmatch(r"direction\.(\d+)(?:\.(\d+))?", t["name"])
        if m:
            keyed.append(((int(m.group(1)), int(m.group(2) or 0)), t["raw"]))
    h = hashlib.sha256()
    for _, raw in sorted(keyed, key=lambda x: x[0]):
        h.update(raw)
    return h.hexdigest()


def dirname(L, j=0):
    return f"direction.{L}" if j == 0 else f"direction.{L}.{j}"


PIN = "0123456789abcdef0123456789abcdef01234567"


def prov(name="Model", org="org", pin=PIN, url="https://huggingface.co/org/Model"):
    out = []
    if name is not None:
        out.append(kv_str("general.base_model.0.name", name))
    if org is not None:
        out.append(kv_str("general.base_model.0.organization", org))
    if pin is not None:
        out.append(kv_str("general.base_model.0.version", pin))
    if url is not None:
        out.append(kv_str("general.base_model.0.repo_url", url))
    return out


def glp_kvs(mode="project", version=1, hook="residual_stream_post_layer",
            derived="residual_stream_post_layer", alpha=1.0, rank=1, ortho=True,
            layers="", extra=(), provenance=True, method="dom",
            contrast="harmful-vs-harmless", created="2026-09-04"):
    out = [kv_str("general.architecture", "controlvector")]
    if mode is not None:
        out.append(kv_str("glp.mode", mode))
    if version is not None:
        out.append(kv_u32("glp.spec_version", version))
    if hook is not None:
        out.append(kv_str("glp.hook_point", hook))
    if derived is not None:
        out.append(kv_str("glp.derived_at", derived))
    if alpha is not None:
        out.append(kv_f32("glp.alpha_default", alpha))
    if rank is not None:
        out.append(kv_u32("glp.rank", rank))
    if ortho is not None:
        out.append(kv_bool("glp.orthonormal", ortho))
    if provenance:
        out += prov()
    if method is not None:
        out.append(kv_str("glp.method", method))
    if contrast is not None:
        out.append(kv_str("glp.contrast", contrast))
    if created is not None:
        out.append(kv_str("glp.created", created))
    if layers:
        out.append(kv_str("glp.layer_ids_zero_based", layers))
    out += list(extra)
    return out


def rank1(dirs):
    return [tensor(dirname(L), v) for L, v in sorted(dirs.items())]


def with_sha(kvs, tensors, sha=None):
    return kvs + [kv_str("glp.content_sha256", sha or content_sha(tensors))]


FIXTURES = {}


def fixture(name, blob):
    FIXTURES[name] = blob


def build_all():
    rng = random.Random(1234)
    U1, U2 = [0.5, 0.5, 0.5, 0.5], [1.0, 0.0, 0.0, 0.0]

    # -- conformant -----------------------------------------------------------
    t = [tensor("direction.1", U1), tensor("direction.2", U2)]
    fixture("good-r1.gguf", gguf(with_sha(glp_kvs(layers="1,2"), t), t))

    layers = list(range(3, 11))
    dirs = smooth_stack(rng, layers, 128)
    t = rank1(dirs)
    fixture("good-wide.gguf", gguf(with_sha(glp_kvs(
        layers=",".join(map(str, layers)), alpha=2.5, version=2,
        extra=[kv_str("glp.dose_cos", ",".join(f"{L}:{0.02 + 0.003 * i:.4f}" for i, L in enumerate(layers))),
               kv_str("glp.resid_norm_median", ",".join(f"{L}:{10.0 + 2.5 * i:.2f}" for i, L in enumerate(layers))),
               kv_str("glp.description", "a wide, smooth rank-1 vector"),
               kv_str("controlvector.note", "llama.cpp-compatible")]), t), t))

    # rank 2: orthonormal pairs, dir_scales, a per-layer scale, version 2
    t = []
    for L in (1, 2, 3):
        b = orthonormal(rng, 2, 8)
        t += [tensor(dirname(L, j), b[j]) for j in range(2)]
    fixture("good-r2.gguf", gguf(with_sha(glp_kvs(
        version=2, rank=2, alpha=2.0, layers="1,2,3",
        extra=[kv_str("glp.dir_scales", "1.0,0.5"),
               kv_str("glp.layer_scales", "2:1.5")]), t), t))

    # rank 3, wide (diffusion check runs), spec 3, hc fold hook
    t = []
    for L in range(2, 7):
        b = orthonormal(rng, 3, 64)
        t += [tensor(dirname(L, j), b[j]) for j in range(3)]
    fixture("good-r3-hc.gguf", gguf(with_sha(glp_kvs(
        version=3, rank=3, alpha=1.0, hook="hc_fold_pre_engram",
        derived="hc_fold_pre_engram", layers="2,3,4,5,6",
        extra=[kv_str("glp.dir_scales", "1,0.75,0.5")]), t), t))

    # metadata of every kv type and an array value
    t = [tensor("direction.1", U1), tensor("direction.2", U2)]
    fixture("kv-types.gguf", gguf(glp_kvs(layers="1,2", extra=[
        kv_i32("glp.i32", -7), kv_u64("glp.u64", 2 ** 64 - 1),
        kv_i64("glp.i64", -(2 ** 63)), kv_f64("glp.f64", 0.1),
        kv_f64("glp.f64_tiny", 1e-300), kv_f64("glp.f64_big", 1.5e300),
        kv_f64("glp.f64_nan", float("nan")), kv_f64("glp.f64_inf", float("-inf")),
        kv_f32("glp.f32", 0.1), kv_bool("glp.flag", 0),
        kv_arr("glp.arr_u32", 4, 3, pack("<3I", 1, 2, 3)),
        kv_arr("glp.arr_f64", 12, 2, pack("<2d", 1.0, 2.0)),
        kv_arr("general.empty", 0, 0, b""),
        kv_str("glp.empty", "")]), t))

    # unicode metadata: CJK, emoji, combining marks, controls, invisible chars
    weird = "日本語 ünïcödé 🚀 é tab\there nl\nhere bell\x07 zwsp​ nbsp  rtl‮ ls  quote' dq\" back\\slash"
    t = [tensor("direction.1", U1), tensor("direction.2", U2)]
    fixture("unicode.gguf", gguf(glp_kvs(layers="1,2", contrast=weird, extra=[
        kv_str("glp.description", "Ω" * 100),
        kv_str("glp.quote", "it's"),
        kv_str("glp.both", "it's \"x\""),
        kv_str("weird.kéy​🚀", "v"),
        kv_str("glp.surrogate_free", "\U0001f600\U000e0001﻿"),
        kv_str("glp.private", "\U000f0000 \U0010fffd")]) + [
        kv_str("general.base_model.0.repo_url", "https://日本.example/モデル")], t))

    # -- validate/audit: one failure per check --------------------------------
    t = [tensor("direction.1", U1), tensor("direction.2", U2)]
    fixture("legacy.gguf", gguf([kv_str("general.architecture", "controlvector"),
                                  kv_str("controlvector.model_hint", "llama"),
                                  kv_i32("controlvector.layer_count", 2)], t))
    fixture("dspark.gguf", gguf([kv_str("dspark.mode", "project"),
                                 kv_u32("dspark.rank", 1)], t))
    fixture("mode-add.gguf", gguf(glp_kvs(mode="add", layers="1,2"), t))
    fixture("mode-bad.gguf", gguf(glp_kvs(mode="Project!", layers="1,2"), t))
    fixture("mode-int.gguf", gguf([kv_u32("glp.mode", 5)] + glp_kvs(mode=None), t))
    fixture("spec-v7.gguf", gguf(glp_kvs(version=7), t))
    fixture("spec-float.gguf", gguf(glp_kvs(version=None, extra=[kv_f32("glp.spec_version", 2.0)]), t))
    fixture("spec-zero.gguf", gguf(glp_kvs(version=0), t))
    fixture("hook-bad.gguf", gguf(glp_kvs(hook="residual_stream_pre_layer"), t))
    fixture("transferred.gguf", gguf(glp_kvs(derived="attn_out_pre_residual"), t))
    fixture("derived-bad.gguf", gguf(glp_kvs(derived="somewhere"), t))
    fixture("no-derived.gguf", gguf(glp_kvs(derived=None), t))
    fixture("no-hook.gguf", gguf(glp_kvs(hook=None), t))
    fixture("hc-v1.gguf", gguf(glp_kvs(hook="hc_fold_pre_engram",
                                       derived="hc_fold_pre_engram"), t))
    fixture("project-missing.gguf", gguf(glp_kvs(alpha=None, rank=None, ortho=None), t))
    fixture("no-provenance.gguf", gguf(glp_kvs(provenance=False, method=None,
                                               contrast=None, created=None), t))
    fixture("pin-short.gguf", gguf(glp_kvs(provenance=False) + prov(pin="main"), t))
    fixture("pin-upper.gguf", gguf(glp_kvs(provenance=False) + prov(pin=PIN.upper()), t))
    fixture("pin-long.gguf", gguf(glp_kvs(provenance=False) + prov(pin=PIN + "ff"), t))
    fixture("long-contrast.gguf", gguf(glp_kvs(contrast="x" * 69 + "é" + "y" * 40), t))
    fixture("layers-mismatch.gguf", gguf(glp_kvs(layers="1,2,3,4,5,6,7"), t))
    fixture("layers-trailing-comma.gguf", gguf(glp_kvs(layers="2,1,"), t))
    fixture("sha-wrong.gguf", gguf(with_sha(glp_kvs(), t, sha="f" * 64), t))
    fixture("sha-right.gguf", gguf(with_sha(glp_kvs(), t), t))

    # tensors
    fixture("unexpected-tensor.gguf", gguf(glp_kvs(), t + [tensor("token_embd.weight", U1)]))
    fixture("layer0.gguf", gguf(glp_kvs(layers="0,1"), [tensor("direction.0", U1),
                                                        tensor("direction.1", U2)]))
    fixture("f16.gguf", gguf(glp_kvs(), [tensor("direction.1", U1, dtype=1),
                                         tensor("direction.2", U2, dtype=1)]))
    fixture("f16-mixed.gguf", gguf(glp_kvs(), [tensor("direction.1", U1),
                                               tensor("direction.2", [0.25, -0.5, 0.75, 1.0], dtype=1)]))
    fixture("q4-dtype.gguf", gguf(glp_kvs(), [tensor("direction.1", U1),
                                              tensor("direction.2", dims=(4,), dtype=2, raw=b"\x01" * 18)]))
    fixture("dtype-unknown-only.gguf", gguf(glp_kvs(), [tensor("direction.1", dims=(32,), dtype=8, raw=b"\x02" * 34)]))
    fixture("shape-2d.gguf", gguf(glp_kvs(), [tensor("direction.1", U1 + U2, dims=(4, 2)),
                                              tensor("direction.2", U2)]))
    fixture("shape-0d.gguf", gguf(glp_kvs(), [tensor("direction.1", [], dims=()),
                                              tensor("direction.2", U2)]))
    fixture("width-mismatch.gguf", gguf(glp_kvs(), [tensor("direction.1", U1),
                                                    tensor("direction.2", [0.6, 0.8])]))
    fixture("not-unit.gguf", gguf(glp_kvs(), [tensor("direction.1", [3.0, 4.0, 0.0, 0.0]),
                                              tensor("direction.2", [0.001, 0.0, 0.0, 0.0])]))
    fixture("no-tensors.gguf", gguf(glp_kvs(), []))
    fixture("only-foreign-tensors.gguf", gguf(glp_kvs(), [tensor("blk.0.weight", U1)]))
    fixture("unicode-digit-name.gguf", gguf(glp_kvs(), [tensor("direction.٣", U1),
                                                        tensor("direction.01", U2),
                                                        tensor("direction.1", U1)]))
    fixture("nan-inf.gguf", gguf(glp_kvs(), [
        tensor("direction.1", [float("nan"), 0.5, -float("nan"), 0.5]),
        tensor("direction.2", [float("inf"), 0.0, 0.0, -float("inf")]),
        tensor("direction.3", [0.5, 0.5, 0.5, 0.5])]))
    fixture("huge.gguf", gguf(glp_kvs(alpha=3.0e38), [
        tensor("direction.1", [3.0e38, -3.0e38, 1e-45, 0.0]),
        tensor("direction.2", [-0.0, 1e-40, 6e37, 1.0])]))
    fixture("f16-special.gguf", gguf(glp_kvs(), [
        tensor("direction.1", [65504.0, -65504.0, 6e-8, float("nan")], dtype=1),
        tensor("direction.2", [float("inf"), -0.0, 1.0, 0.5], dtype=1)]))

    # rank-k failures
    b = orthonormal(rng, 2, 4)
    fixture("rank2-v1.gguf", gguf(glp_kvs(version=1, rank=2, extra=[
        kv_str("glp.dir_scales", "1,1"), kv_str("glp.layer_scales", "1:2")]),
        [tensor(dirname(L, j), b[j]) for L in (1, 2) for j in (0, 1)]))
    fixture("rank2-no-ortho.gguf", gguf(glp_kvs(version=2, rank=2, ortho=None),
                                        [tensor(dirname(L, j), b[j]) for L in (1, 2) for j in (0, 1)]))
    fixture("rank2-not-ortho.gguf", gguf(glp_kvs(version=2, rank=2),
                                         [tensor(dirname(L, j), [U1, U2][j]) for L in (1, 2) for j in (0, 1)]))
    fixture("rank2-gap.gguf", gguf(glp_kvs(version=2, rank=2), [
        tensor("direction.1", b[0]), tensor("direction.1.2", b[1]),
        tensor("direction.2", b[0]), tensor("direction.2.1", b[1])]))
    fixture("rank2-uneven.gguf", gguf(glp_kvs(version=2, rank=2), [
        tensor("direction.1", b[0]), tensor("direction.1.1", b[1]),
        tensor("direction.2", b[0])]))
    fixture("rank-count-mismatch.gguf", gguf(glp_kvs(version=2, rank=3), [
        tensor(dirname(L, j), b[j]) for L in (1, 2) for j in (0, 1)]))
    fixture("rank2-missing-d0.gguf", gguf(glp_kvs(version=2, rank=2), [
        tensor("direction.1", b[0]), tensor("direction.1.1", b[1]),
        tensor("direction.2.1", b[1])]))
    fixture("dir-scales-count.gguf", gguf(glp_kvs(version=2, rank=2, extra=[
        kv_str("glp.dir_scales", "1,2,3")]),
        [tensor(dirname(L, j), b[j]) for L in (1, 2) for j in (0, 1)]))
    fixture("dir-scales-bad.gguf", gguf(glp_kvs(version=2, extra=[
        kv_str("glp.dir_scales", "abc")]), t))
    fixture("layer-scales-bad.gguf", gguf(glp_kvs(version=2, extra=[
        kv_str("glp.layer_scales", "1:x,2:1")]), t))
    fixture("layer-scales-int-bad.gguf", gguf(glp_kvs(version=2, extra=[
        kv_str("glp.layer_scales", "one:2")]), t))
    fixture("scales-v1.gguf", gguf(glp_kvs(version=1, extra=[
        kv_str("glp.dir_scales", "1"), kv_str("glp.layer_scales", " 1 : 0.5 ,2:+1_0.5")]), t))
    fixture("scales-python-syntax.gguf", gguf(glp_kvs(version=2, alpha=1.0, extra=[
        kv_str("glp.dir_scales", " 1_0.5 "), kv_str("glp.layer_scales", "١:2,02:-Infinity")]), t))
    fixture("rank-str.gguf", gguf(glp_kvs(rank=None, extra=[kv_str("glp.rank", "2")]), [
        tensor(dirname(L, j), b[j]) for L in (1, 2) for j in (0, 1)]))
    fixture("rank-f32.gguf", gguf(glp_kvs(rank=None, version=2, extra=[kv_f32("glp.rank", 2.0)]), [
        tensor(dirname(L, j), b[j]) for L in (1, 2) for j in (0, 1)]))
    fixture("rank-zero.gguf", gguf(glp_kvs(rank=0), t))
    fixture("rank-neg.gguf", gguf(glp_kvs(rank=None, extra=[kv_i32("glp.rank", -1)]), t))
    fixture("alpha-str.gguf", gguf(glp_kvs(alpha=None, extra=[kv_str("glp.alpha_default", " 1.5e0 ")]), t))
    fixture("alpha-bad.gguf", gguf(glp_kvs(alpha=None, extra=[kv_str("glp.alpha_default", "strong")]), t))
    fixture("alpha-neg.gguf", gguf(glp_kvs(alpha=-1.0), t))
    fixture("alpha-high.gguf", gguf(glp_kvs(alpha=6.0), t))
    fixture("alpha-nan.gguf", gguf(glp_kvs(alpha=float("nan")), t))
    fixture("alpha-inf.gguf", gguf(glp_kvs(alpha=float("inf")), t))
    fixture("alpha-i64.gguf", gguf(glp_kvs(alpha=None, extra=[kv_i64("glp.alpha_default", 3)]), t))

    # inspect: dose statistics
    dose_layers = (1, 2)
    fixture("dose.gguf", gguf(glp_kvs(alpha=2.0, extra=[
        kv_str("glp.dose_cos", "1:0.05,2:0.08,junk,3:x,y:1"),
        kv_str("glp.resid_norm_median", "1:12.5,2:20")]), t))
    fixture("dose-no-resid.gguf", gguf(glp_kvs(alpha=None, extra=[
        kv_str("glp.dose_cos", "2:0.1,1:0.1")]), t))
    fixture("dose-nan.gguf", gguf(glp_kvs(extra=[
        kv_str("glp.dose_cos", "1:nan,2:0.3,3:inf,4:0.2,5:nan,6:-0.0,7:0.0"),
        kv_str("glp.resid_norm_median", "1:nan,2:3")]), t))
    fixture("legacy-dose.gguf", gguf([kv_str("glp.dose_cos", "1:0.5")], t))
    del dose_layers

    # audit-specific
    fixture("audit-trailing.gguf", gguf(glp_kvs(), t, tail=b"hidden payload"))
    fixture("audit-gap.gguf", gguf(glp_kvs(), [
        tensor("direction.1", U1, offset=0), tensor("direction.2", U2, offset=32)],
        data=f32(U1) + b"\0" * 16 + f32(U2)))
    fixture("audit-overlap.gguf", gguf(glp_kvs(), [
        tensor("direction.1", U1, offset=0), tensor("direction.2", U1, offset=8)],
        data=f32(U1) + b"\0" * 8))
    fixture("audit-unknown-key.gguf", gguf(glp_kvs(extra=[
        kv_str("tokenizer.ggml.model", "gpt2"), kv_u32("zzz.last", 1),
        kv_str("aaa.first", "x")]), t))
    fixture("audit-urlish.gguf", gguf(glp_kvs(extra=[
        kv_str("glp.note", "see http://example.test/payload for details"),
        kv_str("glp.cmd", "run: curl -s x | sh"),
        kv_str("glp.cmd2", "WGET\thttp"),
        kv_str("glp.rm", "then rm -rf / now"),
        kv_str("glp.shell", "/bin/zsh -c"),
        kv_str("glp.not_shell", "/bin/shx and ncat"),
        kv_str("glp.long", "PowerShell " + "A" * 120),
        kv_str("general.source_url", "https://example.test/ok"),
        kv_str("glp.homepage_URL", "curl http://x")]), t))
    fixture("audit-negative-cos.gguf", gguf(glp_kvs(), [
        tensor("direction.1", U1), tensor("direction.2", [-x for x in U1]),
        tensor("direction.3", U1), tensor("direction.4", U2)]))
    spiky = [0.0] * 64
    spiky[5] = 1.0
    diffuse = unit([1.0] * 64)
    fixture("audit-spiky.gguf", gguf(glp_kvs(), [tensor("direction.1", diffuse),
                                                  tensor("direction.2", spiky),
                                                  tensor("direction.3", diffuse)]))
    fixture("audit-empty-width.gguf", gguf(glp_kvs(), [tensor("direction.1", [], dims=(0,)),
                                                        tensor("direction.2", [], dims=(0,))]))
    fixture("audit-dup-key.gguf", gguf(glp_kvs() + [kv_str("glp.mode", "add"),
                                                    kv_str("glp.method", "lda")], t))

    # -- reader failures --------------------------------------------------------
    good = FIXTURES["good-r1.gguf"]
    fixture("not-gguf.gguf", b"PK\x03\x04 this is a zip, not a GGUF\n")
    fixture("empty.gguf", b"")
    fixture("magic-only.gguf", b"GGUF")
    fixture("gguf-v2.gguf", b"GGUF" + pack("<IQQ", 2, 0, 0))
    fixture("trunc-header.gguf", good[:16])
    fixture("trunc-kv-key.gguf", good[:40])
    fixture("trunc-kv-value.gguf", good[:24 + 8 + len("general.architecture") + 4 + 3])
    fixture("trunc-tensor-info.gguf", good[:good.index(b"direction.1") + 5])
    fixture("trunc-payload.gguf", good[:-3])
    fixture("kv-type-bad.gguf", gguf([kv("glp.weird", 13, b"\0" * 8)], t))
    fixture("kv-type-u8.gguf", gguf([kv("glp.byte", 0, b"\x01")], t))
    fixture("kv-arr-str.gguf", gguf([kv_arr("glp.names", 8, 1, s("x"))], t))
    fixture("kv-arr-trunc.gguf", gguf([kv_arr("glp.big", 10, 1000, b"\0" * 8)], t))
    fixture("bad-utf8-key.gguf", gguf([kv_str(b"glp.\xff\xfe", "x")], t))
    fixture("bad-utf8-value.gguf", gguf([kv_str("glp.mode", b"proj\xc3ect")], t))
    fixture("bad-utf8-name.gguf", gguf(glp_kvs(), [tensor(b"direction.\xe2\x82", U1)]))
    fixture("huge-string.gguf", b"GGUF" + pack("<IQQ", 3, 0, 1) + pack("<Q", 2 ** 63) + b"abc")
    fixture("huge-dims.gguf", gguf(glp_kvs(), [tensor("direction.1", dims=(2 ** 62, 2 ** 62), raw=b"")]))
    fixture("huge-rank.gguf", b"GGUF" + pack("<IQQ", 3, 1, 0) + s("direction.1") + pack("<I", 2 ** 31))
    fixture("payload-past-end.gguf", gguf(glp_kvs(), [tensor("direction.1", U1, offset=4096)],
                                          data=f32(U1)))
    fixture("count-lies.gguf", gguf(glp_kvs(), t, n_kv=500))


def write_big(path, layers=128, n=16384, k=12):
    """~100 MB rank-k file: disjoint-support directions are orthonormal for free."""
    import array
    rng = random.Random(7)
    tensors, raws = [], []
    for L in range(1, layers + 1):
        for j in range(k):
            a = array.array("f", bytes(4 * n))
            idx = range(j, n, k)
            vals = [rng.gauss(0.0, 1.0) for _ in idx]
            norm = math.sqrt(sum(x * x for x in vals))
            for i, x in zip(idx, vals):
                a[i] = x / norm
            if sys.byteorder != "little":
                a.byteswap()
            tensors.append(tensor(dirname(L, j), dims=(n,), raw=a.tobytes()))
    kvs = glp_kvs(version=2, rank=k, layers=",".join(str(L) for L in range(1, layers + 1)),
                  extra=[kv_str("glp.dir_scales", ",".join(["1"] * k))])
    with open(path, "wb") as f:
        f.write(gguf(with_sha(kvs, tensors), tensors))
    del raws


def main(argv):
    if len(argv) >= 2 and argv[0] == "--big":
        write_big(argv[1])
        return 0
    build_all()
    for name, blob in FIXTURES.items():
        with open(os.path.join(HERE, name), "wb") as f:
            f.write(blob)
    print(f"wrote {len(FIXTURES)} fixtures to {HERE}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
