//! Proposal protocol v1: validation and canonical digest; no execution.
use crate::tool_gateway::normalize_proposal;
use crate::util::{canonical_json, sha256_hex};
use serde_json::{json, Value};
use std::collections::HashSet;

pub const PROTOCOL_VERSION: i64 = 1;

pub fn valid_task_id(task_id: &str) -> bool {
    let mut chars = task_id.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !first.is_ascii_alphanumeric() {
        return false;
    }
    let rest: Vec<char> = chars.collect();
    if rest.len() > 127 {
        return false;
    }
    rest.iter()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | ':' | '-'))
}

pub fn prepare_proposal(raw: &Value) -> Value {
    let Some(obj) = raw.as_object() else {
        return json!({"accepted": false, "reason_code": "INVALID_ENVELOPE"});
    };
    let keys: HashSet<&str> = obj.keys().map(|k| k.as_str()).collect();
    if keys != HashSet::from(["protocol_version", "proposal"]) {
        return json!({"accepted": false, "reason_code": "INVALID_ENVELOPE"});
    }
    let version = obj.get("protocol_version");
    if version.and_then(Value::as_i64) != Some(PROTOCOL_VERSION)
        || version.map(Value::is_boolean).unwrap_or(true)
    {
        return json!({"accepted": false, "reason_code": "INVALID_PROTOCOL"});
    }
    let normalized = normalize_proposal(obj.get("proposal").unwrap());
    if normalized.get("accepted") != Some(&Value::Bool(true)) {
        return normalized;
    }
    let proposal = normalized.get("proposal").cloned().unwrap();
    let task_id = proposal.get("task_id").and_then(Value::as_str).unwrap_or("");
    if !valid_task_id(task_id) {
        return json!({"accepted": false, "reason_code": "INVALID_TASK_ID"});
    }
    let digest = sha256_hex(canonical_json(&proposal).as_bytes());
    json!({
        "accepted": true,
        "reason_code": "REQUIRES_LOCAL_USER_APPROVAL",
        "protocol_version": PROTOCOL_VERSION,
        "proposal": proposal,
        "proposal_sha256": digest
    })
}

pub fn verify_binding(prepared: &Value, proposal: &Value) -> bool {
    let Some(obj) = prepared.as_object() else {
        return false;
    };
    if obj.get("accepted") != Some(&Value::Bool(true)) {
        return false;
    }
    let candidate = prepare_proposal(&json!({"protocol_version": PROTOCOL_VERSION, "proposal": proposal}));
    candidate.get("accepted") == Some(&Value::Bool(true))
        && candidate.get("proposal_sha256") == obj.get("proposal_sha256")
}
