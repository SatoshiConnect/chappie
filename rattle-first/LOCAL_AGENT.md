# CHAPPIE Local Agent v0.4 — single Mac prototype

This is an interactive **local stdin process**, not a network listener or an
LLM-connected autonomous agent. It requires a logged-in macOS session.
It reuses the native Allow Once/Deny dialog and the SQLite event journal.

Run:
```sh
cd rattle-first
python3 -m unittest discover -s tests -v
printf '%s\n' '{"task_id":"demo-001","action":"open_app","app":"Safari"}' | python3 host/local_agent.py
```

Safety design:
- JSON requests cannot supply approval, permission, shell command or tool name.
- Only the allowlisted local actions from `local_control.py` are supported.
- Every task ID is single-use. Repeat requests are rejected.
- Explicit interactive approval is required for every launch. The dialog shows action, target, task ID and a request fingerprint. Default button is Deny. The request is denied on dialog timeout (30 seconds).
- If the request changes between display and approval, the request is rejected (`REQUEST_CHANGED`).
- Launch exit code alone never completes a task. After a reported launch the task enters VERIFYING.
- A read-only probe (`launch_verifier.py`) checks whether the app process is running before and after the launch.
- The task becomes COMPLETED only when the app was not running before and is running after (`VERIFIED_APP_RUNNING`). If it was already running, the result is inconclusive and the task stays VERIFYING. If it is not running after launch, the task becomes FAILED.
- One agent process at a time: `LocalAgentSession` holds a POSIX `flock` lock file (`<db>.lock`, mode 0600) for its full lifetime, from before recovery until close. A second agent process on the same journal and ledger is rejected with `AGENT_ALREADY_RUNNING` (exit code 3). The lock is cooperative; processes that ignore it can still open the SQLite file.
- On startup, tasks left RUNNING or VERIFYING by a previous process become FAILED. Pending broker proposals are cancelled. Startup recovery runs while the lock is held. A restart never resumes or authorizes a pending request.
- Every request goes through `DurableBroker` in the same SQLite file (`~/.chappie/local.sqlite`, directory permission 0700). Each request gets a single-use nonce and a 60-second expiry. The user decision is recorded before any side effect. Expired, replayed or changed requests are rejected and never execute.
- Broker history records the sequence `SUBMITTED`, `RECORDED` or `DENIED`/`EXPIRED`/`CANCELLED`/`MISMATCH`, then result events such as `EXECUTED`, `VERIFIED_APP_RUNNING`, or `VERIFICATION_FAILED_APP_NOT_RUNNING`.
- On startup, pending broker proposals and stale `RUNNING`/`VERIFYING` tasks are invalidated. No work resumes.
- No network listener, SSH, remote control, root permissions or unattended automation.

Known limitations:
- Native approval is an experimental AppleScript UI, not an authenticated OS security boundary. A signed Swift approval app is still required for a real OS boundary (see `MAC_SETUP.md`).
- The running-process probe proves process presence, not that a window opened or that the user saw it. URL launches and Finder cannot be independently verified.
- SQLite journal uses a single process connection; concurrent processes need locking.
- Integration with LibreChat, nanobot, OpenSkydive and Rattle compiler is not implemented.
- The full flow has not been run on the actual Mac yet. CI tests mock the GUI and the probe.
