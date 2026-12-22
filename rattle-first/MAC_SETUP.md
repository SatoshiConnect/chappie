# CHAPPIE Local Mac setup (experimental)

This is a local, manually approved proof of concept, not a background agent.

## Preflight

Download the `feat/rattle-first-starter` branch from the GitHub web UI
using **Code > Download ZIP**, then extract it. From Terminal:

```sh
cd /path/to/chappie/rattle-first
sh scripts/setup-local-mac.sh
```

The script builds the Rust host, runs the doctor check and Rust unit tests.
It does not install software, grant permissions, or start background processes.

## Interactive test

```sh
./rust/target/release/mission1 "open Safari"
```

First choose **Deny**. Run again with a different command and choose
**Allow Once**. Compare the JSON result. The journal is located at
`~/.chappie/local.sqlite`. The task becomes `COMPLETED` only after the
process probe confirms that Safari is running.

## Boundaries

No sudo, arbitrary shell execution, unattended control, wallet access,
remote listener, file deletion, or auto-approval. A native AppleScript
dialog is not an authenticated security boundary. No tests have been
performed on the user's own Mac yet. CI tests mock the GUI.
