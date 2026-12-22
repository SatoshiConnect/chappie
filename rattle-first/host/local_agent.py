"""CHAPPIE local-only command runner. No server, shell, or autonomous execution.

Usage: python3 host/local_agent.py --db ~/.chappie/local.sqlite
Reads JSON objects from stdin, one per line. Only interactive approval on macOS
can execute a tool. Never accept an approval bit from input JSON.

One process at a time: LocalAgentSession holds <db>.lock (flock, mode 0600)
for the whole lifetime. A second process exits with AGENT_ALREADY_RUNNING.

Every request goes through DurableBroker: the proposal gets a single-use nonce
and an expiry time, the user decision is recorded in the ledger, and execution
happens only when the broker records approval before expiry. The same SQLite
file stores the task journal and the broker ledger.

After a reported execution the task enters VERIFYING. Read-only probes check
one result per action. For open_app the app must not run before and must run
after. For read_file, list_directory and write_file the probe checks the file
system after execution. open_url and run_command have no probe. The task
becomes COMPLETED only when the probe observes the result. Otherwise it stays
VERIFYING (inconclusive or unavailable) or becomes FAILED (not observed or
probe error).
"""
import argparse
import json
import os
import platform
import sys
import uuid
from pathlib import Path

from action_verifier import probe as action_probe, verification_codes
from durable_broker import DurableBroker
from instance_lock import AlreadyRunning, InstanceLock
from journal import TaskJournal
from local_control import ACTION_FIELDS, ALLOWED_FIELDS, classify, execute as execute_action
from mac_approval import request_consent
from session_recovery import invalidate_pending

def _safe_probe(probe, request):
    try:
        return probe(request)
    except Exception:
        return None


def _audit_code(reason):
    if isinstance(reason, str) and reason and len(reason) <= 64:
        return reason
    return "UNKNOWN_REASON"


def _proposal_for(request):
    """Return the exact proposal payload for an allowlisted action, or None."""
    action = request["action"]
    fields = ACTION_FIELDS.get(action)
    if fields is None or set(request) != fields:
        return None
    return {key: request[key] for key in sorted(fields)}


TERMINAL_OR_REJECTED = frozenset({
    "DENIED", "EXPIRED", "CANCELLED", "MISMATCH", "RECORDED",
    "UNKNOWN_OR_USED_NONCE", "INVALID_NONCE", "INVALID_DECISION",
})


def _fail(journal, broker, task_id, reason):
    code = _audit_code(reason)
    # The broker decision already wrote terminal/rejection statuses to history.
    if code not in TERMINAL_OR_REJECTED:
        broker.record_result(task_id, code)
    journal.transition(str(uuid.uuid4()), task_id, "FAILED", expected_version=1)
    return {"ok": False, "task_id": task_id, "state": "FAILED", "reason_code": code}


def process(journal, request, *, approval=None, probe=None, broker=None,
            consent=None, executor=None, clock=None, ttl_seconds=60):
    if not isinstance(request, dict):
        return {"ok": False, "reason_code": "INVALID_REQUEST"}
    if set(request) - ALLOWED_FIELDS:
        return {"ok": False, "reason_code": "UNKNOWN_FIELDS"}
    task_id = request.get("task_id")
    if not isinstance(task_id, str) or not task_id or len(task_id) > 128:
        return {"ok": False, "reason_code": "INVALID_TASK_ID"}
    decision = classify(request)
    if decision != "APPROVAL_REQUIRED":
        return {"ok": False, "reason_code": decision}
    proposal = _proposal_for(request)
    if proposal is None:
        return {"ok": False, "reason_code": "INVALID_FIELDS"}
    if journal.state(task_id) is not None:
        return {"ok": False, "reason_code": "TASK_ALREADY_EXISTS"}
    owns_broker = broker is None
    if owns_broker:
        broker = DurableBroker(journal.path, clock=clock, ttl_seconds=ttl_seconds)
    try:
        return _process_with_broker(
            journal, request, proposal, task_id, broker,
            approval=approval, probe=probe, consent=consent, executor=executor)
    finally:
        if owns_broker:
            broker.close()


