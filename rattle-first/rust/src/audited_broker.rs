//! Audited, non-executing proposal broker.
use crate::approval_broker::ApprovalBroker;
use crate::audit_log::AuditLog;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::Path;

pub struct AuditedBroker {
    broker: ApprovalBroker,
    audit: AuditLog,
    nonce_index: HashMap<String, (String, String)>,
}

impl AuditedBroker {
    pub fn new(
        db_path: &Path,
        clock: Option<Box<dyn Fn() -> f64>>,
        ttl_seconds: i64,
    ) -> Result<Self, String> {
        let broker = ApprovalBroker::new(clock, ttl_seconds)?;
        let audit = AuditLog::open(db_path)?;
        Ok(Self {
            broker,
            audit,
            nonce_index: HashMap::new(),
        })
    }

    pub fn submit(&mut self, envelope: &Value) -> Value {
        let result = self.broker.submit(envelope);
        if result.get("accepted") == Some(&Value::Bool(true)) {
            let Some(proposal) = envelope.get("proposal") else {
                return json!({"accepted": false, "reason_code": "INVALID_ENVELOPE"});
            };
            let task_id = proposal.get("task_id").and_then(Value::as_str).unwrap_or("");
            let digest = result.get("proposal_sha256").and_then(Value::as_str).unwrap_or("");
            let nonce = result.get("nonce").and_then(Value::as_str).unwrap_or("");
            self.nonce_index
                .insert(nonce.to_string(), (task_id.to_string(), digest.to_string()));
            let _ = self.audit.record(
                task_id,
                digest,
                "SUBMITTED",
                result.get("reason_code").and_then(Value::as_str).unwrap_or(""),
            );
        }
        result
    }

    pub fn consume(&mut self, nonce: &Value, proposal: &Value, approved: bool) -> Value {
        let result = self.broker.consume(nonce, proposal, approved);
        let identity = nonce
            .as_str()
            .and_then(|n| self.nonce_index.remove(n));
        if let Some((task_id, digest)) = identity {
            let code = result.get("reason_code").and_then(Value::as_str).unwrap_or("");
            let event = match code {
                "EXPIRED" => Some("EXPIRED"),
                "DENIED" => Some("DENIED"),
                "PROPOSAL_MISMATCH" => Some("MISMATCH"),
                "APPROVAL_RECORDED_NOT_EXECUTED" => Some("CONSUMED"),
                _ => None,
            };
            if let Some(event) = event {
                let _ = self.audit.record(&task_id, &digest, event, code);
            }
        }
        result
    }

    pub fn cancel(&mut self, nonce: &Value) -> bool {
        let result = self.broker.cancel(nonce);
        let identity = nonce
            .as_str()
            .and_then(|n| self.nonce_index.remove(n));
        if result {
            if let Some((task_id, digest)) = identity {
                let _ = self.audit.record(&task_id, &digest, "CANCELLED", "USER_CANCELLED");
            }
        }
        result
    }

    pub fn history(&self, task_id: &str) -> Vec<Value> {
        self.audit.list_events(task_id)
    }

    pub fn close(self) {
        self.audit.close();
    }
}
