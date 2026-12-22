# CHAPPIE Proposal Protocol v1

The planner can propose actions but cannot authorize them. This module
validates a versioned envelope and calculates a deterministic SHA-256 digest.

```sh
cd rattle-first
printf '%s\n' '{"protocol_version":1,"proposal":{"task_id":"task-1","action":"open_app","app":"Safari"}}' | cargo run --quiet --manifest-path rust/Cargo.toml --bin proposal_protocol
```

A digest detects changed content but is **not** authentication, a signature,
or user consent. The execution path still needs a separate interactive
approval. No nanobot or LibreChat integration has been deployed.

A production broker needs authenticated local identity, single-use nonce,
expiration, digest-bound consent, cancellation, and audit logs. Never expose
the current Rust approval argument as a remote API.
