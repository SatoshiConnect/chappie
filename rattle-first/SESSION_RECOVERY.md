# CHAPPIE v1.3 — Startup fail-closed reconciliation

Call `invalidate_pending(broker)` once at the start of a new broker
session **before accepting any new proposals**. It atomically changes
all previously PENDING records to CANCELLED and appends an audit event.

This is deliberately conservative: it never resumes pending approvals
or executes tools. The caller must ensure exclusive startup ownership;
there is not yet a process lock, authenticated session, or integrated
entrypoint that enforces this call. This module alone is not a complete
crash-recovery implementation.

Run tests: `cd rattle-first && python3 -m unittest discover -s tests -v`.
