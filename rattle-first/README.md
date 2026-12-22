# CHAPPIE Rattle First — Phase 0/1 Starter

**Status:** Rust local control host for **macOS, Linux and Windows**. Rust is the
only runtime; the former Python host and tests were removed. Mission 1 has a
local command path: one natural-language open command, interactive approval,
verified launch, and a saved experience. **No Rattle source, compiler execution,
or formal proof has been completed.** There is no Ollama, planning, skill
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

Rattle toolchain discovery (read-only, never runs a compiler):

```sh
cd rust
cargo run --quiet --bin toolchain_check -- ../toolchain/upstream.json
```

## Freefall desktop adapter (experimental)

Freefall is an optional external desktop CLI, not part of CHAPPIE. The bridge
sends one task in dry-run mode only and never passes `--live`:

```sh
cd rust
cargo run --bin freefall_bridge -- "describe what to do"
```

It does not use the CHAPPIE approval broker, journal or verification yet. See
`FREEFALL_INTEGRATION.md`.

## Rattle-first migration gates

1. Independently verify the real Rattle upstream and ARM64 build instructions.
2. Pin a source commit; build/test in an isolated environment on the target Mac.
3. Implement `core/CONTRACT.md` in verified Rattle syntax supported by that build.
4. Execute the same test vectors against the Rust host and Rattle; compare results.
5. Confirm proof-checker output independently from runtime unit tests.
6. Add IPC, persistent journal, permissions and model adapters only after gates pass.

Never use a policy result alone as authorization for external side effects.
The host must enforce permissions, idempotency and human approval.
