#!/usr/bin/env bash
# CHAPPIE Rattle gate: host checks, pinned compiler build, crate compile,
# and saved evidence. Run on an x86-64 Linux host with 32 GiB RAM or more.
#
# Usage:
#   bash toolchain/run-rattle-gate.sh --check-only   # host checks only
#   bash toolchain/run-rattle-gate.sh                # full gate
#
# Environment:
#   RATTLE_UPSTREAM_DIR  checkout path (default: ~/.cache/chappie-rattle/rattle-upstream)
#   RATTLE_BIN           existing verified compiler path; skips clone/bootstrap
#   RATTLE_RESULTS_DIR   results base (default: rattle-first/rattle/results)
#   GATE_KEEP_WORKSPACE  set to 1 to keep the temporary Bazel build folder
#
# This script never commits or pushes. It saves logs and prints the path.

set -uo pipefail

SCRIPT_DIR=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
ROOT=$(cd "$SCRIPT_DIR/.." && pwd)
PIN_FILE="$SCRIPT_DIR/upstream.json"
RATTLE_SOURCE="$ROOT/rattle"
CHECK_ONLY=0

for arg in "$@"; do
  case "$arg" in
    --check-only) CHECK_ONLY=1 ;;
    -h|--help)
      sed -n '2,20p' "$0"
      exit 0
      ;;
    *)
      printf 'Unknown argument: %s\n' "$arg" >&2
      exit 64
      ;;
  esac
done

UPSTREAM_DIR="${RATTLE_UPSTREAM_DIR:-$HOME/.cache/chappie-rattle/rattle-upstream}"
RESULTS_BASE="${RATTLE_RESULTS_DIR:-$RATTLE_SOURCE/results}"
RUN_ID=$(date -u +%Y%m%dT%H%M%SZ)
RUN_DIR="$RESULTS_BASE/$RUN_ID"
mkdir -p "$RUN_DIR" || { echo "Cannot create results dir: $RUN_DIR" >&2; exit 2; }
mkdir -p "$(dirname "$UPSTREAM_DIR")" 2>/dev/null || true

COMMANDS_TSV="$RUN_DIR/commands.tsv"
PREFLIGHT_TXT="$RUN_DIR/preflight.txt"
NOTES_TXT="$RUN_DIR/notes.txt"
SUMMARY_MD="$RUN_DIR/summary.md"
printf 'step\tstarted_utc\tended_utc\tcwd\texit_code\tcommand\n' > "$COMMANDS_TSV"
: > "$PREFLIGHT_TXT"
: > "$NOTES_TXT"
STEP=0
STATUS="RUNNING"
SUMMARY_WRITTEN=0
BUILD_WS=""
UPSTREAM_HEAD="unknown"
RATTLE_BIN_USED="none"
RATTLE_SHA="not-recorded"
SUMMARY_WRITTEN=0

utc_now() { date -u +%Y-%m-%dT%H:%M:%SZ; }

note() {
  printf '%s %s\n' "$(utc_now)" "$*" >> "$NOTES_TXT"
  printf '[gate] %s\n' "$*"
}

write_versions() {
  local out="$RUN_DIR/versions.txt"
  {
    printf 'run_id: %s\n' "$RUN_ID"
    printf 'finished_utc: %s\n' "$(utc_now)"
    printf 'host: %s\n' "$(uname -srm 2>/dev/null || echo unknown)"
    printf 'cpu_count: %s\n' "$(nproc 2>/dev/null || echo unknown)"
    printf 'chappie_commit: %s\n' "$(git -C "$ROOT/.." rev-parse HEAD 2>/dev/null || echo unknown)"
    printf 'upstream_dir: %s\n' "$UPSTREAM_DIR"
    printf 'upstream_head: %s\n' "$UPSTREAM_HEAD"
    printf 'rattle_bin: %s\n' "$RATTLE_BIN_USED"
    printf 'rattle_sha256: %s\n' "$RATTLE_SHA"
    printf 'gcc: '; gcc --version 2>/dev/null | head -1 || echo missing
    printf 'bazel: '; bazel --version 2>/dev/null | head -1 || echo missing
    printf 'rustc: '; rustc --version 2>/dev/null | head -1 || echo missing
    printf 'cargo: '; cargo --version 2>/dev/null | head -1 || echo missing
    printf 'python3: '; python3 --version 2>&1 || echo missing
    printf 'bash: %s\n' "${BASH_VERSION:-unknown}"
  } > "$out" 2>&1
}

