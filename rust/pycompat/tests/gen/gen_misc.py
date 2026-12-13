#!/usr/bin/env python3
"""Record CPython 3.14 behavior of float repr/format/round, json, difflib, shlex,
textwrap as JSON fixtures for pycompat's Rust tests. Floats travel as their
IEEE-754 bit patterns (hex) so nothing is lost in transit."""
import difflib
import json
import math
import random
import shlex
import struct
import sys
import textwrap

OUT = sys.argv[1]
random.seed(4321)


def bits(x):
    return struct.pack(">d", x).hex()


def rand_float():
    r = random.random()
    if r < 0.25:
        return struct.unpack(">d", random.getrandbits(64).to_bytes(8, "big"))[0]
    if r < 0.5:
        return random.uniform(-1, 1) * 10 ** random.randint(-30, 30)
    if r < 0.7:
        return round(random.uniform(-1000, 1000), random.randint(0, 6))
    if r < 0.85:
        return float(random.randint(-10 ** 18, 10 ** 18))
    return random.choice([0.0, -0.0, 0.5, 1.5, 2.5, -2.5, 0.125, 0.375, 1e16, 1e15, 9.999999999999999e15, 1e-4, 1e-5,
                          123456789.0, 1e22, 1e300, 5e-324, 2.2250738585072014e-308, 1.7976931348623157e308,
                          float("inf"), float("-inf"), float("nan"), 0.1, 0.2, 0.3, 2.675, 1 / 3, 2 / 3, 100.0, 99.995])


floats = [rand_float() for _ in range(4000)]
repr_cases = [[bits(x), repr(x)] for x in floats]

specs = ["", ".0f", ".1f", ".2f", ".3f", ".6f", ".10f", ".0e", ".2e", ".3E", "e", "g", ".1g", ".2g", ".3g", ".6g", ".10g",
         ".17g", "G", "%", ".1%", ".0%", "10.2f", "<10.2f", "^12.3f", "=+12.2f", "012.2f", "+.3e", " .2f", ",.2f", "_.2f",
         ",", "015,.2f", "z.1f", "z.0f", "#.0f", "#.0e", "#g", "#.3g", ".6", ".1", ".0", "8", ">8", "*^15.4g", "x<12", "012",
         "+", "n", ".3n", "08.3%", "-.2f", "+g", ",g", "_g", ",.0f", "20,.3e", "05", "#", "#.2", ".20f", ".30e"]
format_cases = []
for x in floats[:1200]:
    for s in random.sample(specs, 8):
        format_cases.append([s, bits(x), format(x, s)])
for s in specs:
    for x in [0.0, -0.0, 1.0, -1.5, 1234567.891, 0.000123456, float("inf"), float("nan"), -float("inf"), 1e16, 12345.0, 1e5]:
        format_cases.append([s, bits(x), format(x, s)])

ispecs = ["", "d", "5d", "<5d", "^7d", "+d", " d", ",d", "_d", "08d", "08,d", "04,d", "x", "X", "#x", "#X", "o", "#o", "b",
          "#b", "_b", "_x", "#010x", ".2f", "e", "g", "%", ",.1f", "=+8d", "*>9,d", "c"]
ints = [0, 1, -1, 7, 42, 255, -255, 1000, 999999, 1234567, -1234567, 2 ** 31, -2 ** 63, 2 ** 63 - 1, 65, 10 ** 15] + \
       [random.randint(-10 ** 12, 10 ** 12) for _ in range(200)]
int_cases = []
for i in ints:
    for s in ispecs:
        if s == "c" and not (0 <= i < 0x110000):
            continue
        try:
            int_cases.append([s, i, format(i, s)])
        except (ValueError, OverflowError):
            pass

round_cases = []
for x in floats[:2000]:
    for nd in [0, 1, 2, 3, 5, -1, -2, 10]:
        if math.isfinite(x):
            try:
                round_cases.append([bits(x), nd, bits(round(x, nd))])
            except OverflowError:
                pass
for x, nd in [(2.675, 2), (0.125, 2), (0.375, 2), (2.5, 0), (3.5, 0), (125.0, -1), (135.0, -1), (-0.5, 0), (1e300, -305),
              (0.5, 0), (1.5, 0), (5e-324, 323), (1.2e308, -307)]:
    round_cases.append([bits(x), nd, bits(round(x, nd))])

