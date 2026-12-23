//! Fail-closed tool proposal gateway. Validates and normalizes only.
use crate::local_control::{action_fields, all_allowed_fields, classify};
use crate::risk::risk_tier_name;
use serde_json::{json, Map, Value};
use std::collections::HashSet;

pub const MAX_PROPOSAL_BYTES: usize = 4096;

pub fn normalize_proposal(payload: &Value) -> Value {
    let Some(obj) = payload.as_object() else {
        return json!({"accepted": false, "reason_code": "INVALID_PROPOSAL"});
    };
    let allowed = all_allowed_fields();
    if obj.keys().any(|k| !allowed.contains(k.as_str())) {
        return json!({"accepted": false, "reason_code": "UNKNOWN_FIELDS"});
    }
    let encoded = match serde_json::to_string(payload) {
        Ok(s) => s,
        Err(_) => return json!({"accepted": false, "reason_code": "INVALID_PROPOSAL"}),
    };
    if encoded.as_bytes().len() > MAX_PROPOSAL_BYTES {
        return json!({"accepted": false, "reason_code": "PROPOSAL_TOO_LARGE"});
    }
    let task_ok = obj
        .get("task_id")
        .and_then(Value::as_str)
        .map(|s| !s.trim().is_empty() && s.chars().count() <= 128)
        .unwrap_or(false);
    if !task_ok {
        return json!({"accepted": false, "reason_code": "INVALID_TASK_ID"});
    }
    let Some(action) = obj.get("action").and_then(Value::as_str) else {
        return json!({"accepted": false, "reason_code": "ACTION_NOT_ALLOWED"});
    };
    let Some(fields) = action_fields(action) else {
        return json!({"accepted": false, "reason_code": "ACTION_NOT_ALLOWED"});
    };
    let field_set: HashSet<&str> = fields.iter().copied().collect();
    let keys: HashSet<&str> = obj.keys().map(|k| k.as_str()).collect();
    if keys != field_set {
        return json!({"accepted": false, "reason_code": "INVALID_FIELDS"});
    }
    let classification = classify(payload);
    if classification != "APPROVAL_REQUIRED" {
        return json!({"accepted": false, "reason_code": classification});
    }
    let mut proposal = Map::new();
    let mut sorted_fields: Vec<&str> = fields.to_vec();
    sorted_fields.sort_unstable();
    for field in sorted_fields {
        proposal.insert(field.to_string(), obj.get(field).unwrap().clone());
    }
    json!({
        "accepted": true,
        "reason_code": "REQUIRES_LOCAL_USER_APPROVAL",
        "risk_tier": risk_tier_name(action).unwrap_or("UNKNOWN"),
        "proposal": Value::Object(proposal)
    })
}
