#!/bin/sh
# CHAPPIE Rust-first local verification. No automatic desktop actions.
set -eu
ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
if ! command -v cargo >/dev/null 2>&1; then
  printf '%s\n' "ERROR: Rust/Cargo is not installed." >&2
  exit 127
fi
printf '%s\n' "Checking Rust host tests..."
cargo test --manifest-path "$ROOT/rust/Cargo.toml"
printf '%s\n' "Checking Python reference tests..."
if command -v python3 >/dev/null 2>&1; then
  (cd "$ROOT" && python3 -m unittest discover -s tests -v)
else
  printf '%s\n' "SKIP: python3 unavailable; parity tests not run." >&2
fi
printf '%s\n' "Verification completed. Desktop approval and launch require a separate manual test."