write_summary() {
  if [ "$SUMMARY_WRITTEN" = "1" ]; then
    return
  fi
  SUMMARY_WRITTEN=1
  {
    printf '# Rattle gate result\n\n'
    printf -- '- Status: **%s**\n' "$STATUS"
    printf -- '- Run ID: `%s`\n' "$RUN_ID"
    printf -- '- Finished: `%s`\n' "$(utc_now)"
    printf -- '- Host: `%s`\n' "$(uname -srm 2>/dev/null || echo unknown)"
    printf -- '- Upstream: `%s`\n' "${UPSTREAM_REPO:-unknown}"
    printf -- '- Pinned commit: `%s`\n' "${PINNED_COMMIT:-unknown}"
    printf -- '- Upstream HEAD checked out: `%s`\n' "$UPSTREAM_HEAD"
    printf -- '- Rattle binary: `%s`\n' "$RATTLE_BIN_USED"
    printf -- '- Rattle binary SHA-256: `%s`\n' "$RATTLE_SHA"
    printf '\n## Host checks\n\n'
    printf '| Check | OK | Detail |\n|---|---|---|\n'
    while IFS='|' read -r name ok detail; do
      [ -n "${name:-}" ] || continue
      printf '| %s | %s | %s |\n' "$name" "$ok" "$detail"
    done < "$PREFLIGHT_TXT"
    printf '\n## Commands and results\n\n'
    printf '| Step | Started (UTC) | Ended (UTC) | Exit | Command |\n|---|---|---|---|---|\n'
    tail -n +2 "$COMMANDS_TSV" | while IFS=$'\t' read -r step started ended cwd rc command; do
      [ -n "${step:-}" ] || continue
      printf '| %s | %s | %s | %s | `%s` |\n' "$step" "$started" "$ended" "$rc" "$command"
    done
    printf '\nWorking directory and full stdout/stderr are saved beside this file.\n'
    printf 'Example: `%s.stdout` and `%s.stderr`.\n' "01-step-name" "01-step-name"
    printf '\n## Notes\n\n'
    if [ -s "$NOTES_TXT" ]; then
      while IFS= read -r line; do printf -- '- %s\n' "$line"; done < "$NOTES_TXT"
    else
      printf -- '- None\n'
    fi
    printf '\n## Files in this run\n\n'
    printf -- '- `commands.tsv`, `preflight.txt`, `notes.txt`, `versions.txt`\n'
    printf -- '- Per-step `<step>.stdout`, `<step>.stderr`, `<step>.exit`\n'
    printf -- '- `main.rt` snapshot when the crate compile step runs\n'
  } > "$SUMMARY_MD"
  printf '%s\n' "$RUN_DIR" > "$RESULTS_BASE/LATEST"
}

finish() {
  local code="$1"
  write_versions
  write_summary
  printf '[gate] STATUS=%s\n' "$STATUS"
  printf '[gate] Results: %s\n' "$RUN_DIR"
  printf '[gate] Summary: %s\n' "$SUMMARY_MD"
  exit "$code"
}

