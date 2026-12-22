# Rattle Core Contract (language-neutral)

Rattle is the **target implementation**, not yet implemented or compiled here.
The repository contains a Rust executable implementation. No Python host is used.

Input: one JSON object per line with protocol_version=1, request_id, task_id,
operation="transition", current_state, requested_state, verified_result.
Output: one JSON object per line with request_id, allowed, reason_code.

Invariants:
1. Only enumerated transitions may occur.
2. COMPLETED requires verified_result to be the JSON boolean true.
3. Invalid/missing data is denied (fail closed).
4. No implicit authorization for tools, wallets, production or robots.

Upstream verified on 2026-12-22: https://github.com/anthropics/rattle at commit
3237c1496bb7566637d2bacf51c67d8c984d4e56, Apache-2.0, x86-64 Linux only.
See `toolchain/UPSTREAM.md` and `toolchain/upstream.json`.

This draft lives in `rattle/src/main.rt` with a crate manifest in
`rattle/BUILD.bazel`. It uses the Rust dialect for a first compile smoke-test.
The Rattle transitions must match the Rust `chappie_core` transitions.
Differential tests against the Rust host and functional contracts in AnTT are
still missing.

Next: build the compiler from the pinned commit on a suitable x86-64 Linux host,
compile and prove a matching Rattle module, and run identical test vectors.
The compiler has not been built here, and `rattle/src/main.rt` has not been
compiled or proved. Do not label reference unit tests as formal verification.
