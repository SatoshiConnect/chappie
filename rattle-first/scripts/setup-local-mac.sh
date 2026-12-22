#!/bin/sh
# CHAPPIE macOS local demo setup: no sudo, no pip, no network, no background service.
set -eu
if [ "$(uname -s)" != "Darwin" ]; then
  echo "ERROR: macOS required" >&2
  exit 2
fi
BASE_DIR=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
cd "$BASE_DIR"
command -v python3 >/dev/null 2>&1 || { echo "ERROR: python3 required" >&2; exit 2; }
python3 host/doctor.py
python3 -m unittest discover -s tests -v
echo
echo "No software installed, no permissions changed."
echo "To run Mission 1 with interactive approval, run:"
echo "python3 host/mission1.py 'open Safari'"
