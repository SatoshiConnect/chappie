"""Persistent experience memory for Mission 1.

Stores the outcome of real task results, including failures and unverified
results. Experience is a record, not an approval or an instruction. Nothing
here can execute or authorize an action.
"""
import re
import sqlite3
import time

RESULT_PATTERN = re.compile(r"^[A-Z][A-Z0-9_]{0,63}$")


def _target(request):
    if not isinstance(request, dict):
        return None
    value = request.get("app") if request.get("action") == "open_app" else request.get("url")
    return value if isinstance(value, str) else None


def lesson_for(request, result):
    """Build a short, factual lesson from a task result."""
    target = _target(request) or "the target"
    state = result.get("state")
    code = result.get("reason_code")
    if state == "COMPLETED" and code == "VERIFIED_APP_RUNNING":
        return f"Verified: {target} was not running before launch and is running after user approval."
    if code == "USER_DENIED":
        return f"User denied the request to open {target}. Do not retry automatically."
    if code == "MACOS_REQUIRED":
        return "The host is not macOS. Local app control is unavailable."
    if code == "APPROVAL_UNAVAILABLE":
        return "The approval dialog was unavailable. Nothing executed."
    if code == "APPROVAL_OR_EXECUTION_ERROR":
        return "Approval failed with an error. Nothing is verified as executed."
    if code == "EXPIRED":
        return "Approval expired before it was recorded. Nothing executed."
    if code == "REQUEST_CHANGED":
        return "The request changed during approval. Nothing executed."
    if code == "EXECUTION_FAILED":
        return f"The launch command for {target} did not succeed."
    if code == "VERIFICATION_FAILED_APP_NOT_RUNNING":
        return f"{target} was not running after the launch command. Treat the launch as failed."
    if code == "VERIFICATION_UNAVAILABLE":
        return f"Could not verify whether {target} is running. Treat the result as unverified."
    if code == "VERIFICATION_INCONCLUSIVE_ALREADY_RUNNING":
        return f"{target} was already running before launch. The result is inconclusive."
    if code == "VERIFICATION_ERROR":
        return f"The process probe failed after launch. Treat the result for {target} as failed."
    return f"Task ended with state {state} and reason {code}."


class ExperienceStore:
    """SQLite experience log. Uses the same database file as the local agent."""

    def __init__(self, path):
        self.path = str(path)
        self.db = sqlite3.connect(self.path, timeout=5, isolation_level=None)
        self.db.execute("PRAGMA busy_timeout=5000")
        self.db.execute("""CREATE TABLE IF NOT EXISTS experiences (
            seq INTEGER PRIMARY KEY AUTOINCREMENT,
            task_id TEXT NOT NULL UNIQUE,
            command TEXT,
            action TEXT NOT NULL,
            target TEXT,
            state TEXT NOT NULL,
            ok INTEGER NOT NULL,
            reason_code TEXT NOT NULL,
            lesson TEXT NOT NULL,
            recorded_at REAL NOT NULL
        )""")

    def record(self, task_id, request, result, *, command=None, recorded_at=None):
        if not isinstance(task_id, str) or not task_id or len(task_id) > 128:
            raise ValueError("invalid task_id")
        if not isinstance(request, dict):
            raise ValueError("invalid request")
        if not isinstance(result, dict):
            raise ValueError("invalid result")
        state = result.get("state")
        code = result.get("reason_code")
        if not isinstance(state, str) or not state:
            raise ValueError("result has no state")
        if not isinstance(code, str) or not RESULT_PATTERN.fullmatch(code):
            raise ValueError("result has no valid reason code")
        if command is not None and not isinstance(command, str):
            raise ValueError("invalid command")
        lesson = lesson_for(request, result)
        when = time.time() if recorded_at is None else recorded_at
        try:
            self.db.execute(
                "INSERT INTO experiences "
                "(task_id, command, action, target, state, ok, reason_code, lesson, recorded_at) "
                "VALUES (?,?,?,?,?,?,?,?,?)",
                (task_id, command, str(request.get("action")), _target(request),
                 state, 1 if result.get("ok") is True else 0, code, lesson, when))
        except sqlite3.IntegrityError:
            return {"recorded": False, "reason_code": "EXPERIENCE_EXISTS"}
        return {"recorded": True, "task_id": task_id, "lesson": lesson}

    def recent(self, limit=20):
        if type(limit) is not int or not 1 <= limit <= 100:
            raise ValueError("invalid limit")
        rows = self.db.execute(
            "SELECT seq, task_id, command, action, target, state, ok, reason_code, "
            "lesson, recorded_at FROM experiences ORDER BY seq DESC LIMIT ?",
            (limit,)).fetchall()
        return [{
            "seq": row[0], "task_id": row[1], "command": row[2],
            "action": row[3], "target": row[4], "state": row[5],
            "ok": bool(row[6]), "reason_code": row[7], "lesson": row[8],
            "recorded_at": row[9],
        } for row in rows]

    def close(self):
        self.db.close()
