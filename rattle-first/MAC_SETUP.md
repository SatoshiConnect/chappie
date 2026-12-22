# CHAPPIE Local Mac setup (experimental)

This is a local, manually approved proof of concept, not a background agent.

## Preflight

Download the `feat/rattle-first-starter` branch from the GitHub web UI
using **Code > Download ZIP**, then extract it. From Terminal:

```sh
cd /path/to/chappie/rattle-first
sh scripts/setup-local-mac.sh
```

The script checks macOS prerequisites and runs unit tests. It does not
install software, grant permissions, or start background processes.

## Interactive test

```sh
printf '%s\n' '{"task_id":"demo-deny-001","action":"open_app","app":"Safari"}' | python3 host/local_agent.py
```

First choose **Deny**. Repeat with a different task ID and choose
**Allow Once**. Compare the JSON result. The journal is located at
`~/.chappie/local.sqlite`. A successful launch remains VERIFYING
until independently confirmed.

## Boundaries

No sudo, arbitrary shell execution, unattended control, wallet access,
remote listener, file deletion, or auto-approval. A native AppleScript
dialog is not an authenticated security boundary. No tests have been
performed on the user's own Mac yet. CI tests mock the GUI.
