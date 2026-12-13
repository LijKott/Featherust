#!/bin/sh
# Fake up.sh (ringside-glm53): boots stock when FAKE_BOOT=stock.
echo "[up.sh] $*"
if [ "$FAKE_BOOT" = "stock" ]; then echo "rank0: serving stock profile" >&2; else echo "rank0: weightless GLP steering active" >&2; fi
