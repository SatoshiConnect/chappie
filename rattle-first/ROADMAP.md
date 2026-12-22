# Phase 0/1 implementation progress

## Implemented
- Executable Python reference policy engine (not Rattle).
- SQLite task journal with versioned transitions and request-id idempotency.
- Recovery from SQLite on process restart.
- Fail-closed startup reconciliation: stale RUNNING/VERIFYING tasks become FAILED; pending broker proposals are cancelled.
- Single-use local approval dialog bound to task ID and request fingerprint.
- Independent post-launch verification by process probe; COMPLETED only after a verified launch.
- Durable, transactional proposal ledger with single-use nonces and expiry.
- Local agent execution path uses the durable ledger: approval decision, expiry and lifecycle history apply to real launches.
- GitHub Actions test workflow for the Python reference (Linux and macOS).

## Not implemented / not verified
- Rattle compiler or formal verification on macOS M3.
- Rattle language implementation of the policy.
- Cross-process concurrency and multi-host transaction semantics.
- Runtime permission enforcement, tool execution, Ollama, cloud models, robot control.
- Security audit and production readiness.

## Next gates
1. Verify Rattle upstream and supported compiler target using primary documentation.
2. Build Rattle hello-world and a minimal verified transition function.
3. Differential-test Rattle implementation against Python reference.
4. Design durable tool outbox and recovery before side-effecting tools.
5. Implement capability-limited Rust host; require explicit approval for risky actions.
