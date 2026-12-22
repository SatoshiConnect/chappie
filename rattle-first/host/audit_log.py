"""Append-only SQLite audit records for non-executing proposal decisions.

No approval authority or tool execution is provided by this module.
"""
import json
import sqlite3
import time

class AuditLog:
    def __init__(self, path):
        self.db = sqlite3.connect(str(path), timeout=5)
        self.db.execute("PRAGMA busy_timeout=5000")
        self.db.execute("""CREATE TABLE IF NOT EXISTS audit (
            seq INTEGER PRIMARY KEY AUTOINCREMENT,
            created_ns INTEGER NOT NULL,
            task_id TEXT NOT NULL,
            proposal_sha256 TEXT NOT NULL,
            event TEXT NOT NULL,
            reason_code TEXT NOT NULL
        )""")
        self.db.commit()

    def record(self, task_id, digest, event, reason):
        if not all(isinstance(x, str) and x for x in (task_id,digest,event,reason)):
            raise ValueError("invalid audit record")
        if event not in {"SUBMITTED","DENIED","EXPIRED","CANCELLED","CONSUMED","MISMATCH"}:
            raise ValueError("invalid event")
        with self.db:
            cursor = self.db.execute(
                "INSERT INTO audit(created_ns,task_id,proposal_sha256,event,reason_code) VALUES (?,?,?,?,?)",
                (time.time_ns(),task_id,digest,event,reason))
        return cursor.lastrowid

    def list_events(self, task_id):
        return [{"seq":seq,"event":event,"reason_code":reason}
                for seq,event,reason in self.db.execute(
                    "SELECT seq,event,reason_code FROM audit WHERE task_id=? ORDER BY seq",(task_id,))]

    def close(self):
        self.db.close()
