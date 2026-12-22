"""Fail-closed tool proposal gateway for future nanobot/LibreChat adapters.

This module only validates and normalizes proposals. It never executes tools.
Do not treat a proposal as an approval. Execution stays in local_agent.py.
"""
import json
from local_control import ACTION_FIELDS, ALLOWED_FIELDS, classify

MAX_PROPOSAL_BYTES = 4096

def normalize_proposal(payload):
    if not isinstance(payload, dict):
        return {"accepted": False, "reason_code": "INVALID_PROPOSAL"}
    if set(payload) - ALLOWED_FIELDS:
        return {"accepted": False, "reason_code": "UNKNOWN_FIELDS"}
    try:
        encoded = json.dumps(payload, ensure_ascii=False, allow_nan=False)
    except (TypeError, ValueError):
        return {"accepted": False, "reason_code": "INVALID_PROPOSAL"}
    if len(encoded.encode("utf-8")) > MAX_PROPOSAL_BYTES:
        return {"accepted": False, "reason_code": "PROPOSAL_TOO_LARGE"}
    task_id = payload.get("task_id")
    if not isinstance(task_id, str) or not task_id.strip() or len(task_id) > 128:
        return {"accepted": False, "reason_code": "INVALID_TASK_ID"}
    action = payload.get("action")
    fields = ACTION_FIELDS.get(action)
    if fields is None:
        return {"accepted": False, "reason_code": "ACTION_NOT_ALLOWED"}
    if set(payload) != fields:
        return {"accepted": False, "reason_code": "INVALID_FIELDS"}
    classification = classify(payload)
    if classification != "APPROVAL_REQUIRED":
        return {"accepted": False, "reason_code": classification}
    return {"accepted": True, "reason_code": "REQUIRES_LOCAL_USER_APPROVAL",
            "proposal": {key: payload[key] for key in sorted(fields)}}

def main():
    import sys
    for line in sys.stdin:
        try:
            proposal = json.loads(line)
            result = normalize_proposal(proposal)
        except (ValueError, TypeError):
            result = {"accepted": False, "reason_code": "INVALID_JSON"}
        print(json.dumps(result, ensure_ascii=False), flush=True)

if __name__ == "__main__":
    main()
