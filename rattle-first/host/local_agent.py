"""CHAPPIE local-only command runner. No server, shell, or autonomous execution.

Usage: python3 host/local_agent.py --db ~/.chappie/local.sqlite
Reads JSON objects from stdin, one per line. Only interactive approval on macOS
can execute a tool. Never accept an approval bit from input JSON.
"""
import argparse
import json
import os
import platform
import sys
import uuid
from pathlib import Path

from journal import TaskJournal
from local_control import classify
from mac_approval import approval_prompt

def process(journal, request, *, approval=approval_prompt):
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
    try:
        outcome = approval(request)
        if not isinstance(outcome, dict):
            raise ValueError("invalid approval response")
        if outcome.get("executed") is True:
            journal.transition(str(uuid.uuid4()), task_id, "VERIFYING", expected_version=1)
            # OS process launch success is not evidence of successful user intent.
            return {"ok": True, "task_id": task_id, "state": "VERIFYING",
                    "reason_code": "LAUNCH_REPORTED_VERIFY_MANUALLY"}
        journal.transition(str(uuid.uuid4()), task_id, "FAILED", expected_version=1)
        return {"ok": False, "task_id": task_id, "state": "FAILED",
                "reason_code": outcome.get("reason_code", "EXECUTION_FAILED")}
    except Exception:
        journal.transition(str(uuid.uuid4()), task_id, "FAILED", expected_version=1)
        return {"ok": False, "task_id": task_id, "state": "FAILED",
                "reason_code": "APPROVAL_OR_EXECUTION_ERROR"}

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
