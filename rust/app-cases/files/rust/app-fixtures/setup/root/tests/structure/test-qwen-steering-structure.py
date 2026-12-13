#!/usr/bin/env python3
"""Stand-in structure test (setup fixture): prints PASS/FAIL/SKIP rows and
exits with $FAKE_STRUCT_RC (default 0)."""
import os
import sys
print("structure check (stand-in)")
print("  [PASS] anchors match")
if os.environ.get("FAKE_STRUCT_RC", "0") not in ("0",):
    print("  [FAIL] per-layer assignment outside the loop")
print("  [SKIP] reference sources missing", file=sys.stderr)
sys.exit(int(os.environ.get("FAKE_STRUCT_RC", "0")))
