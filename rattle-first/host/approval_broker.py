"""Single-process, in-memory proposal lifecycle. NO execution or authorization.

A planner can submit proposals; only a separate trusted UI integration
should be allowed to call consume(). This module does not establish identity.
"""
import secrets
import time
from proposal_protocol import prepare_proposal, verify_binding

class ApprovalBroker:
    def __init__(self, clock=None, ttl_seconds=60):
        if not 1 <= ttl_seconds <= 300:
            raise ValueError("invalid ttl")
        self.clock = clock or time.monotonic
        self.ttl_seconds = ttl_seconds
        self.pending = {}
        self.used_tasks = set()

    def submit(self, envelope):
        prepared = prepare_proposal(envelope)
        if not prepared["accepted"]:
            return prepared
        task_id = prepared["proposal"]["task_id"]
        if task_id in self.used_tasks:
            return {"accepted":False,"reason_code":"TASK_ALREADY_USED"}
        self.used_tasks.add(task_id)
        nonce = secrets.token_urlsafe(32)
        self.pending[nonce] = {"proposal":prepared["proposal"],
                               "digest":prepared["proposal_sha256"],
                               "expires_at":self.clock()+self.ttl_seconds}
        return {"accepted":True,"reason_code":"PENDING_USER_APPROVAL",
                "nonce":nonce,"proposal_sha256":prepared["proposal_sha256"]}

    def consume(self, nonce, proposal, *, approved=False):
        # This is an internal test seam; not an authenticated approval endpoint.
        if not isinstance(nonce,str):
            return {"authorized":False,"reason_code":"INVALID_NONCE"}
        record = self.pending.pop(nonce,None)
        if record is None:
            return {"authorized":False,"reason_code":"UNKNOWN_OR_USED_NONCE"}
        if self.clock() >= record["expires_at"]:
            return {"authorized":False,"reason_code":"EXPIRED"}
        if approved is not True:
            return {"authorized":False,"reason_code":"DENIED"}
        if not verify_binding({"accepted":True,"proposal_sha256":record["digest"]},proposal):
            return {"authorized":False,"reason_code":"PROPOSAL_MISMATCH"}
        return {"authorized":True,"reason_code":"APPROVAL_RECORDED_NOT_EXECUTED"}

    def cancel(self,nonce):
        if not isinstance(nonce,str):
            return False
        return self.pending.pop(nonce,None) is not None
