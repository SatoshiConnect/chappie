//! Transactional, non-executing CHAPPIE proposal ledger.
//!
//! Decisions here are bookkeeping only; an approval bit is NOT proof of user
//! consent.
use crate::proposal_protocol::{prepare_proposal, verify_binding};
use crate::util::{now_seconds, random_hex};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::Path;
use std::time::Duration;

const TERMINAL_OR_RESULT_OK: [&str; 4] = ["DENIED", "EXPIRED", "CANCELLED", "RECORDED"];

pub fn valid_result_status(status: &str) -> bool {
    let mut chars = status.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !first.is_ascii_uppercase() {
        return false;
    }
    let rest: Vec<char> = chars.collect();
    if rest.len() > 63 {
        return false;
    }
    rest.iter()
        .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || *c == '_')
}

pub struct DurableBroker {
    clock: Box<dyn Fn() -> f64>,
    ttl: i64,
    conn: Connection,
}

impl DurableBroker {
    pub fn new(
        path: &Path,
        clock: Option<Box<dyn Fn() -> f64>>,
        ttl_seconds: i64,
    ) -> Result<Self, String> {
        if !(1..=300).contains(&ttl_seconds) {
            return Err("invalid TTL".to_string());
        }
        let conn = Connection::open(path).map_err(|e| e.to_string())?;
        conn.busy_timeout(Duration::from_millis(5000))
            .map_err(|e| e.to_string())?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS proposals(
                task_id TEXT PRIMARY KEY, nonce TEXT NOT NULL UNIQUE,
                digest TEXT NOT NULL, proposal TEXT NOT NULL,
                expires_at REAL NOT NULL, status TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS decisions(
                seq INTEGER PRIMARY KEY AUTOINCREMENT, task_id TEXT NOT NULL,
                status TEXT NOT NULL, recorded_at REAL NOT NULL);",
        )
        .map_err(|e| e.to_string())?;
        Ok(Self {
            clock: clock.unwrap_or_else(|| Box::new(now_seconds)),
            ttl: ttl_seconds,
            conn,
        })
    }

