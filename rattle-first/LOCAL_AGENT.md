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
- All executed launches stop at VERIFYING; no auto-completion.
- Explicit interactive approval is required for every launch.
- Journal is saved in `~/.chappie/local.sqlite` (directory permission 0700).
- No network listener, SSH, remote control, root permissions or unattended automation.
- Tool success means the OS accepted the launch, **not** that the task was verified.
- Crash recovery is journal-based but tasks left RUNNING need manual reconciliation.

Known limitations:
- Native approval is an experimental AppleScript UI, not an authenticated OS security boundary.
- SQLite journal uses a single process connection; concurrent processes need locking and reconciliation.
- Integration with LibreChat, nanobot, OpenSkydive and Rattle compiler is not implemented.
- Must be tested on the actual Mac before being trusted.
