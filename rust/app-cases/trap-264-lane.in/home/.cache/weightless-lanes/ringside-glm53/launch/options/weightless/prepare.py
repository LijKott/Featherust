"""Fake prepare.py (ringside-glm53): writes the receipt into --out."""
import json
import os
import sys

out = sys.argv[sys.argv.index("--out") + 1]
os.makedirs(out, exist_ok=True)
with open(os.path.join(out, "receipt.json"), "w") as f:
    json.dump({"revision": "ef85b016", "sha256": "0ccce6b7", "alpha": 2.0}, f)
print(f"[prepare] wrote {out}/receipt.json")