def _process_with_broker(journal, request, proposal, task_id, broker, *,
                         approval, probe, consent, executor):
    submitted = broker.submit({"protocol_version": 1, "proposal": proposal})
    if submitted.get("accepted") is not True:
        return {"ok": False, "reason_code": submitted.get("reason_code", "BROKER_REJECTED")}
    nonce = submitted["nonce"]
    journal.create(task_id)
    first = journal.transition(str(uuid.uuid4()), task_id, "RUNNING", expected_version=0)
    if not first["allowed"]:
        broker.decide(nonce, proposal, "cancel")
        return {"ok": False, "reason_code": first["reason_code"]}
    if probe is None:
        probe = action_probe
    was_running = _safe_probe(probe, request)

    if approval is not None:
        # Legacy test seam: the callable simulates consent plus execution.
        try:
            outcome = approval(request)
            if not isinstance(outcome, dict):
                raise ValueError("invalid approval response")
        except Exception:
            broker.decide(nonce, proposal, "cancel")
            return _fail(journal, broker, task_id, "APPROVAL_OR_EXECUTION_ERROR")
        if outcome.get("executed") is not True:
            reason = outcome.get("reason_code", "EXECUTION_FAILED")
            broker.decide(nonce, proposal, "deny")
            return _fail(journal, broker, task_id, reason)
        recorded = broker.decide(nonce, proposal, "record")
        if recorded.get("recorded") is not True:
            return _fail(journal, broker, task_id, recorded.get("reason_code", "APPROVAL_REJECTED"))
        broker.record_result(task_id, "EXECUTED")
    else:
        consent_fn = consent or request_consent
        executor_fn = executor or execute_action
        try:
            consent_outcome = consent_fn(request)
            if not isinstance(consent_outcome, dict):
                raise ValueError("invalid consent response")
        except Exception:
            broker.decide(nonce, proposal, "cancel")
            return _fail(journal, broker, task_id, "APPROVAL_OR_EXECUTION_ERROR")
        if consent_outcome.get("approved") is not True:
            reason = consent_outcome.get("reason_code", "USER_DENIED")
            broker.decide(nonce, proposal, "deny")
            return _fail(journal, broker, task_id, reason)
        # Record approval in the ledger before any side effect. Expired,
        # replayed or mismatched nonces are rejected here.
        recorded = broker.decide(nonce, proposal, "record")
        if recorded.get("recorded") is not True:
            return _fail(journal, broker, task_id, recorded.get("reason_code", "APPROVAL_REJECTED"))
        try:
            outcome = executor_fn(request, approved=True)
            if not isinstance(outcome, dict):
                raise ValueError("invalid execution response")
        except Exception:
            outcome = {"executed": False, "reason_code": "EXECUTION_FAILED"}
        if outcome.get("executed") is not True:
            return _fail(journal, broker, task_id, outcome.get("reason_code", "EXECUTION_FAILED"))
        broker.record_result(task_id, "EXECUTED")

    journal.transition(str(uuid.uuid4()), task_id, "VERIFYING", expected_version=1)
    return _verify_after_launch(journal, broker, request, task_id, was_running, probe)


