#!/usr/bin/env python3
"""Replay every case against the build. The cases were recorded on Linux. On macOS
these may differ, and only these: four hold Linux's errno/getaddrinfo text
(ECONNREFUSED 111, EAI_NONAME -2), which Python on macOS words differently, and two
read a fixture whose file names are not valid UTF-8, which macOS cannot create."""
import json, subprocess, sys

MACOS_OS_TEXT = {"task-tb-nonutf8-slug-strict-stdout", "task-nonutf8-slug-c-locale",
                 "dash-once-dns-failure", "dash-once-no-proxy-star", "dash-once-refused",
                 "dash-env-http-proxy-empty"}
out = subprocess.run(["rust-anything", "app", "replay", ".", "--build",
                      "rust/app/target/release/weightless", "--json"],
                     capture_output=True, text=True)
rep = json.loads(out.stdout)
failed = {(f.get("case") or f.get("name") or f.get("id")) if isinstance(f, dict) else f for f in rep["failures"]}
if None in failed:
    print(json.dumps(rep["failures"][:2])[:2000])
allowed = MACOS_OS_TEXT if sys.platform == "darwin" else set()
print(f"{rep['passed']}/{rep['total']} passed; fallback {rep['fallback']['rate']}")
bad = sorted(failed - allowed)
for n in sorted(failed & allowed):
    print(f"allowed on {sys.platform}: {n}")
for n in bad:
    print(f"FAILED: {n}")
sys.exit(1 if bad or rep["fallback"]["cases"] else 0)
