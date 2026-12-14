#!/usr/bin/env python3
"""Record what CPython's urllib does for every scenario in scenarios.json.

Usage: python3 rust/pycompat/tests/gen/gen.py
Writes rust/pycompat/tests/fixtures/urllib.json, which rust/pycompat/tests/urllib_stub.rs
replays against the same stub (implemented again in Rust) and the Rust urllib.

Each scenario runs in a fresh interpreter (urllib reads the proxy environment once per
process): `urlopen(url, timeout=t).read()`, or for "data" a POST of that body with
`headers={"Content-Type": "application/json"}` (what dash.py and setup.py send). The
recorded result is the body (latin-1 text) or the exception's class, str() and repr(),
plus every request the stub received. The OpenSSL version CPython used is stored too
(see `openssl_dependent` in make_scenarios.py). Port numbers are stored as {PORT}-style holes.
"""
import json
import os
import subprocess
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import stub as stubmod  # noqa: E402

RUNNER = r'''
import json, sys, urllib.request
spec = json.loads(sys.argv[1])
try:
    if spec.get("data") is not None:
        req = urllib.request.Request(spec["url"], data=spec["data"].encode(),
                                     headers={"Content-Type": "application/json"})
    else:
        req = spec["url"]
    with urllib.request.urlopen(req, timeout=spec.get("timeout", 2.0)) as r:
        body = r.read()
    out = {"ok": body.decode("latin-1")}
except BaseException as e:
    t = type(e)
    mod = t.__module__
    name = t.__qualname__ if mod == "builtins" else mod + "." + t.__qualname__
    out = {"class": name, "str": str(e), "repr": repr(e)}
sys.stdout.write(json.dumps(out))
'''


def main():
    with open(os.path.join(HERE, "scenarios.json")) as f:
        spec = json.load(f)
    stub = stubmod.start(spec["routes"])
    ports = stub.ports

    def hole(text):
        # longest numbers first so no port is a prefix of another's replacement
        for k, v in sorted(ports.items(), key=lambda kv: -len(str(kv[1]))):
            text = text.replace(str(v), "{" + k + "}")
        return text

    base_env = {"PATH": os.environ.get("PATH", "/usr/bin:/bin"), "LANG": "C.UTF-8",
                "HOME": os.environ.get("HOME", "/tmp")}
    out = []
    for sc in spec["scenarios"]:
        env = dict(base_env)
        for k, v in sc.get("env", {}).items():
            env[k] = stub.fill(v).replace("{CERTS}", os.path.join(HERE, "certs"))
        run = {"url": stub.fill(sc["url"]), "data": sc.get("data"),
               "timeout": sc.get("timeout", 2.0)}
        with stub.lock:
            stub.log.clear()
        p = subprocess.run([sys.executable, "-I", "-c", RUNNER, json.dumps(run)],
                           env=env, capture_output=True, text=True)
        time.sleep(0.05)
        with stub.lock:
            log = list(stub.log)
        try:
            res = json.loads(p.stdout)
        except ValueError:
            raise SystemExit(f"{sc['name']}: runner failed: {p.stderr}")
        res = {k: hole(v) for k, v in res.items()}
        # nolog: the stub saw a TLS ClientHello (random bytes), not an HTTP request
        reqs = [] if sc.get("nolog") else [hole(r) for r in log]
        out.append({"name": sc["name"], "result": res, "requests": reqs})
        print(sc["name"], json.dumps(res)[:160])
    dest = os.path.join(HERE, "..", "fixtures", "urllib.json")
    os.makedirs(os.path.dirname(dest), exist_ok=True)
    import ssl
    doc = {"python": sys.version.split()[0],
           "openssl": ssl.OPENSSL_VERSION,
           "openssl_major_minor": "%d.%d" % ssl.OPENSSL_VERSION_INFO[:2],
           "scenarios": out}
    with open(dest, "w") as f:
        json.dump(doc, f, indent=1, ensure_ascii=True)
        f.write("\n")


if __name__ == "__main__":
    main()