def _verify_after_launch(journal, broker, request, task_id, was_running, probe):
    action = request.get("action") if isinstance(request, dict) else None
    codes = verification_codes(action)
    if codes is None:
        broker.record_result(task_id, "VERIFICATION_UNAVAILABLE")
        return {"ok": True, "task_id": task_id, "state": "VERIFYING",
                "reason_code": "VERIFICATION_UNAVAILABLE"}
    verified_code, failed_code = codes
    # App launches compare before and after. Other actions check the result
    # after execution; a result that was already true before is not a gate.
    if action == "open_app":
        if was_running is None:
            broker.record_result(task_id, "VERIFICATION_UNAVAILABLE")
            return {"ok": True, "task_id": task_id, "state": "VERIFYING",
                    "reason_code": "VERIFICATION_UNAVAILABLE"}
        if was_running is True:
            broker.record_result(task_id, "VERIFICATION_INCONCLUSIVE_ALREADY_RUNNING")
            return {"ok": True, "task_id": task_id, "state": "VERIFYING",
                    "reason_code": "VERIFICATION_INCONCLUSIVE_ALREADY_RUNNING"}
    try:
        now_running = probe(request)
    except Exception:
        broker.record_result(task_id, "VERIFICATION_ERROR")
        journal.transition(str(uuid.uuid4()), task_id, "FAILED", expected_version=2)
        return {"ok": False, "task_id": task_id, "state": "FAILED",
                "reason_code": "VERIFICATION_ERROR"}
    if now_running is True:
        completed = journal.transition(str(uuid.uuid4()), task_id, "COMPLETED",
                                       verified_result=True, expected_version=2)
        if completed.get("allowed"):
            broker.record_result(task_id, verified_code)
            return {"ok": True, "task_id": task_id, "state": "COMPLETED",
                    "reason_code": verified_code}
        broker.record_result(task_id, "VERIFICATION_ERROR")
        return {"ok": False, "task_id": task_id, "state": "VERIFYING",
                "reason_code": completed.get("reason_code", "VERIFICATION_FAILED")}
    if now_running is False:
        broker.record_result(task_id, failed_code)
        journal.transition(str(uuid.uuid4()), task_id, "FAILED", expected_version=2)
        return {"ok": False, "task_id": task_id, "state": "FAILED",
                "reason_code": failed_code}
    broker.record_result(task_id, "VERIFICATION_UNAVAILABLE")
    return {"ok": True, "task_id": task_id, "state": "VERIFYING",
            "reason_code": "VERIFICATION_UNAVAILABLE"}


class LocalAgentSession:
    """Own the journal and ledger for one agent process under an exclusive lock.

    The lock is held from before recovery until close, so a second process
    cannot use the same journal or ledger at the same time. Startup
    reconciliation also runs while the lock is held.
    """

    def __init__(self, path, *, clock=None, ttl_seconds=60):
        self.path = Path(path)
        self.clock = clock
        self.ttl_seconds = ttl_seconds
        self._lock = None
        self.journal = None
        self.broker = None
        self.recovery = None

    def __enter__(self):
        lock = InstanceLock(str(self.path) + ".lock")
        lock.__enter__()
        try:
            journal = TaskJournal(self.path)
            try:
                broker = DurableBroker(self.path, clock=self.clock,
                                       ttl_seconds=self.ttl_seconds)
            except BaseException:
                journal.close()
                raise
            try:
                # Never resume or authorize tasks/proposals left active by a previous process.
                self.recovery = {
                    "tasks": journal.reconcile_interrupted(),
                    "broker": invalidate_pending(broker),
                }
            except BaseException:
                broker.close()
                journal.close()
                raise
            self._lock = lock
            self.journal = journal
            self.broker = broker
            return self
        except BaseException:
            lock.__exit__(None, None, None)
            raise

    def process(self, request, **kwargs):
        if self.journal is None or self.broker is None:
            raise RuntimeError("session is not open")
        return process(self.journal, request, broker=self.broker, **kwargs)

    def close(self):
        try:
            if self.broker is not None:
                self.broker.close()
        finally:
            try:
                if self.journal is not None:
                    self.journal.close()
            finally:
                if self._lock is not None:
                    self._lock.__exit__(None, None, None)
                    self._lock = None
                self.journal = None
                self.broker = None

    def __exit__(self, exc_type, exc, tb):
        self.close()


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--db", default=str(Path.home() / ".chappie" / "local.sqlite"))
    args = parser.parse_args()
    if platform.system() != "Darwin":
        print(json.dumps({"ok": False, "reason_code": "MACOS_REQUIRED"}))
        return 2
    db = Path(args.db).expanduser()
    db.parent.mkdir(parents=True, exist_ok=True, mode=0o700)
    os.chmod(db.parent, 0o700)
    try:
        with LocalAgentSession(db) as session:
            for line in sys.stdin:
                try:
                    result = session.process(json.loads(line))
                except (ValueError, TypeError):
                    result = {"ok": False, "reason_code": "INVALID_JSON"}
                print(json.dumps(result), flush=True)
    except AlreadyRunning:
        print(json.dumps({"ok": False, "reason_code": "AGENT_ALREADY_RUNNING"}))
        return 3
    return 0


if __name__ == "__main__":
    sys.exit(main())
