"""Transactional, non-executing CHAPPIE proposal ledger.

No OS actions, model access, or user authentication. Decisions here are
bookkeeping only; an approval bit is NOT proof of user consent.
"""
import json
import re
import secrets
import sqlite3
import time
from proposal_protocol import prepare_proposal, verify_binding

TERMINAL = {"DENIED", "EXPIRED", "CANCELLED", "RECORDED"}
RESULT_PATTERN = re.compile(r"^[A-Z][A-Z0-9_]{0,63}$")
class DurableBroker:
    def __init__(self, path, clock=None, ttl_seconds=60):
        if type(ttl_seconds) is not int or not 1 <= ttl_seconds <= 300:
            raise ValueError("invalid TTL")
        self.clock = clock or time.time
        self.ttl = ttl_seconds
        self.db = sqlite3.connect(str(path), timeout=5, isolation_level=None)
        self.db.execute("PRAGMA busy_timeout=5000")
        self.db.execute("""CREATE TABLE IF NOT EXISTS proposals(
            task_id TEXT PRIMARY KEY, nonce TEXT NOT NULL UNIQUE,
            digest TEXT NOT NULL, proposal TEXT NOT NULL,
            expires_at REAL NOT NULL, status TEXT NOT NULL)""")
        self.db.execute("""CREATE TABLE IF NOT EXISTS decisions(
            seq INTEGER PRIMARY KEY AUTOINCREMENT, task_id TEXT NOT NULL,
            status TEXT NOT NULL, recorded_at REAL NOT NULL)""")

    def _transaction(self, callback):
        self.db.execute("BEGIN IMMEDIATE")
        try:
            result = callback()
            self.db.execute("COMMIT")
            return result
        except BaseException:
            self.db.execute("ROLLBACK")
            raise

    def submit(self, envelope):
        prepared = prepare_proposal(envelope)
        if not prepared["accepted"]:
            return prepared
        proposal = prepared["proposal"]
        nonce = secrets.token_urlsafe(32)
        def write():
            if self.db.execute("SELECT 1 FROM proposals WHERE task_id=?",
                               (proposal["task_id"],)).fetchone():
                return {"accepted":False,"reason_code":"TASK_ALREADY_USED"}
            self.db.execute("INSERT INTO proposals VALUES (?,?,?,?,?,?)",
                            (proposal["task_id"],nonce,prepared["proposal_sha256"],
                             json.dumps(proposal,sort_keys=True),self.clock()+self.ttl,"PENDING"))
            self.db.execute("INSERT INTO decisions(task_id,status,recorded_at) VALUES (?,?,?)",
                            (proposal["task_id"],"SUBMITTED",self.clock()))
            return {"accepted":True,"reason_code":"PENDING_USER_APPROVAL",
                    "nonce":nonce,"proposal_sha256":prepared["proposal_sha256"]}
        return self._transaction(write)

    def decide(self, nonce, proposal, decision):
        # Only bookkeeping: a future trusted UI must authenticate the user.
        if not isinstance(nonce,str) or not nonce:
            return {"recorded":False,"reason_code":"INVALID_NONCE"}
        if decision not in ("deny","cancel","record"):
            return {"recorded":False,"reason_code":"INVALID_DECISION"}
        def write():
            row=self.db.execute("SELECT task_id,digest,expires_at,status FROM proposals WHERE nonce=?",
                                (nonce,)).fetchone()
            if row is None or row[3] != "PENDING":
                return {"recorded":False,"reason_code":"UNKNOWN_OR_USED_NONCE"}
            task_id,digest,expires_at,_=row
            if self.clock() >= expires_at:
                status="EXPIRED"
            elif not verify_binding({"accepted":True,"proposal_sha256":digest},proposal):
                status="MISMATCH"
            else:
                status={"deny":"DENIED","cancel":"CANCELLED","record":"RECORDED"}[decision]
            self.db.execute("UPDATE proposals SET status=? WHERE nonce=? AND status='PENDING'",(status,nonce))
            self.db.execute("INSERT INTO decisions(task_id,status,recorded_at) VALUES (?,?,?)",
                            (task_id,status,self.clock()))
            return {"recorded":status=="RECORDED","reason_code":status}
        return self._transaction(write)

    def record_result(self, task_id, status):
        """Append a post-decision lifecycle event (execution or verification).

        Does not change proposal status and does not authorize anything.
        """
        if not isinstance(task_id, str) or not task_id:
            return {"recorded": False, "reason_code": "INVALID_TASK_ID"}
        if not isinstance(status, str) or not RESULT_PATTERN.fullmatch(status):
            return {"recorded": False, "reason_code": "INVALID_STATUS"}
        def write():
            if not self.db.execute("SELECT 1 FROM proposals WHERE task_id=?",
                                   (task_id,)).fetchone():
                return {"recorded": False, "reason_code": "UNKNOWN_TASK"}
            self.db.execute(
                "INSERT INTO decisions(task_id,status,recorded_at) VALUES (?,?,?)",
                (task_id, status, self.clock()))
            return {"recorded": True, "reason_code": status}
        return self._transaction(write)

    def history(self, task_id):
        return [r[0] for r in self.db.execute(
            "SELECT status FROM decisions WHERE task_id=? ORDER BY seq",(task_id,))]

    def pending(self):
        return [r[0] for r in self.db.execute(
            "SELECT task_id FROM proposals WHERE status='PENDING' ORDER BY task_id")]

    def close(self):
        self.db.close()
