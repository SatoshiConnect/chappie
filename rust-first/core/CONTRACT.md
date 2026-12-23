# Rust Core Contract

Rust is the **only implementation runtime**. The `chappie_core` binary is the
policy kernel used by the Rust host on macOS, Linux and Windows.

Input: one JSON object per line with protocol_version=1, request_id, task_id,
operation="transition", current_state, requested_state, verified_result.
Output: one JSON object per line with request_id, allowed, reason_code.

Invariants:
1. Only enumerated transitions may occur.
2. COMPLETED requires verified_result to be the JSON boolean true.
3. Invalid/missing data is denied (fail closed).
4. No implicit authorization for tools, wallets, production or robots.

This contract is enforced by `rust/src/chappie_core.rs` and checked by the Rust
tests in `rust/tests/`. Do not label unit tests as formal verification.
