# CHAPPIE Local Agent — local stdin prototype (macOS, Linux, Windows)

This is an interactive **local stdin process**, not a network listener or an
LLM-connected autonomous agent. It requires a logged-in desktop session.
It reuses the native Allow Once/Deny dialog and the SQLite event journal.

Run:
```sh
cd rust-first
cargo test --manifest-path rust/Cargo.toml
printf '%s\n' '{"task_id":"demo-001","action":"open_app","app":"Safari"}' | cargo run --quiet --manifest-path rust/Cargo.toml --bin local_agent
```

Safety design:
- JSON requests cannot supply approval, permission, shell command or tool name.
- Only the allowlisted local actions from `local_control.rs` are supported.
- Every task ID is single-use. Repeat requests are rejected.
- Explicit interactive approval is required for every launch. The dialog shows action, target, task ID and a request fingerprint. Default button is Deny. The request is denied on dialog timeout (30 seconds).
- If the request changes between display and approval, the request is rejected (`REQUEST_CHANGED`).
- Launch exit code alone never completes a task. After a reported launch the task enters VERIFYING.
- A read-only probe (`launch_verifier.rs`) checks whether the app process is running before and after the launch. Mission 2 file actions use `action_verifier.rs`: `read_file` must be readable UTF-8, `list_directory` must be listable, and `write_file` content must match the approved content. `open_url` and `run_command` have no read-only probe.
- The task becomes COMPLETED only when the probe observes the required result (`VERIFIED_APP_RUNNING`, `VERIFIED_FILE_READABLE`, `VERIFIED_DIRECTORY_LISTABLE`, `VERIFIED_FILE_WRITTEN`). If an app was already running, the result is inconclusive and the task stays VERIFYING. If the probe result is not observed, the task becomes FAILED. Actions without a probe stay VERIFYING with `VERIFICATION_UNAVAILABLE`.
- One agent process at a time: `LocalAgentSession` holds a POSIX `flock` lock file (`<db>.lock`, mode 0600) for its full lifetime, from before recovery until close. A second agent process on the same journal and ledger is rejected with `AGENT_ALREADY_RUNNING` (exit code 3). The lock is cooperative; processes that ignore it can still open the SQLite file.
- On startup, tasks left RUNNING or VERIFYING by a previous process become FAILED. Pending broker proposals are cancelled. Startup recovery runs while the lock is held. A restart never resumes or authorizes a pending request.
- Every request goes through `DurableBroker` in the same SQLite file (`~/.chappie/local.sqlite`, directory permission 0700). Each request gets a single-use nonce and a 60-second expiry. The user decision is recorded before any side effect. Expired, replayed or changed requests are rejected and never execute.
- Broker history records the sequence `SUBMITTED`, `RECORDED` or `DENIED`/`EXPIRED`/`CANCELLED`/`MISMATCH`, then result events such as `EXECUTED`, `VERIFIED_APP_RUNNING`, or `VERIFICATION_FAILED_APP_NOT_RUNNING`.
- On startup, pending broker proposals and stale `RUNNING`/`VERIFYING` tasks are invalidated. No work resumes.
- Risk tiers: `LOW` (`open_app`, `open_url`), `MEDIUM` (`read_file`, `list_directory`), `HIGH` (`write_file`, `run_command`). The approval dialog shows the tier. Every action still needs explicit approval.
- Mission 2 actions execute for real only after the broker records approval: `read_file` reads UTF-8 text (max 1 MiB), `list_directory` lists names (max 1000 entries), `write_file` writes the approved bytes inside the allowed file roots, and `run_command` runs allowlisted argv without a shell (15-second timeout). File paths are re-checked at execution time. Successful results include `output`: content, entries, bytes/path, or exit code/stdout (stdout max 64 KiB). The default probes then verify file readability, directory listing, or written content. `run_command` stays `VERIFYING` with `VERIFICATION_UNAVAILABLE` because it has no read-only probe.
- Emergency Stop is an independent local switch stored in the same SQLite file (`emergency_stop` binary: `engage`, `status`, `release`, optional `--db`). No request JSON can engage or release it. When engaged, new requests return `EMERGENCY_STOP_ACTIVE` before the prompt or executor, pending proposals are cancelled, active tasks fail, and the state persists across restart until an explicit release. The agent checks the stop before approval, before recording, before execution and before verification completes. If the stop state cannot be read, the check fails closed.
- No network listener, SSH, remote control, root permissions or unattended automation.

Known limitations:
- Native approval is an experimental AppleScript UI, not an authenticated OS security boundary. A signed Swift approval app is still required for a real OS boundary (see `MAC_SETUP.md`).
- The running-process probe proves process presence, not that a window opened or that the user saw it. URL launches and Finder cannot be independently verified.
- SQLite journal uses a single process connection; concurrent processes need locking.
- Integration with LibreChat, nanobot and OpenSkydive is not implemented.
- The full flow has not been run on the actual Mac yet. CI tests mock the GUI and the probe.
