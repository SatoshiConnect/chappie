# Native Mac approval demo

Run on an **interactive logged-in macOS desktop**, with Python 3.9+:

```sh
cd rattle-first
printf '%s\n' '{"action":"open_app","app":"Safari"}' | python3 host/mac_approval.py
```

A macOS dialog displays **Deny** and **Allow Once**, plus the action, target, task ID and a short request fingerprint. Denying, closing or ignoring the dialog never executes the action. The dialog times out after 30 seconds. If the request changes after display, it is rejected. Only Safari, TextEdit, Finder and HTTPS URL opening are allowlisted. No arbitrary shell or background remote control.

`host/local_agent.py` uses this dialog. After launch it runs a read-only `pgrep` probe before and after the launch. The task becomes COMPLETED only if the app was not running before and is running after. Other outcomes stay VERIFYING or become FAILED.

Security limits:
- This is a local proof of concept, **not** an authenticated service.
- No LLM or nanobot integration is exposed yet.
- A caller able to run arbitrary Python locally can bypass this demo; real deployment needs OS-bound identity and a signed, authenticated gateway.
- Do not run as root or via unattended launch daemon.
- No screen capture, keystroke injection, file deletion, or privileged commands.
- Tests use mocks; the dialog is **not yet tested on the user's Mac**.