# json.dumps
def rand_json(depth=0):
    r = random.random()
    if depth > 3 or r < 0.4:
        c = random.random()
        if c < 0.2:
            return random.randint(-10 ** 15, 10 ** 15)
        if c < 0.45:
            x = rand_float()
            return x if math.isfinite(x) else 1.5
        if c < 0.75:
            return "".join(random.choice(['a', 'Z', ' ', '"', '\\', '\n', '\t', '\x01', '\x7f', 'é', '€', '😀', '/', ' ', '\x1f'])
                           for _ in range(random.randint(0, 8)))
        return random.choice([None, True, False])
    if r < 0.7:
        return [rand_json(depth + 1) for _ in range(random.randint(0, 4))]
    return {"k%d%s" % (i, random.choice(["", "é", "\"", "b"])): rand_json(depth + 1) for i in range(random.randint(0, 4))}


dumps_cases = []
for _ in range(600):
    v = rand_json()
    for opts in [(None, True, False, None), (2, True, False, None), (None, False, False, None), (4, False, True, None),
                 (None, True, True, (",", ":")), (0, True, False, None), (1, True, False, (", ", ": "))]:
        indent, ea, sk, sep = opts
        dumps_cases.append({"value": json.dumps(v), "indent": indent, "ensure_ascii": ea, "sort_keys": sk,
                            "separators": sep, "out": json.dumps(v, indent=indent, ensure_ascii=ea, sort_keys=sk, separators=sep)})

loads_inputs = ['{"a": 1, "b": [1.5, -0.0, 1e400, true, null], "c": "x\\u00e9\\ud83d\\ude00"}', '[1,]', '{"a":1,}', '{"a" 1}',
                '"\\x"', '"\\u12"', '"\\u12x4"', '[1 2]', '', ' x', '{1:2}', '﻿[]', '[1]x', '"abc', '-', '01', '[\n1,\n,]',
                '{"a":}', '"a\x01"', '"\\u0041', '1.', '1.e5', '1e', '1e+', '-0', '-0.0', '[-]', 'nul',
                'true false', '{"a":1 "b":2}', '{"a":1,"a":2,"b":3}', '  [ ] ', '{ }', '"\\/\\b\\f\\n\\r\\t\\"\\\\"', '1E5',
                '123456789012345678901', '[1e-400]', '{"x":[{"y":[]}]}', '"unterminated\\', '[', '{', '{"a"', '{"a":',
                '[1,2', '" "', '3.141592653589793', '-12', '1.0e+2', '[ 1 , 2 ]', '{"\\u00e9": 1}', '\t\n 5 \r',
                '"\\u004', '"\\ud83d\\ude00', '"\\ud83d\\ude0', '"\\ud83d\\ude00"', '"\\ud83d\\u', '"\\u00zz"', '"\\ud83d\\uzz00"']
loads_cases = []
for s in loads_inputs:
    try:
        v = json.loads(s)
        loads_cases.append({"in": s, "ok": json.dumps(v)})
    except json.JSONDecodeError as e:
        loads_cases.append({"in": s, "err": str(e)})
for s in ['NaN', '[Infinity, -Infinity, NaN]']:
    loads_cases.append({"in": s, "nonfinite": json.dumps(json.loads(s))})

# difflib
words = ["setup", "serve", "dash", "task", "test", "validate", "inspect", "export", "audit", "bake", "lane", "help"]
diff_cases = []
for w in ["sertup", "serv", "das", "tsk", "tset", "valid", "inpsect", "xport", "adit", "bak", "lan", "hlp", "x", "", "s",
          "sevre", "teset", "zzzz", "setupp", "elp", "a" * 250, "testtest"]:
    for n, cutoff in [(1, 0.6), (3, 0.6), (5, 0.0), (2, 0.8), (12, 0.3)]:
        diff_cases.append({"word": w, "poss": words, "n": n, "cutoff": cutoff,
                           "out": difflib.get_close_matches(w, words, n=n, cutoff=cutoff)})
alpha = "abcde"
for _ in range(400):
    w = "".join(random.choice(alpha) for _ in range(random.randint(0, 12)))
    poss = ["".join(random.choice(alpha) for _ in range(random.randint(0, 12))) for _ in range(random.randint(0, 8))]
    if random.random() < 0.1:
        poss.append("".join(random.choice("ab") for _ in range(random.randint(195, 260))))
        w = "".join(random.choice("ab") for _ in range(random.randint(195, 260)))
    n = random.randint(1, 4)
    cutoff = random.choice([0.0, 0.3, 0.5, 0.6, 0.75])
    diff_cases.append({"word": w, "poss": poss, "n": n, "cutoff": cutoff, "out": difflib.get_close_matches(w, poss, n=n, cutoff=cutoff)})
