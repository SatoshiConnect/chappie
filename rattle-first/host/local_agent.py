"""CHAPPIE local-only command runner. No server, shell, or autonomous execution.

Usage: python3 host/local_agent.py --db ~/.chappie/local.sqlite
Reads JSON objects from stdin, one per line. Only interactive approval on macOS
can execute a tool. Never accept an approval bit from input JSON.

After a reported launch the task enters VERIFYING. A read-only probe checks
whether the app is running before and after the launch. The task becomes
COMPLETED only when an independent probe proves the transition from not
running to running. Otherwise the task stays VERIFYING (inconclusive or
unavailable) or becomes FAILED (verified not running / probe error).
"""
import argparse
import json
import os
import platform
import sys
import uuid
from pathlib import Path

from journal import TaskJournal
from launch_verifier import is_running
from local_control import classify
from mac_approval import approval_prompt


def _safe_probe(probe, request):
    try:
        return probe(request)
    except Exception:
        return None


def process(journal, request, *, approval=approval_prompt, probe=None):
    if not isinstance(request, dict):
        return {"ok": False, "reason_code": "INVALID_REQUEST"}
    if set(request) - {"action", "app", "url", "task_id"}:
        return {"ok": False, "reason_code": "UNKNOWN_FIELDS"}
    task_id = request.get("task_id")
    if not isinstance(task_id, str) or not task_id or len(task_id) > 128:
        return {"ok": False, "reason_code": "INVALID_TASK_ID"}
    decision = classify(request)
    if decision != "APPROVAL_REQUIRED":
        return {"ok": False, "reason_code": decision}
    if journal.state(task_id) is not None:
        return {"ok": False, "reason_code": "TASK_ALREADY_EXISTS"}
    journal.create(task_id)
    first = journal.transition(str(uuid.uuid4()), task_id, "RUNNING", expected_version=0)
    if not first["allowed"]:
        return {"ok": False, "reason_code": first["reason_code"]}
    if probe is None:
        probe = is_running
    was_running = _safe_probe(probe, request)
    try:
        outcome = approval(request)
        if not isinstance(outcome, dict):
            raise ValueError("invalid approval response")
        if outcome.get("executed") is True:
            journal.transition(str(uuid.uuid4()), task_id, "VERIFYING", expected_version=1)
            return _verify_after_launch(journal, request, task_id, was_running, probe)
        journal.transition(str(uuid.uuid4()), task_id, "FAILED", expected_version=1)
        return {"ok": False, "task_id": task_id, "state": "FAILED",
                "reason_code": outcome.get("reason_code", "EXECUTION_FAILED")}
    except Exception:
        journal.transition(str(uuid.uuid4()), task_id, "FAILED", expected_version=1)
        return {"ok": False, "task_id": task_id, "state": "FAILED",
                "reason_code": "APPROVAL_OR_EXECUTION_ERROR"}


def _verify_after_launch(journal, request, task_id, was_running, probe):
    if was_running is None:
        return {"ok": True, "task_id": task_id, "state": "VERIFYING",
                "reason_code": "VERIFICATION_UNAVAILABLE"}
    if was_running is True:
        return {"ok": True, "task_id": task_id, "state": "VERIFYING",
                "reason_code": "VERIFICATION_INCONCLUSIVE_ALREADY_RUNNING"}
    try:
        now_running = probe(request)
    except Exception:
        journal.transition(str(uuid.uuid4()), task_id, "FAILED", expected_version=2)
        return {"ok": False, "task_id": task_id, "state": "FAILED",
                "reason_code": "VERIFICATION_ERROR"}
    if now_running is True:
        completed = journal.transition(str(uuid.uuid4()), task_id, "COMPLETED",
                                       verified_result=True, expected_version=2)
        if completed.get("allowed"):
            return {"ok": True, "task_id": task_id, "state": "COMPLETED",
                    "reason_code": "VERIFIED_APP_RUNNING"}
        return {"ok": False, "task_id": task_id, "state": "VERIFYING",
                "reason_code": completed.get("reason_code", "VERIFICATION_FAILED")}
    if now_running is False:
        journal.transition(str(uuid.uuid4()), task_id, "FAILED", expected_version=2)
        return {"ok": False, "task_id": task_id, "state": "FAILED",
                "reason_code": "VERIFICATION_FAILED_APP_NOT_RUNNING"}
    return {"ok": True, "task_id": task_id, "state": "VERIFYING",
            "reason_code": "VERIFICATION_UNAVAILABLE"}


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
    journal = TaskJournal(db)
    # Never resume or authorize tasks left active by a previous process.
    journal.reconcile_interrupted()
    try:
        for line in sys.stdin:
            try:
                result = process(journal, json.loads(line))
            except (ValueError, TypeError):
                result = {"ok": False, "reason_code": "INVALID_JSON"}
            print(json.dumps(result), flush=True)
    finally:
        journal.close()
    return 0


if __name__ == "__main__":
    sys.exit(main())
