# Rattle Core Contract (language-neutral)

Rattle is the **target implementation**, not yet implemented or compiled here.
The repository contains a Python executable reference implementation only.

Input: one JSON object per line with protocol_version=1, request_id, task_id,
operation="transition", current_state, requested_state, verified_result.
Output: one JSON object per line with request_id, allowed, reason_code.

Invariants:
1. Only enumerated transitions may occur.
2. COMPLETED requires verified_result to be the JSON boolean true.
3. Invalid/missing data is denied (fail closed).
4. No implicit authorization for tools, wallets, production or robots.

Next: verify the official Rattle repository, licensing, syntax, compiler and
proof tooling; implement a matching Rattle module and run identical test vectors.
Do not label reference unit tests as formal verification.
