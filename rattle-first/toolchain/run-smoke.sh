#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
cargo run --quiet --manifest-path rust/Cargo.toml --bin toolchain_check -- toolchain/upstream.json
if [[ "$(uname -s)" != Linux || "$(uname -m)" != x86_64 ]]; then
  echo "Unsupported official target: requires Linux x86_64." >&2
  exit 2
fi
if [[ -z "${RATTLE_BIN:-}" || ! -x "${RATTLE_BIN}" ]]; then
  echo "Set RATTLE_BIN to a verified executable built from official source." >&2
  exit 3
fi
echo "Compiler found. Consult pinned upstream docs for its invocation and Bazel rules."
echo "No proof or build has been claimed by this smoke check."
