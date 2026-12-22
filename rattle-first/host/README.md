# Native Mac approval demo

Run on an **interactive logged-in macOS desktop**, with Python 3.9+:

```sh
cd rattle-first
printf '%s\n' '{"action":"open_app","app":"Safari"}' | python3 host/mac_approval.py
```

A macOS dialog displays **Deny** and **Allow Once**. Denying or closing the dialog never executes the action. The dialog times out after 30 seconds. Only Safari, TextEdit, Finder and HTTPS URL opening are allowlisted. No arbitrary shell or background remote control.

Security limits:
- This is a local proof of concept, **not** an authenticated service.
- No LLM or nanobot integration is exposed yet.
- A caller able to run arbitrary Python locally can bypass this demo; real deployment needs OS-bound identity and a signed, authenticated gateway.
- Do not run as root or via unattended launch daemon.
- No screen capture, keystroke injection, file deletion, or privileged commands.
- Tests use mocks; the dialog is **not yet tested on the user's Mac**.