add_check() {
  local name="$1" ok="$2" detail="$3"
  detail=${detail//|/\/}
  printf '%s|%s|%s\n' "$name" "$ok" "$detail" >> "$PREFLIGHT_TXT"
  if [ "$ok" != "yes" ]; then
    BLOCKED_REASONS+=("$name: $detail")
  fi
}

run_step() {
  local name="$1" cwd="$2"
  shift 2
  STEP=$((STEP + 1))
  local prefix
  prefix=$(printf '%02d-%s' "$STEP" "$name")
  local started ended rc cmdstr
  started=$(utc_now)
  cmdstr=$(printf '%q ' "$@")
  cmdstr=${cmdstr% }
  printf '\n[gate] STEP %s: (cd %s && %s)\n' "$prefix" "$cwd" "$cmdstr"
  ( cd "$cwd" && "$@" ) >"$RUN_DIR/$prefix.stdout" 2>"$RUN_DIR/$prefix.stderr"
  rc=$?
  ended=$(utc_now)
  printf '%s\n' "$rc" > "$RUN_DIR/$prefix.exit"
  printf '%s\t%s\t%s\t%s\t%s\t%s\n' "$prefix" "$started" "$ended" "$cwd" "$rc" "$cmdstr" >> "$COMMANDS_TSV"
  printf '[gate] EXIT %s (%s)\n' "$rc" "$prefix"
  return "$rc"
}

read_pin() {
  python3 - "$PIN_FILE" <<'PY' 2>/dev/null
import json, sys
try:
    pin = json.load(open(sys.argv[1], encoding="utf-8"))
    print(pin["repository"])
    print(pin["pinned_commit"])
    print(pin["license"])
except Exception:
    sys.exit(1)
PY
}

# ---------- Host preflight ----------
BLOCKED_REASONS=()
SYSTEM=$(uname -s 2>/dev/null || echo unknown)
MACHINE=$(uname -m 2>/dev/null || echo unknown)
add_check "platform_linux" "$([ "$SYSTEM" = "Linux" ] && echo yes || echo no)" "$SYSTEM"
add_check "architecture_x86_64" "$([ "$MACHINE" = "x86_64" ] && echo yes || echo no)" "$MACHINE"
if grep -qw avx2 /proc/cpuinfo 2>/dev/null; then
  add_check "cpu_avx2" "yes" "avx2 flag present"
else
  add_check "cpu_avx2" "no" "avx2 flag missing"
fi

MEM_KB=$(awk '/^MemTotal:/ {print $2}' /proc/meminfo 2>/dev/null || echo 0)
MEM_KB=${MEM_KB:-0}
MEM_GIB=$(awk -v k="$MEM_KB" 'BEGIN {printf "%.1f", k/1048576}')
if [ "$MEM_KB" -ge 33554432 ]; then
  add_check "memory_32gib" "yes" "${MEM_GIB} GiB total (need 32)"
else
  add_check "memory_32gib" "no" "${MEM_GIB} GiB total (need 32)"
fi

DISK_CHECK_PATH="$ROOT"
if [ -d "$(dirname "$UPSTREAM_DIR")" ]; then
  DISK_CHECK_PATH=$(dirname "$UPSTREAM_DIR")
fi
DISK_KB=$(df -Pk "$DISK_CHECK_PATH" 2>/dev/null | awk 'NR==2 {print $4}' || echo 0)
DISK_KB=${DISK_KB:-0}
DISK_GIB=$(awk -v k="$DISK_KB" 'BEGIN {printf "%.1f", k/1048576}')
if [ "$DISK_KB" -ge 10485760 ]; then
  add_check "disk_10gb" "yes" "${DISK_GIB} GiB free at ${DISK_CHECK_PATH}"
else
  add_check "disk_10gb" "no" "${DISK_GIB} GiB free at ${DISK_CHECK_PATH} (need 10)"
fi

if [ "${BASH_VERSINFO[0]:-0}" -gt 4 ] || { [ "${BASH_VERSINFO[0]:-0}" -eq 4 ] && [ "${BASH_VERSINFO[1]:-0}" -ge 4 ]; }; then
  add_check "bash_4_4" "yes" "${BASH_VERSION:-unknown}"
else
  add_check "bash_4_4" "no" "${BASH_VERSION:-unknown}"
fi

for tool in gcc git python3 bazel rustup cargo sha256sum; do
  if command -v "$tool" >/dev/null 2>&1; then
    add_check "tool_${tool}" "yes" "$(command -v "$tool")"
  else
    add_check "tool_${tool}" "no" "missing"
  fi
done

UPSTREAM_REPO="unknown"
PINNED_COMMIT="unknown"
PIN_LICENSE="unknown"
if [ ! -f "$PIN_FILE" ]; then
  add_check "upstream_pin" "no" "missing $PIN_FILE"
elif PIN_OUT=$(read_pin); then
  UPSTREAM_REPO=$(printf '%s\n' "$PIN_OUT" | sed -n '1p')
  PINNED_COMMIT=$(printf '%s\n' "$PIN_OUT" | sed -n '2p')
  PIN_LICENSE=$(printf '%s\n' "$PIN_OUT" | sed -n '3p')
  if printf '%s' "$PINNED_COMMIT" | grep -Eq '^[0-9a-f]{40}$' && [ -n "$UPSTREAM_REPO" ]; then
    add_check "upstream_pin" "yes" "${UPSTREAM_REPO} @ ${PINNED_COMMIT} (${PIN_LICENSE})"
  else
    add_check "upstream_pin" "no" "invalid repository or commit in $PIN_FILE"
  fi
else
  add_check "upstream_pin" "no" "cannot parse $PIN_FILE (python3 required)"
fi

if [ "${#BLOCKED_REASONS[@]}" -gt 0 ]; then
  STATUS="BLOCKED"
  for reason in "${BLOCKED_REASONS[@]}"; do note "blocked: $reason"; done
  finish 2
fi

if [ "$CHECK_ONLY" = "1" ]; then
  STATUS="CHECK_ONLY_OK"
  note "host checks passed; compile steps skipped (--check-only)"
  finish 0
fi

# ---------- Acquire pinned source and build compiler ----------
RATTLE=""
if [ -d "$UPSTREAM_DIR" ]; then
  if [ ! -d "$UPSTREAM_DIR/.git" ]; then
    STATUS="FAIL"
    note "$UPSTREAM_DIR exists but is not a git checkout"
    finish 1
  fi
else
  if ! run_step "clone-upstream" "$(dirname "$UPSTREAM_DIR")" git clone "$UPSTREAM_REPO" "$UPSTREAM_DIR"; then
    STATUS="FAIL"
    finish 1
  fi
fi

if ! run_step "checkout-pin" "$UPSTREAM_DIR" git checkout --detach "$PINNED_COMMIT"; then
  STATUS="FAIL"
  finish 1
fi

run_step "verify-commit" "$UPSTREAM_DIR" git rev-parse HEAD || true
UPSTREAM_HEAD=$(git -C "$UPSTREAM_DIR" rev-parse HEAD 2>/dev/null || echo unknown)
if [ "$UPSTREAM_HEAD" != "$PINNED_COMMIT" ]; then
  STATUS="FAIL"
  note "upstream HEAD $UPSTREAM_HEAD does not match pinned commit $PINNED_COMMIT"
  finish 1
fi
if [ -n "$(git -C "$UPSTREAM_DIR" status --porcelain 2>/dev/null)" ]; then
  STATUS="FAIL"
  note "upstream checkout has local changes; refusing to build"
  finish 1
fi

if [ -n "${RATTLE_BIN:-}" ]; then
  if [ ! -x "$RATTLE_BIN" ]; then
    STATUS="FAIL"
    note "RATTLE_BIN is set but not executable: $RATTLE_BIN"
    finish 1
  fi
  RATTLE="$RATTLE_BIN"
  note "using provided RATTLE_BIN=$RATTLE_BIN (rustup and bootstrap skipped; pinned source still used for Bazel rules)"
else
  if ! run_step "rustup-add-target" "$UPSTREAM_DIR/antt" rustup target add x86_64-unknown-linux-musl; then
    STATUS="FAIL"
    finish 1
  fi
  if ! run_step "bootstrap-compiler" "$UPSTREAM_DIR/rattle" ./bootstrap.sh; then
    STATUS="FAIL"
    finish 1
  fi
  RATTLE="$UPSTREAM_DIR/rattle/build/rattle"
fi

if [ ! -d "$UPSTREAM_DIR/rattle" ]; then
  STATUS="FAIL"
  note "pinned checkout has no rattle folder: $UPSTREAM_DIR/rattle"
  finish 1
fi
if [ ! -x "$RATTLE" ]; then
  STATUS="FAIL"
  note "Rattle compiler not found or not executable: $RATTLE"
  finish 1
fi
RATTLE_BIN_USED="$RATTLE"
RATTLE_SHA=$(sha256sum "$RATTLE" 2>/dev/null | awk '{print $1}' || echo not-recorded)
note "Rattle compiler SHA-256: $RATTLE_SHA"

# ---------- Compile the CHAPPIE Rattle crate ----------
BUILD_WS=$(mktemp -d "${TMPDIR:-/tmp}/chappie-rattle-crate.XXXXXX") || {
  STATUS="FAIL"
  note "cannot create temporary build workspace"
  finish 1
}
cp -R "$RATTLE_SOURCE/src" "$BUILD_WS/src"
cp "$RATTLE_SOURCE/BUILD.bazel" "$BUILD_WS/BUILD.bazel"
cp "$RATTLE_SOURCE/.bazelversion" "$BUILD_WS/.bazelversion"
cp "$RATTLE_SOURCE/src/main.rt" "$RUN_DIR/main.rt"
RATTLE_MODULE_DIR=$(cd "$UPSTREAM_DIR/rattle" && pwd)
cat > "$BUILD_WS/MODULE.bazel" <<EOF
bazel_dep(name = "rattle")
local_path_override(
    module_name = "rattle",
    path = "$RATTLE_MODULE_DIR",
)
EOF
note "temporary Bazel workspace: $BUILD_WS"
note "main.rt snapshot SHA-256: $(sha256sum "$RUN_DIR/main.rt" | awk '{print $1}')"

if ! run_step "compile-crate" "$BUILD_WS" bazel build //:chappie_policy; then
  STATUS="FAIL"
  [ "${GATE_KEEP_WORKSPACE:-0}" = "1" ] || rm -rf "$BUILD_WS"
  finish 1
fi

BIN_PATH="$BUILD_WS/bazel-bin/chappie_policy"
if [ -x "$BIN_PATH" ]; then
  if ! run_step "run-binary" "$BUILD_WS" "$BIN_PATH"; then
    STATUS="FAIL"
    [ "${GATE_KEEP_WORKSPACE:-0}" = "1" ] || rm -rf "$BUILD_WS"
    finish 1
  fi
else
  note "compiled, but no executable found at $BIN_PATH; run step skipped"
fi

[ "${GATE_KEEP_WORKSPACE:-0}" = "1" ] || rm -rf "$BUILD_WS"
STATUS="PASS"
finish 0
