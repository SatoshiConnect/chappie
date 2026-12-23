#!/bin/sh
# CHAPPIE macOS local demo setup: no sudo, no pip, no network, no background service.
set -eu
if [ "$(uname -s)" != "Darwin" ]; then
  echo "ERROR: macOS required" >&2
  exit 2
fi
BASE_DIR=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
cd "$BASE_DIR"
command -v cargo >/dev/null 2>&1 || { echo "ERROR: Rust toolchain (cargo) required" >&2; exit 2; }
cargo build --release --manifest-path rust/Cargo.toml
./rust/target/release/doctor
cargo test --manifest-path rust/Cargo.toml
echo
echo "No software installed, no permissions changed."
echo "To run Mission 1 with interactive approval, run:"
echo "./rust/target/release/mission1 'open Safari'"