    fn transaction<T>(&self, callback: impl FnOnce() -> T) -> T {
        self.conn
            .execute_batch("BEGIN IMMEDIATE")
            .expect("begin immediate transaction");
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(callback));
        match outcome {
            Ok(value) => {
                self.conn.execute_batch("COMMIT").expect("commit transaction");
                value
            }
            Err(payload) => {
                let _ = self.conn.execute_batch("ROLLBACK");
                std::panic::resume_unwind(payload);
            }
        }
    }

    pub fn submit(&self, envelope: &Value) -> Value {
        let prepared = prepare_proposal(envelope);
        if prepared.get("accepted") != Some(&Value::Bool(true)) {
            return prepared;
        }
        let proposal = prepared.get("proposal").cloned().unwrap();
        let task_id = proposal.get("task_id").and_then(Value::as_str).unwrap_or("").to_string();
        let digest = prepared.get("proposal_sha256").and_then(Value::as_str).unwrap_or("").to_string();
        let nonce = random_hex(32);
        let expires_at = (self.clock)() + self.ttl as f64;
        let stored_proposal = serde_json::to_string(&proposal).unwrap_or_else(|_| "{}".to_string());
        self.transaction(|| {
            let exists: Option<i64> = self
                .conn
                .query_row(
                    "SELECT 1 FROM proposals WHERE task_id=?",
                    params![task_id],
                    |row| row.get(0),
                )
                .optional()
                .unwrap_or(None);
            if exists.is_some() {
                return json!({"accepted": false, "reason_code": "TASK_ALREADY_USED"});
            }
            if self
                .conn
                .execute(
                    "INSERT INTO proposals VALUES (?,?,?,?,?,?)",
                    params![task_id, nonce, digest, stored_proposal, expires_at, "PENDING"],
                )
                .is_err()
            {
                return json!({"accepted": false, "reason_code": "STORAGE_ERROR"});
            }
            if self
                .conn
                .execute(
                    "INSERT INTO decisions(task_id,status,recorded_at) VALUES (?,?,?)",
                    params![task_id, "SUBMITTED", (self.clock)()],
                )
                .is_err()
            {
                return json!({"accepted": false, "reason_code": "STORAGE_ERROR"});
            }
            json!({
                "accepted": true,
                "reason_code": "PENDING_USER_APPROVAL",
                "nonce": nonce,
                "proposal_sha256": digest
            })
        })
    }

    /// Bookkeeping only: a future trusted UI must authenticate the user.
    pub fn decide(&self, nonce: &Value, proposal: &Value, decision: &str) -> Value {
        let Some(nonce_str) = nonce.as_str() else {
            return json!({"recorded": false, "reason_code": "INVALID_NONCE"});
        };
        if nonce_str.is_empty() {
            return json!({"recorded": false, "reason_code": "INVALID_NONCE"});
        }
        if !matches!(decision, "deny" | "cancel" | "record") {
            return json!({"recorded": false, "reason_code": "INVALID_DECISION"});
        }
        self.transaction(|| {
            let row: Option<(String, String, f64, String)> = self
                .conn
                .query_row(
                    "SELECT task_id,digest,expires_at,status FROM proposals WHERE nonce=?",
                    params![nonce_str],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
                )
                .optional()
                .unwrap_or(None);
            let Some((task_id, digest, expires_at, status)) = row else {
                return json!({"recorded": false, "reason_code": "UNKNOWN_OR_USED_NONCE"});
            };
            if status != "PENDING" {
                return json!({"recorded": false, "reason_code": "UNKNOWN_OR_USED_NONCE"});
            }
            let new_status = if (self.clock)() >= expires_at {
                "EXPIRED"
            } else {
                let prepared = json!({"accepted": true, "proposal_sha256": digest});
                if !verify_binding(&prepared, proposal) {
                    "MISMATCH"
                } else {
                    match decision {
                        "deny" => "DENIED",
                        "cancel" => "CANCELLED",
                        _ => "RECORDED",
                    }
                }
            };
            if self
                .conn
                .execute(
                    "UPDATE proposals SET status=? WHERE nonce=? AND status='PENDING'",
                    params![new_status, nonce_str],
                )
                .is_err()
            {
                return json!({"recorded": false, "reason_code": "STORAGE_ERROR"});
            }
            if self
                .conn
                .execute(
                    "INSERT INTO decisions(task_id,status,recorded_at) VALUES (?,?,?)",
                    params![task_id, new_status, (self.clock)()],
                )
                .is_err()
            {
                return json!({"recorded": false, "reason_code": "STORAGE_ERROR"});
            }
            json!({"recorded": new_status == "RECORDED", "reason_code": new_status})
        })
    }

    /// Append a post-decision lifecycle event (execution or verification).
    /// Does not change proposal status and does not authorize anything.
    pub fn record_result(&self, task_id: &str, status: &str) -> Value {
        if task_id.is_empty() {
            return json!({"recorded": false, "reason_code": "INVALID_TASK_ID"});
        }
        if !valid_result_status(status) {
            return json!({"recorded": false, "reason_code": "INVALID_STATUS"});
        }
        self.transaction(|| {
            let exists: Option<i64> = self
                .conn
                .query_row(
                    "SELECT 1 FROM proposals WHERE task_id=?",
                    params![task_id],
                    |row| row.get(0),
                )
                .optional()
                .unwrap_or(None);
            if exists.is_none() {
                return json!({"recorded": false, "reason_code": "UNKNOWN_TASK"});
            }
            if self
                .conn
                .execute(
                    "INSERT INTO decisions(task_id,status,recorded_at) VALUES (?,?,?)",
                    params![task_id, status, (self.clock)()],
                )
                .is_err()
            {
                return json!({"recorded": false, "reason_code": "STORAGE_ERROR"});
            }
            json!({"recorded": true, "reason_code": status})
        })
    }

    pub fn history(&self, task_id: &str) -> Vec<String> {
        let Ok(mut stmt) = self.conn.prepare(
            "SELECT status FROM decisions WHERE task_id=? ORDER BY seq",
        ) else {
            return Vec::new();
        };
        let rows = stmt.query_map(params![task_id], |row| row.get::<_, String>(0));
        rows.map(|iter| iter.filter_map(Result::ok).collect())
            .unwrap_or_default()
    }

    pub fn pending(&self) -> Vec<String> {
        let Ok(mut stmt) = self.conn.prepare(
            "SELECT task_id FROM proposals WHERE status='PENDING' ORDER BY task_id",
        ) else {
            return Vec::new();
        };
        let rows = stmt.query_map([], |row| row.get::<_, String>(0));
        rows.map(|iter| iter.filter_map(Result::ok).collect())
            .unwrap_or_default()
    }

    /// Fail-closed startup reconciliation for durable proposal records.
    pub fn invalidate_pending(&self) -> Value {
        let clock = &self.clock;
        let ttl = self.ttl;
        let _ = ttl;
        self.transaction(|| {
            let task_ids: Vec<String> = {
                let Ok(mut stmt) = self.conn.prepare(
                    "SELECT task_id FROM proposals WHERE status='PENDING' ORDER BY task_id",
                ) else {
                    return json!({"invalidated": 0, "task_ids": []});
                };
                let rows = stmt.query_map([], |row| row.get::<_, String>(0));
                rows.map(|iter| iter.filter_map(Result::ok).collect())
                    .unwrap_or_default()
            };
            for task_id in &task_ids {
                if self
                    .conn
                    .execute(
                        "UPDATE proposals SET status='CANCELLED' WHERE task_id=? AND status='PENDING'",
                        params![task_id],
                    )
                    .is_err()
                {
                    return json!({"invalidated": 0, "task_ids": []});
                }
                if self
                    .conn
                    .execute(
                        "INSERT INTO decisions(task_id,status,recorded_at) VALUES (?,?,?)",
                        params![task_id, "CANCELLED", (clock)()],
                    )
                    .is_err()
                {
                    return json!({"invalidated": 0, "task_ids": []});
                }
            }
            json!({"invalidated": task_ids.len(), "task_ids": task_ids})
        })
    }

    /// Close is a no-op; the connection closes on drop.
    pub fn close(self) {}
}

#[allow(dead_code)]
fn _terminal_statuses() -> HashSet<&'static str> {
    TERMINAL_OR_RESULT_OK.into_iter().collect()
}
