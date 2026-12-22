# CHAPPIE Rattle First — Phase 0/1 Starter

**Status:** Runnable Python reference host and contract tests. Mission 1 has a local command path: one natural-language open command, interactive approval, verified launch, and a saved experience. **No Rattle source, compiler execution, or formal proof has been completed.** There is no Ollama, planning, skill library or nanobot integration yet. See `MISSION1.md`.

## Run Mission 1 (macOS)

```sh
python3 host/mission1.py "open Safari"
```

See `MISSION1.md` for the flow, evidence and limits.

## Run tests (Python 3.9+)

```sh
cd rattle-first
python3 -m unittest discover -s tests -v
printf '%s\n' '{"protocol_version":1,"request_id":"r1","task_id":"t1","operation":"transition","current_state":"VERIFYING","requested_state":"COMPLETED","verified_result":false}' | python3 host/chappie_core.py
```

Expected denial: `VERIFICATION_REQUIRED`.

## Rattle-first migration gates

1. Independently verify the real Rattle upstream and ARM64 build instructions.
2. Pin a source commit; build/test in an isolated environment on the target Mac.
3. Implement `core/CONTRACT.md` in verified Rattle syntax supported by that build.
4. Execute the same test vectors against Python and Rattle; compare results.
5. Confirm proof-checker output independently from runtime unit tests.
6. Add IPC, persistent journal, permissions and model adapters only after gates pass.

Never use a policy result alone as authorization for external side effects.
The host must enforce permissions, idempotency and human approval.
