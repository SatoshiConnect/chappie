# CHAPPIE Rattle First — Phase 0/1 Starter

**Status:** Rust host is the primary runtime. It implements the local policy, journal, durable ledgers, single-instance lock, recovery, scoped local actions, approval flow, verification probes and Mission 1 experience memory. The Python host remains as a reference implementation and test oracle. **No Rattle source, compiler execution, or formal proof has been completed.** There is no Ollama, planning, skill library or nanobot integration yet. See `MISSION1.md`.

## Build and run Mission 1 (macOS)

```sh
cd rattle-first/rust
cargo build --release
./target/release/mission1 "open Safari"
```

On a non-macOS host the command returns `FAILED` / `MACOS_REQUIRED` and saves that lesson.

See `MISSION1.md` for the flow, evidence and limits.

## Run tests

Rust host (recommended):

```sh
cd rattle-first/rust
cargo test
```

Python reference (still kept for parity checks):

```sh
cd rattle-first
python3 -m unittest discover -s tests -v
printf '%s\n' '{"protocol_version":1,"request_id":"r1","task_id":"t1","operation":"transition","current_state":"VERIFYING","requested_state":"COMPLETED","verified_result":false}' | ./rust/target/debug/chappie_core
```

Expected denial: `VERIFICATION_REQUIRED`.

## Rattle-first migration gates

1. Independently verify the real Rattle upstream and ARM64 build instructions.
2. Pin a source commit; build/test in an isolated environment on the target Mac.
3. Implement `core/CONTRACT.md` in verified Rattle syntax supported by that build.
4. Execute the same test vectors against the Rust host, Python reference and Rattle; compare results.
5. Confirm proof-checker output independently from runtime unit tests.
6. Add IPC, persistent journal, permissions and model adapters only after gates pass.

Never use a policy result alone as authorization for external side effects.
The host must enforce permissions, idempotency and human approval.