ratio_cases = []
for _ in range(300):
    a = "".join(random.choice("abc ") for _ in range(random.randint(0, 300)))
    b = "".join(random.choice("abc ") for _ in range(random.randint(0, 300)))
    sm = difflib.SequenceMatcher(None, a, b)
    ratio_cases.append({"a": a, "b": b, "ratio": bits(sm.ratio()), "blocks": [list(m) for m in sm.get_matching_blocks()]})

# shlex
quote_in = ["", "a", "a b", "it's", "x\"y", "$HOME", "a/b-c.d_e:f=g+h@i%j,k", "é", "\n", "-", "*", "~user", "a'b'c", "tab\tx"]
shlex_cases = {"quote": [[s, shlex.quote(s)] for s in quote_in], "join": [[quote_in, shlex.join(quote_in)]], "split": []}
split_in = ["a b c", "  a   b  ", "'a b' c", '"a b" c', 'a"b c"d', "a\\ b", '"a\\"b"', "'a\\'", '"a\\nb"', "'unterminated",
            '"also', "trail\\", "# comment", "a # c\nb", "a#b", "'' \"\"", "x='1 2'", "\\\\", '"\\\\"', "a\tb\nc\rd",
            "é ü", '"$x" \'$y\'', "a'b'\"c\"", ""]
for s in split_in:
    for comments in (False, True):
        try:
            shlex_cases["split"].append({"in": s, "comments": comments, "out": shlex.split(s, comments=comments)})
        except ValueError as e:
            shlex_cases["split"].append({"in": s, "comments": comments, "err": str(e)})

# textwrap
texts = ["The quick brown fox jumps over the lazy dog.", "comma-separated module suffixes; default auto-detects residual writers (o_proj/out_proj/down_proj) per layer",
         "Look, goof-ball -- use the -b option!", "a--b c---d well--known e-mail x-y-z ab-cd-ef 1-2 a-1-b --long-option-name -x",
         "supercalifragilisticexpialidocious-antidisestablishmentarianism-floccinaucinihilipilification",
         "tabs\there\tand\nnewlines\r\nhere", "   leading and trailing   ", "", "Ünïcödé — dashes – “quotes”", "x" * 100,
         "foo---------bar", "--foo bar", "a, -- b", "words-- more", "--", "-- --", "a-b-c-d-e-f-g-h-i-j-k-l-m-n-o-p"]
wrap_cases = []
for t in texts:
    for w in [1, 2, 5, 10, 11, 20, 33, 40, 70]:
        wrap_cases.append({"text": t, "width": w, "out": textwrap.wrap(t, w)})
        wrap_cases.append({"text": t, "width": w, "ii": "  ", "si": "    ",
                           "out": textwrap.wrap(t, w, initial_indent="  ", subsequent_indent="    ") if w > 4 else None})
for _ in range(400):
    t = "".join(random.choice(["a", "b", "-", " ", "--", ",", ".", "é", "1", "_", "\t", "!"]) for _ in range(random.randint(0, 60)))
    w = random.randint(1, 25)
    wrap_cases.append({"text": t, "width": w, "out": textwrap.wrap(t, w)})
wrap_cases = [c for c in wrap_cases if c["out"] is not None]

repr_str = [[s, repr(s)] for s in ["", "a", "it's", 'say "hi"', "both ' and \"", "\n\t\r\\", "\x00\x7f\x80\xa0", "é€😀",
                                   "​ ﻿", "\U000e0001", "퟿"]]

str_fmt = [[sp, v, format(v, sp)] for sp in ["", "6s", "6", "<6", ">6", "^7", "*^7", ".2", "10.3", "s", "-<5"] for v in ["", "ab", "setup", "validate", "é€"]]
json.dump({"str_format": str_fmt, "repr": repr_cases, "format": format_cases, "format_int": int_cases, "round": round_cases,
           "dumps": dumps_cases, "loads": loads_cases, "difflib": diff_cases, "ratio": ratio_cases,
           "shlex": shlex_cases, "wrap": wrap_cases, "str_repr": repr_str},
          open(OUT, "w"), ensure_ascii=True)
print("ok", len(repr_cases), len(format_cases), len(int_cases), len(round_cases), len(dumps_cases), len(diff_cases), len(wrap_cases))
