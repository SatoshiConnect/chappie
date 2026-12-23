# CHAPPIE Rust-first — Phase 0/1 Starter

**Status:** Rust local control host for **macOS, Linux and Windows**. Rust is the
only runtime; the former Python host and tests were removed. Mission 1 has a
local command path: one natural-language open command, interactive approval,
verified launch, and a saved experience. **No formal verification has been
completed.** There is no Ollama, planning, skill
library or nanobot integration yet. See `MISSION1.md`.

## Run Mission 1 (macOS, Linux, Windows)

```sh
cd rust
cargo run --release --bin mission1 -- "open Safari"    # macOS
cargo run --release --bin mission1 -- "open Firefox"   # Linux
cargo run --release --bin mission1 -- "open Notepad"   # Windows
```

Thai commands also work (for example `"เปิด Safari"`). The approval dialog uses
the system tool on each desktop: `osascript` on macOS, `zenity` on Linux and
PowerShell `MessageBox` on Windows.

Allowlisted apps: macOS `Safari`, `TextEdit`, `Finder`; Linux `Firefox`,
`Files`; Windows `Notepad`, `Explorer`, `Firefox`. HTTPS URLs are allowed.
Other apps are rejected with `APP_NOT_ALLOWED` or `APP_NOT_AVAILABLE`.

## Mission 2 local actions

The local agent (`local_agent` binary) executes these actions for real after the
approval broker records consent: `read_file` (UTF-8 text, max 1 MiB),
`list_directory` (sorted names, max 1000 entries), `write_file` (approved bytes,
max 1024 bytes) and `run_command` (allowlisted argv only, no shell, 15-second
timeout). File paths must be under `~/Documents`, `~/Desktop` or `~/Downloads`
and are re-checked at execution time. Results include `output` on success.
`read_file`, `list_directory` and `write_file` complete only after their probe
verifies the result. `run_command` stays `VERIFYING` with
`VERIFICATION_UNAVAILABLE` because it has no read-only probe.

## Emergency Stop and risk tiers

Every action has a risk tier shown in the approval dialog: `LOW` (`open_app`,
`open_url`), `MEDIUM` (`read_file`, `list_directory`) and `HIGH` (`write_file`,
`run_command`). All actions still need explicit user approval.

The Emergency Stop is independent from requests and approvals. Only a local
command can engage or release it:

```sh
cd rust
cargo run --quiet --bin emergency_stop -- status
cargo run --quiet --bin emergency_stop -- engage "manual stop"
cargo run --quiet --bin emergency_stop -- release "operator checked"
```

Use `--db <path>` for another SQLite file (default `~/.chappie/local.sqlite`).
When engaged, requests fail with `EMERGENCY_STOP_ACTIVE` and nothing executes.
The state survives restart until an explicit release.

## Run tests

Rust host (macOS, Linux, Windows):

```sh
cd rust
cargo test
```

Policy check example:

```sh
cd rust
printf '%s\n' '{"protocol_version":1,"request_id":"r1","task_id":"t1","operation":"transition","current_state":"VERIFYING","requested_state":"COMPLETED","verified_result":false}' | cargo run --quiet --bin chappie_core
```

Expected denial: `VERIFICATION_REQUIRED`.

## Freefall desktop adapter (experimental)

Freefall is an optional external desktop CLI, not part of CHAPPIE. The bridge
sends one task in dry-run mode only and never passes `--live`:

```sh
cd rust
cargo run --bin freefall_bridge -- "describe what to do"
```

It does not use the CHAPPIE approval broker, journal or verification yet. See
`FREEFALL_INTEGRATION.md`.

## Safety

Never use a policy result alone as authorization for external side effects.
The host must enforce permissions, idempotency and human approval.
No unattended automation, no auto-approval and no arbitrary shell execution.
