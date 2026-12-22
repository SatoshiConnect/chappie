//! Fail-closed reference state transition policy for CHAPPIE.
use serde_json::{json, Value};

pub const STATES: [&str; 6] = [
    "PENDING",
    "RUNNING",
    "VERIFYING",
    "FAILED",
    "COMPLETED",
    "CANCELLED",
];

pub fn transition_allowed(current: &str, requested: &str, verified_result: bool) -> bool {
    match (current, requested) {
        ("PENDING", "RUNNING") | ("PENDING", "CANCELLED") => true,
        ("RUNNING", "VERIFYING") | ("RUNNING", "FAILED") | ("RUNNING", "CANCELLED") => true,
        ("VERIFYING", "COMPLETED") => verified_result,
        ("VERIFYING", "FAILED") => true,
        ("FAILED", "PENDING") => true,
        _ => false,
    }
}

pub fn decide(request: &Value) -> Value {
    let Some(obj) = request.as_object() else {
        return json!({"allowed": false, "reason_code": "INVALID_REQUEST"});
    };
    let rid = obj.get("request_id").cloned().unwrap_or(Value::Null);
    let mut result = json!({"request_id": rid, "allowed": false});

    let protocol_ok = obj.get("protocol_version").and_then(Value::as_i64) == Some(1)
        && obj.get("protocol_version").map(|v| !v.is_boolean()).unwrap_or(false);
    let reason = if !protocol_ok || obj.get("operation").and_then(Value::as_str) != Some("transition") {
        "INVALID_PROTOCOL"
    } else if !obj
        .get("request_id")
        .and_then(Value::as_str)
        .map(|s| !s.is_empty())
        .unwrap_or(false)
    {
        "INVALID_REQUEST_ID"
    } else if !obj
        .get("task_id")
        .and_then(Value::as_str)
        .map(|s| !s.is_empty())
        .unwrap_or(false)
    {
        "INVALID_TASK_ID"
    } else {
        let current = obj.get("current_state").and_then(Value::as_str);
        let requested = obj.get("requested_state").and_then(Value::as_str);
        match (current, requested) {
            (Some(c), Some(r)) if STATES.contains(&c) && STATES.contains(&r) => {
                if !transition_allowed(c, r, false)
                    && !(r == "COMPLETED" && c == "VERIFYING")
                {
                    "TRANSITION_FORBIDDEN"
                } else if r == "COMPLETED" && c == "VERIFYING" {
                    if obj.get("verified_result") == Some(&Value::Bool(true)) {
                        "ALLOWED"
                    } else {
                        "VERIFICATION_REQUIRED"
                    }
                } else {
                    "ALLOWED"
                }
            }
            (Some(c), Some(r)) if c == "VERIFYING" && r == "COMPLETED" => "VERIFICATION_REQUIRED",
            _ => "INVALID_STATE",
        }
    };

    if reason == "ALLOWED" {
        result["allowed"] = Value::Bool(true);
        result["reason_code"] = json!("ALLOWED");
    } else {
        result["reason_code"] = json!(reason);
    }
    result
}
