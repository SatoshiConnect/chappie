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
- Mission 2 real execution through the approval broker and default probes: `read_file` returns UTF-8 content (max 1 MiB), `list_directory` returns sorted names (max 1000 entries), `write_file` writes the approved bytes, and `run_command` runs only allowlisted argv without a shell (15-second timeout, stdout capped at 64 KiB). Paths are re-checked against the file roots at execution time. Results include an `output` object or string when execution succeeds. The legacy `execute_with` helper still fails closed for Mission 2 actions.
- GitHub Actions test workflow: Rust host tests on Linux, macOS and Windows.
- Experimental Freefall bridge (`freefall_bridge` binary): dry-run-only CLI adapter that forwards `freefall run --dry-run --text TASK`. No live desktop actions and no CHAPPIE journal/approval integration.
- Risk tiers for every allowlisted action: `LOW` (`open_app`, `open_url`), `MEDIUM` (`read_file`, `list_directory`), `HIGH` (`write_file`, `run_command`). The tier is shown in the approval dialog and in tool gateway proposals. All actions still require explicit interactive user approval.
- Independent Emergency Stop (`emergency_stop` binary and `emergency_stop.rs`): persisted in the local SQLite file, engaged or released only by a separate local command, never by a request field. When engaged, new requests fail closed with `EMERGENCY_STOP_ACTIVE` before prompt or execution, pending proposals are cancelled, and stale RUNNING/VERIFYING tasks fail. The flag survives restart until explicit release.

## Not implemented / not verified
- Real Safari launch and native dialog test on a MacBook.
- Real approval dialog, launch and verification on macOS, Linux and Windows desktops. Rust tests ran on a Linux VM with injected runners only.
- LLM reasoning, planning, tool selection, browser control beyond opening an HTTPS URL, file and terminal control, skill library, nanobot, LibreChat and Ollama integration.
- Freefall live desktop control, pinned upstream CLI validation, and Freefall integration with the CHAPPIE approval broker, journal and result verification.
- Mission 2 real execution is unit-tested on a Linux VM with temp files and the `whoami` command. It has not been run on real macOS or Windows desktops, and has not been used with a real approval dialog or LLM planner yet.
- Cross-process concurrency and multi-host transaction semantics.
- Runtime permission enforcement, tool execution, Ollama, cloud models, robot control.
- Security audit and production readiness.

## Next gates
1. Run Mission 1 on a real MacBook and record the result.
2. Implement Mission 2 execution behind the approval broker and verification probes.
3. Record experience lessons for new actions.
