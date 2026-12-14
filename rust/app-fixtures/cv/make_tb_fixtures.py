#!/usr/bin/env python3
"""Write the tb-*.gguf fixtures: files that drive validate/inspect/export/audit into
uncaught exceptions (full tracebacks) and arbitrary-precision direction indices.

    python3 make_tb_fixtures.py     writes them next to this script

Reuses the encoders of make_fixtures.py; the existing fixtures are not touched.
"""
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
from make_fixtures import (dirname, glp_kvs, gguf, kv_f32, kv_f64, kv_str, kv_u32,  # noqa: E402
                           kv_u64, prov, tensor)

U1, U2 = [0.5, 0.5, 0.5, 0.5], [1.0, 0.0, 0.0, 0.0]
E0, E1, E2 = [1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]
BIG = "9" * 42
HUGE = "7" * 4300
OUT = {}


def two(extra=(), **kw):
    t = [tensor("direction.1", U1), tensor("direction.2", U2)]
    kw.setdefault("version", 2)
    return gguf(glp_kvs(extra=list(extra), **kw), t)


def build():
    OUT["tb-dir-scales-f32.gguf"] = two([kv_f32("glp.dir_scales", 1.0)])
    OUT["tb-layer-scales-u32.gguf"] = two([kv_u32("glp.layer_scales", 3)])
    OUT["tb-dose-int.gguf"] = two([kv_u32("glp.dose_cos", 3)])
    OUT["tb-resid-float.gguf"] = two([kv_str("glp.dose_cos", "1:0.1"),
                                      kv_f64("glp.resid_norm_median", 2.5)])
    OUT["tb-pin-int.gguf"] = gguf(glp_kvs(version=2, provenance=False)
                                  + prov(pin=None)
                                  + [kv_u32("general.base_model.0.version", 7)],
                                  [tensor("direction.1", U1)])
    OUT["tb-rank-inf.gguf"] = two(rank=None, extra=[kv_f32("glp.rank", float("inf"))])
    OUT["tb-rank-nan.gguf"] = two(rank=None, extra=[kv_f32("glp.rank", float("nan"))])
    OUT["tb-spec-str.gguf"] = two(version=None, extra=[kv_str("glp.spec_version", "v2")])
    OUT["tb-spec-inf-hc.gguf"] = two(version=None, hook="hc_fold_pre_engram",
                                     derived="hc_fold_pre_engram",
                                     extra=[kv_f32("glp.spec_version", float("inf"))])
    OUT["tb-rank-u64max.gguf"] = two(rank=None, extra=[kv_u64("glp.rank", 2 ** 64 - 1)])
    OUT["tb-rank-2p62.gguf"] = two(rank=None, extra=[kv_u64("glp.rank", 2 ** 62)])
    OUT["tb-rank-bigstr.gguf"] = two(rank=None, mode="add",
                                     extra=[kv_str("glp.rank", "123456789012345678901234567890")])
    OUT["tb-name-4301.gguf"] = gguf(glp_kvs(version=2),
                                    [tensor("direction." + "1" * 4301, U1)])
    OUT["tb-name-j-4301.gguf"] = gguf(glp_kvs(version=2),
                                      [tensor("direction.1." + "2" * 4301, U1)])
    OUT["tb-dims0-first.gguf"] = gguf(glp_kvs(version=2),
                                      [tensor("direction.1", dims=(), raw=b"\0\0\0\0")])
    OUT["tb-dims0-second.gguf"] = gguf(glp_kvs(version=2),
                                       [tensor("direction.1", U1),
                                        tensor("direction.2", dims=(), raw=b"\0\0\0\0")])
    OUT["tb-layers-u32.gguf"] = two([kv_u32("glp.layer_ids_zero_based", 1)])
    OUT["tb-layers-badint.gguf"] = two([kv_str("glp.layer_ids_zero_based", "1,x")])
    OUT["tb-sha-u32.gguf"] = two([kv_u32("glp.content_sha256", 5)])
    # rank 2 with a direction gap / a huge j: inspect indexes dirs by j
    OUT["tb-dirs-gap.gguf"] = gguf(glp_kvs(version=2, rank=2),
                                   [tensor("direction.1", E0), tensor("direction.1.2", E1)])
    OUT["tb-dirs-bigj.gguf"] = gguf(glp_kvs(version=2, rank=2),
                                    [tensor("direction.1", E0), tensor(f"direction.1.{BIG}", E1)])
    # format_inspect: rank 2 declared, a rank-1 layer (no "dirs"); rank 2, 3 directions
    OUT["tb-rank2-single.gguf"] = gguf(glp_kvs(version=2, rank=2),
                                       [tensor("direction.1", E0), tensor("direction.1.1", E1),
                                        tensor("direction.2", E0)])
    OUT["tb-rank2-three.gguf"] = gguf(glp_kvs(version=2, rank=2),
                                      [tensor("direction.1", E0), tensor("direction.1.1", E1),
                                       tensor("direction.1.2", E2)])
    # audit: the first layer lacks direction 0 (line 1714); a later one does (1716)
    OUT["tb-audit-first-no-d0.gguf"] = gguf(glp_kvs(version=2, rank=2),
                                            [tensor("direction.1.1", E1),
                                             tensor("direction.2", E0), tensor("direction.2.1", E1)])
    w = [1.0] + [0.0] * 63
    OUT["tb-audit-later-no-d0.gguf"] = gguf(glp_kvs(version=2),
                                            [tensor("direction.1", w),
                                             tensor("direction.2.1", w)])
    # arbitrary-precision indices
    OUT["tb-big-index.gguf"] = gguf(
        glp_kvs(version=2, layers=f"1,{BIG}",
                extra=[kv_str("glp.layer_scales", f"{BIG}:0.5"),
                       kv_str("glp.dose_cos", f"1:0.1,{BIG}:0.3")]),
        [tensor("direction.1", U1), tensor(f"direction.{BIG}", U2)])
    OUT["tb-big-index-r2.gguf"] = gguf(
        glp_kvs(version=2, rank=2),
        [tensor(f"direction.{BIG}", E0), tensor(f"direction.{BIG}.1", E1),
         tensor("direction.3", E0), tensor("direction.3.1", E1)])
    OUT["tb-huge-index.gguf"] = gguf(glp_kvs(version=2),
                                     [tensor("direction.2", U1), tensor(f"direction.{HUGE}", U2)])
    OUT["tb-huge-index-spiky.gguf"] = gguf(glp_kvs(version=2),
                                           [tensor(f"direction.{HUGE}", w),
                                            tensor(f"direction.{BIG}", w)])


def main():
    build()
    for name, blob in OUT.items():
        with open(os.path.join(HERE, name), "wb") as f:
            f.write(blob)
    print(f"wrote {len(OUT)} fixtures to {HERE}")


if __name__ == "__main__":
    main()
