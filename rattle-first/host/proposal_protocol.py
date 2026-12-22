"""Proposal protocol v1: validation and canonical digest; no execution."""
import hashlib
import json
import re
from tool_gateway import normalize_proposal

PROTOCOL_VERSION = 1
TASK_PATTERN = re.compile(r"^[A-Za-z0-9][A-Za-z0-9_.:-]{0,127}$")

def canonical_json(value):
    return json.dumps(value, ensure_ascii=False, sort_keys=True,
                      separators=(",", ":"), allow_nan=False)

def prepare_proposal(raw):
    if not isinstance(raw, dict) or set(raw) != {"protocol_version", "proposal"}:
        return {"accepted": False, "reason_code": "INVALID_ENVELOPE"}
    if type(raw["protocol_version"]) is not int or raw["protocol_version"] != PROTOCOL_VERSION:
        return {"accepted": False, "reason_code": "INVALID_PROTOCOL"}
    result = normalize_proposal(raw["proposal"])
    if not result["accepted"]:
        return result
    proposal = result["proposal"]
    if not TASK_PATTERN.fullmatch(proposal["task_id"]):
        return {"accepted": False, "reason_code": "INVALID_TASK_ID"}
    digest = hashlib.sha256(canonical_json(proposal).encode("utf-8")).hexdigest()
    return {"accepted": True, "reason_code": "REQUIRES_LOCAL_USER_APPROVAL",
            "protocol_version": PROTOCOL_VERSION, "proposal": proposal,
            "proposal_sha256": digest}

def verify_binding(prepared, proposal):
    if not isinstance(prepared, dict) or prepared.get("accepted") is not True:
        return False
    candidate = prepare_proposal({"protocol_version": PROTOCOL_VERSION, "proposal": proposal})
    return candidate.get("accepted") is True and candidate.get("proposal_sha256") == prepared.get("proposal_sha256")

def main():
    import sys
    for line in sys.stdin:
        try:
            print(canonical_json(prepare_proposal(json.loads(line))), flush=True)
        except (ValueError, TypeError):
            print(canonical_json({"accepted": False, "reason_code": "INVALID_JSON"}), flush=True)

if __name__ == "__main__":
    main()
