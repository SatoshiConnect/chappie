# CHAPPIE v1.2 — Transactional SQLite proposal ledger

`host/durable_broker.py` stores proposals and their event records in a
single SQLite `BEGIN IMMEDIATE` transaction. Decisions update proposal
status and append the decision event atomically. The prototype rejects
duplicate task IDs and consumed nonces.

**No execution, user authentication, or agent connection is provided.**
The `record` decision only records a bookkeeping state. Never expose
`decide` as an LLM/MCP tool or remote approval endpoint.

Pending records persist after restart, but must not be executed or
automatically approved. Expiry uses the local wall clock and can be
affected by clock changes. SQLite is not tamper-proof.

Test:
```sh
cd rattle-first
python3 -m unittest discover -s tests -v
```

Next: add startup reconciliation that invalidates pending decisions from
previous sessions; then implement an authenticated on-device approval UI
and independent end-to-end Mac testing.
