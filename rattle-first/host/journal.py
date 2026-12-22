"""SQLite-backed event journal for recoverable task transitions.

The journal is the authority for current state; callers cannot supply it.
No external tools are executed by this module.
"""
import json
import sqlite3
import uuid
from pathlib import Path
from chappie_core import decide

class TaskJournal:
    def __init__(self, path):
        self.path = str(path)
        self.db = sqlite3.connect(self.path)
        self.db.execute("PRAGMA busy_timeout=5000")
        self.db.execute("""CREATE TABLE IF NOT EXISTS tasks (
            task_id TEXT PRIMARY KEY, state TEXT NOT NULL, version INTEGER NOT NULL
        )""")
        self.db.execute("""CREATE TABLE IF NOT EXISTS events (
            seq INTEGER PRIMARY KEY AUTOINCREMENT,
            task_id TEXT NOT NULL,
            request_id TEXT NOT NULL UNIQUE,
            from_state TEXT NOT NULL,
            to_state TEXT NOT NULL,
            version INTEGER NOT NULL,
            result TEXT NOT NULL
        )""")
        self.db.commit()

    def create(self, task_id):
        if not isinstance(task_id, str) or not task_id:
            raise ValueError("task_id must be a nonempty string")
        with self.db:
            self.db.execute("INSERT INTO tasks VALUES (?, 'PENDING', 0)", (task_id,))

    def state(self, task_id):
        row = self.db.execute("SELECT state, version FROM tasks WHERE task_id=?", (task_id,)).fetchone()
        return None if row is None else {"state": row[0], "version": row[1]}

    def transition(self, request_id, task_id, requested_state, verified_result=False, expected_version=None):
        if not isinstance(request_id, str) or not request_id:
            return {"allowed": False, "reason_code": "INVALID_REQUEST_ID"}
        if not isinstance(task_id, str) or not task_id:
            return {"allowed": False, "reason_code": "INVALID_TASK_ID"}
        with self.db:
            existing = self.db.execute("SELECT task_id, to_state, result FROM events WHERE request_id=?", (request_id,)).fetchone()
            if existing:
                if existing[0] != task_id or existing[1] != requested_state:
                    return {"allowed": False, "reason_code": "IDEMPOTENCY_CONFLICT"}
                return json.loads(existing[2])
            row = self.db.execute("SELECT state, version FROM tasks WHERE task_id=?", (task_id,)).fetchone()
            if row is None:
                return {"allowed": False, "reason_code": "TASK_NOT_FOUND"}
            state, version = row
            if expected_version is not None and (type(expected_version) is not int or expected_version != version):
                return {"allowed": False, "reason_code": "VERSION_CONFLICT"}
            decision = decide({"protocol_version": 1, "request_id": request_id, "task_id": task_id,
                               "operation": "transition", "current_state": state,
                               "requested_state": requested_state, "verified_result": verified_result})
            if not decision["allowed"]:
                return decision
            updated = self.db.execute("UPDATE tasks SET state=?, version=? WHERE task_id=? AND version=?",
                                      (requested_state, version + 1, task_id, version))
            if updated.rowcount != 1:
                return {"allowed": False, "reason_code": "VERSION_CONFLICT"}
            self.db.execute("INSERT INTO events (task_id, request_id, from_state, to_state, version, result) VALUES (?,?,?,?,?,?)",
                            (task_id, request_id, state, requested_state, version + 1, json.dumps(decision)))
            return decision

    def reconcile_interrupted(self):
        """Fail-closed startup reconciliation: mark stale active tasks FAILED.

        Tasks left RUNNING or VERIFYING by a previous process are never
        resumed or executed. Each change is recorded as a normal journal
        transition with a fresh request_id.
        """
        rows = self.db.execute(
            "SELECT task_id, state, version FROM tasks "
            "WHERE state IN ('RUNNING', 'VERIFYING') ORDER BY task_id").fetchall()
        reconciled = []
        for task_id, state, version in rows:
            result = self.transition(str(uuid.uuid4()), task_id, "FAILED",
                                     expected_version=version)
            if result.get("allowed"):
                reconciled.append({"task_id": task_id, "from_state": state})
        return {"reason_code": "INTERRUPTED_BY_RESTART",
                "reconciled": len(reconciled), "tasks": reconciled}

    def close(self):
        self.db.close()
