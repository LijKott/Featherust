#!/usr/bin/env python3
"""Records CPython's float(str) on edge inputs into tests/data/float.json:
[[text, repr-or-null], ...]. Run: python3 tests/gen/gen_float.py > tests/data/float.json"""
import json, random

base = ["1", "1.5", ".5", "5.", "-1", "+1", "1e5", "1E-5", "1e+5", "1.e5", ".e5", "e5", "1e",
        "1e+", "inf", "-inf", "+inf", "Infinity", "-INFINITY", "iNf", "infinit", "nan", "-nan",
        "+NaN", "nan1", "in_f", "1_0", "1__0", "_1", "1_", "1_.5", "1._5", "1.5_5", "1e1_0",
        "1_e10", "1e_10", "0x10", "0b1", "1j", "", " ", "  1  ", "\t1\n", "\x0b1\x0c", "\x1c1\x1f",
        " 1 ", "　-2.5　", "١٢٣", "١_٢", "-١.٥", "１２", "1١", "²", "½",
        "1e999", "-1e999", "1e-999", "123456789012345678901234567890", "0.1", "00012", "-0",
        "+-1", "--1", "1 2", "1.2.3", "\x00", "1\x00", "é", "1e5.5", "  nan ", "_", "1_000_000.25",
        "9" * 400, "0." + "0" * 330 + "1", "1e308", "1.7976931348623159e308", "4.9e-324",
        "2.4703282292062328e-324", "١e٢", "1e١", "  3  ", "\x85" + "4", "nan_", "inf_inity"]
random.seed(7)
alpha = "0123456789._eE+-ni f١ "
for _ in range(4000):
    base.append("".join(random.choice(alpha) for _ in range(random.randint(1, 8))))
out = []
for s in dict.fromkeys(base):
    try:
        out.append([s, repr(float(s))])
    except ValueError:
        out.append([s, None])
print(json.dumps(out, ensure_ascii=False))
