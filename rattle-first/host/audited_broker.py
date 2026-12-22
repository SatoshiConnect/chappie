"""Audited, non-executing proposal broker.

No remote interface, no user authentication and no tool execution.
Audit records are persisted, pending approvals are intentionally volatile.
"""
from approval_broker import ApprovalBroker
from audit_log import AuditLog

class AuditedBroker:
    def __init__(self, db_path, clock=None, ttl_seconds=60):
        self.broker = ApprovalBroker(clock=clock, ttl_seconds=ttl_seconds)
        self.audit = AuditLog(db_path)
        self.nonce_index = {}

    def submit(self, envelope):
        result = self.broker.submit(envelope)
        if result.get("accepted") is True:
            proposal = envelope["proposal"]
            nonce = result["nonce"]
            self.nonce_index[nonce] = (proposal["task_id"], result["proposal_sha256"])
            self.audit.record(proposal["task_id"], result["proposal_sha256"],
                              "SUBMITTED", result["reason_code"])
        return result

    def consume(self, nonce, proposal, *, approved=False):
        # Only call from a future trusted local UI. Not a security boundary.
        result = self.broker.consume(nonce, proposal, approved=approved)
        identity = self.nonce_index.pop(nonce, None) if isinstance(nonce, str) else None
        if identity:
            task_id, digest = identity
            code = result["reason_code"]
            event = {
                "EXPIRED": "EXPIRED",
                "DENIED": "DENIED",
                "PROPOSAL_MISMATCH": "MISMATCH",
                "APPROVAL_RECORDED_NOT_EXECUTED": "CONSUMED",
            }.get(code)
            if event:
                self.audit.record(task_id, digest, event, code)
        return result

    def cancel(self, nonce):
        result = self.broker.cancel(nonce)
        identity = self.nonce_index.pop(nonce, None) if isinstance(nonce, str) else None
        if result and identity:
            self.audit.record(identity[0], identity[1], "CANCELLED", "USER_CANCELLED")
        return result

    def history(self, task_id):
        return self.audit.list_events(task_id)

    def close(self):
        self.audit.close()
