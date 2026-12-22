# CHAPPIE v1.1 — fail-closed recovery assessment

`host/recovery.py` classifies audit event sequences without resuming
pending tasks. An unmatched SUBMITTED event is flagged
UNRESOLVED_REQUIRES_MANUAL_REVIEW, not silently approved.

This is a pure read-only assessment function. It does not yet read SQLite
directly, bind approval to a macOS user, or provide a durable transaction
spanning the in-memory broker and SQLite. It is **not** crash recovery
automation. It must not trigger an external action.

Run: `cd rattle-first && python3 -m unittest discover -s tests -v`.

Next: persist proposal lifecycle transactionally in SQLite, use an
authenticated on-device approval UI, and test actual macOS behavior.
