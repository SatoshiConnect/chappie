# CHAPPIE v0.9 — SQLite proposal audit prototype

Adds an append-only-at-API-level SQLite event store for proposals and
approval decisions. It does not execute actions, authenticate users, or
connect to the approval broker automatically.

The API does not expose update/delete operations. This is **not tamper-proof**:
any local process with database write permissions can modify the file.
Production audit requires OS-bound access controls, retention policy,
event-to-proposal binding, and integrity verification.

Run unit tests:
```sh
cd rattle-first
python3 -m unittest discover -s tests -v
```

Next: integrate audit with the broker using a single transactional lifecycle,
add crash recovery and enforce local interactive identity before executing.
