"""Fake recipe launcher (x00byte-dual-spark): prints its verb and the GLP env it sees."""
import os
import sys

verb = sys.argv[1]
print(f"[cluster.py] {verb} GLP_FILE={os.environ.get('GLP_FILE')!r} "
      f"GLP_ALPHA={os.environ.get('GLP_ALPHA')!r} NO_DRAFTS={os.environ.get('NO_DRAFTS')!r}")
if verb == "check" and os.environ.get("FAKE_CHECK_FAIL"):
    print("rank 1 unreachable", file=sys.stderr)
    sys.exit(3)
if verb == "up":
    print("TF_DSV41_GLP armed" if os.environ.get("GLP_FILE") else "stock boot")
