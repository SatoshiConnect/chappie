# CHAPPIE v1.0 — Audited Broker prototype

`host/audited_broker.py` connects the in-memory ApprovalBroker and the
SQLite AuditLog. Submissions and terminal decisions are recorded. There is
**no tool execution**, no authenticated approval UI, and no external agent
connection. Approval arguments are test seams only and must not be exposed
to an LLM or a network endpoint.

Tests:
```sh
cd rattle-first
python3 -m unittest discover -s tests -v
```

Limitations:
- Pending nonces are lost on restart (fail closed), while audit history persists.
- Audit and volatile broker state are not atomically committed together.
- SQLite audit entries can be modified by processes with file write access.
- The event schema records decision categories, not the full original request.
- Local user authentication, secure UI binding, transactionality, concurrency,
  crash reconciliation and end-to-end Mac tests remain unimplemented.
