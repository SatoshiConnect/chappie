# Phase 0/1 implementation progress

## Implemented
- Rust local control host for macOS, Linux and Windows: fail-closed policy, journals, durable broker, single-instance lock, approval dialog, launch, verification probes and experience memory.
- Rust is the only runtime. The former Python reference host and Python tests were removed.
- SQLite task journal with versioned transitions and request-id idempotency.
- Recovery from SQLite on process restart.
- Fail-closed startup reconciliation: stale RUNNING/VERIFYING tasks become FAILED; pending broker proposals are cancelled.
- Single-use local approval dialog bound to task ID and request fingerprint.
- Independent post-launch verification by process probe; COMPLETED only after a verified launch.
- Durable, transactional proposal ledger with single-use nonces and expiry.
- Local agent execution path uses the durable ledger: approval decision, expiry and lifecycle history apply to real launches.
- Single-instance lock for the local agent: one process holds `<db>.lock` for the full session; a second process is rejected.
- Mission 1 command path: simple English and Thai open commands map to allowlisted requests. Real results are saved as experiences with factual lessons.
- Cross-platform approval dialog: macOS `osascript`, Linux `zenity`, Windows PowerShell `MessageBox`.
- Cross-platform launch and verification: `open -a`/`pgrep` on macOS, `xdg-open`/app program/`pgrep` on Linux, app program/`rundll32`/`tasklist` on Windows.
- Per-action verification probes wired into the local agent: `read_file` (file is readable UTF-8), `list_directory` (directory is listable), `write_file` (file content matches the approved content), `open_app` (process probe). `open_url` and `run_command` have no read-only probe and stay `VERIFICATION_UNAVAILABLE`.
- GitHub Actions test workflow: Rust host tests on Linux, macOS and Windows, plus toolchain discovery on Linux.
- Rust toolchain discovery binary `toolchain_check` replaces the former Python `check.py`. `run-smoke.sh`, `run-rattle-gate.sh` and CI call it.
- Experimental Freefall bridge (`freefall_bridge` binary): dry-run-only CLI adapter that forwards `freefall run --dry-run --text TASK`. No live desktop actions and no CHAPPIE journal/approval integration.

## Verified upstream (2026-12-22)
- Official Rattle upstream: https://github.com/anthropics/rattle at pinned commit `3237c1496bb7566637d2bacf51c67d8c984d4e56`, Apache-2.0.
- Target is x86-64 Linux with AVX2 only. Bootstrap needs 32 GiB memory and 4 to 6 hours. macOS ARM64 is not supported.
- See `toolchain/UPSTREAM.md` and `toolchain/upstream.json`.

## Not implemented / not verified
- Real Safari launch and native dialog test on a MacBook.
- Real approval dialog, launch and verification on macOS, Linux and Windows desktops. Rust tests ran on a Linux VM with injected runners only.
- LLM reasoning, planning, tool selection, browser control beyond opening an HTTPS URL, file and terminal control, skill library, nanobot, LibreChat and Ollama integration.
- Freefall live desktop control, pinned upstream CLI validation, and Freefall integration with the CHAPPIE approval broker, journal and result verification.
- Mission 2 action schemas are defined and validated only (read_file, list_directory, write_file, run_command); their execution is not implemented. Their verification probes exist and are unit-tested with injected executors, not yet run with real execution.
- Rattle compiler build, Rattle source compilation, or formal verification. Official Rattle still targets x86-64 Linux only and cannot start processes.
- Rattle language implementation of the policy (draft `rattle/src/main.rt` only; crate manifest and test functions added, not compiled).
- Cross-process concurrency and multi-host transaction semantics.
- Runtime permission enforcement, tool execution, Ollama, cloud models, robot control.
- Security audit and production readiness.

## Next gates
1. Provision an x86-64 Linux host with at least 32 GiB memory and 10 GB free disk.
2. Build the compiler from the pinned commit and record its SHA and version.
3. Compile and prove a minimal Rattle transition function; fix `rattle/src/main.rt` against the pinned compiler.
4. Differential-test the Rattle implementation against the Rust host vectors.
