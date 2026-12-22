"""Fail-closed reference state transition policy for CHAPPIE."""
import json
import sys

TRANSITIONS = {
    "PENDING": {"RUNNING", "CANCELLED"},
    "RUNNING": {"VERIFYING", "FAILED", "CANCELLED"},
    "VERIFYING": {"COMPLETED", "FAILED"},
    "FAILED": {"PENDING"},
    "COMPLETED": set(),
    "CANCELLED": set(),
}

def decide(request):
    if not isinstance(request, dict):
        return {"allowed": False, "reason_code": "INVALID_REQUEST"}
    rid = request.get("request_id")
    result = {"request_id": rid, "allowed": False}
    if type(request.get("protocol_version")) is not int or request["protocol_version"] != 1 or request.get("operation") != "transition":
        result["reason_code"] = "INVALID_PROTOCOL"
    elif not isinstance(rid, str) or not rid:
        result["reason_code"] = "INVALID_REQUEST_ID"
    elif not isinstance(request.get("task_id"), str) or not request["task_id"]:
        result["reason_code"] = "INVALID_TASK_ID"
    elif not isinstance(request.get("current_state"), str) or not isinstance(request.get("requested_state"), str):
        result["reason_code"] = "INVALID_STATE"
    elif request["current_state"] not in TRANSITIONS or request["requested_state"] not in TRANSITIONS:
        result["reason_code"] = "INVALID_STATE"
    elif request["requested_state"] not in TRANSITIONS[request["current_state"]]:
        result["reason_code"] = "TRANSITION_FORBIDDEN"
    elif request["requested_state"] == "COMPLETED" and request.get("verified_result") is not True:
        result["reason_code"] = "VERIFICATION_REQUIRED"
    else:
        result.update(allowed=True, reason_code="ALLOWED")
    return result

if __name__ == "__main__":
    for line in sys.stdin:
        try:
            print(json.dumps(decide(json.loads(line)), ensure_ascii=False), flush=True)
        except (ValueError, TypeError):
            print(json.dumps({"allowed": False, "reason_code": "INVALID_JSON"}), flush=True)
