# Phase 0/1 implementation progress

## Implemented
- Rust host is the primary runtime (`rust/`): policy, SQLite journal, in-memory/audited/durable brokers, proposal protocol, tool gateway, scoped local actions, instance lock, recovery, app launch verification, approval flow, Mission 1 command path and experience store. CLI binaries mirror the host modules.
- Executable Python reference policy engine and host retained as a parity reference (not Rattle).
- SQLite task journal with versioned transitions and request-id idempotency.
- Recovery from SQLite on process restart.
- Fail-closed startup reconciliation: stale RUNNING/VERIFYING tasks become FAILED; pending broker proposals are cancelled.
- Single-use local approval dialog bound to task ID and request fingerprint.
- Independent post-launch verification by process probe; COMPLETED only after a verified launch.
- Durable, transactional proposal ledger with single-use nonces and expiry.
- Local agent execution path uses the durable ledger: approval decision, expiry and lifecycle history apply to real launches.
- Single-instance lock for the local agent: one process holds `<db>.lock` for the full session; a second process is rejected.
- Mission 1 command path: simple English and Thai open commands map to allowlisted requests. Real results are saved as experiences with factual lessons.
- GitHub Actions test workflow runs the Rust host tests and the Python reference tests (Linux and macOS).

## Verified upstream (2026-12-22)
- Official Rattle upstream: https://github.com/anthropics/rattle at pinned commit `3237c1496bb7566637d2bacf51c67d8c984d4e56`, Apache-2.0.
- Official target is still x86-64 Linux with AVX2 only. Bootstrap needs 32 GiB memory and 4 to 6 hours. There is no official macOS or ARM64 support, and upstream does not merge outside contributions into `main`.
- Community forks exist that port Rattle to Apple Silicon (for example `punnerud/rattle` and `saadfikri/rattle-mac`), some with prebuilt binaries. They are unofficial, not reviewed, and full ARM64 proofs are not established.
- The project pin is unchanged. No fork is integrated, pinned or tested here.
- See `toolchain/UPSTREAM.md` and `toolchain/upstream.json`.

## Not implemented / not verified
- Real Safari launch and native dialog test on a MacBook.
- LLM reasoning, planning, tool selection, browser control beyond opening an HTTPS URL, file and terminal control, skill library, nanobot, LibreChat and Ollama integration.
- Mission 2 action schemas are defined and validated only (read_file, list_directory, write_file, run_command); their execution and verification probes are not implemented.
- Rattle compiler build, Rattle source compilation, or formal verification.
- Evaluation or integration of community macOS/ARM64 Rattle forks.
- Rattle language implementation of the policy (draft `rattle/src/main.rt` only; crate manifest and test functions added, not compiled).
- Cross-process concurrency and multi-host transaction semantics (the single-host cooperative lock is implemented in Rust).
- Runtime permission enforcement, tool execution, Ollama, cloud models, robot control.
- Security audit and production readiness.

## Next gates
1. Provision an x86-64 Linux host with at least 32 GiB memory and 10 GB free disk.
2. Build the compiler from the pinned commit and record its SHA and version.
3. Compile and prove a minimal Rattle transition function; fix `rattle/src/main.rt` against the pinned compiler.
4. Differential-test the Rattle implementation against the Rust host and the Python reference.
5. Keep the Rust host and Python reference aligned; both share the same SQLite table formats and reason codes.

Optional later gate (only with owner approval): test a community macOS/ARM64 fork on a real MacBook, record its commit SHA and evidence, and keep the official pin separate.
