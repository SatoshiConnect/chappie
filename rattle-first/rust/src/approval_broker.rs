//! Single-process, in-memory proposal lifecycle. NO execution or authorization.
use crate::proposal_protocol::{prepare_proposal, verify_binding};
use crate::util::{now_seconds, random_hex};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

struct Pending {
    proposal: Value,
    digest: String,
    expires_at: f64,
}

pub struct ApprovalBroker {
    clock: Box<dyn Fn() -> f64>,
    ttl_seconds: i64,
    pending: HashMap<String, Pending>,
    used_tasks: HashSet<String>,
}

impl ApprovalBroker {
    pub fn new(clock: Option<Box<dyn Fn() -> f64>>, ttl_seconds: i64) -> Result<Self, String> {
        if !(1..=300).contains(&ttl_seconds) {
            return Err("invalid ttl".to_string());
        }
        Ok(Self {
            clock: clock.unwrap_or_else(|| Box::new(now_seconds)),
            ttl_seconds,
            pending: HashMap::new(),
            used_tasks: HashSet::new(),
        })
    }

    pub fn submit(&mut self, envelope: &Value) -> Value {
        let prepared = prepare_proposal(envelope);
        if prepared.get("accepted") != Some(&Value::Bool(true)) {
            return prepared;
        }
        let proposal = prepared.get("proposal").cloned().unwrap();
        let task_id = proposal
            .get("task_id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if self.used_tasks.contains(&task_id) {
            return json!({"accepted": false, "reason_code": "TASK_ALREADY_USED"});
        }
        self.used_tasks.insert(task_id);
        let nonce = random_hex(32);
        let digest = prepared
            .get("proposal_sha256")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        self.pending.insert(
            nonce.clone(),
            Pending {
                proposal,
                digest: digest.clone(),
                expires_at: (self.clock)() + self.ttl_seconds as f64,
            },
        );
        json!({
            "accepted": true,
            "reason_code": "PENDING_USER_APPROVAL",
            "nonce": nonce,
            "proposal_sha256": digest
        })
    }

    /// Internal test seam; not an authenticated approval endpoint.
    pub fn consume(&mut self, nonce: &Value, proposal: &Value, approved: bool) -> Value {
        let Some(nonce_str) = nonce.as_str() else {
            return json!({"authorized": false, "reason_code": "INVALID_NONCE"});
        };
        let Some(record) = self.pending.remove(nonce_str) else {
            return json!({"authorized": false, "reason_code": "UNKNOWN_OR_USED_NONCE"});
        };
        if (self.clock)() >= record.expires_at {
            return json!({"authorized": false, "reason_code": "EXPIRED"});
        }
        if !approved {
            return json!({"authorized": false, "reason_code": "DENIED"});
        }
        let prepared = json!({"accepted": true, "proposal_sha256": record.digest});
        if !verify_binding(&prepared, proposal) {
            return json!({"authorized": false, "reason_code": "PROPOSAL_MISMATCH"});
        }
        let _ = record.proposal;
        json!({"authorized": true, "reason_code": "APPROVAL_RECORDED_NOT_EXECUTED"})
    }

    pub fn cancel(&mut self, nonce: &Value) -> bool {
        match nonce.as_str() {
            Some(n) => self.pending.remove(n).is_some(),
            None => false,
        }
    }
}
