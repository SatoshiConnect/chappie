//! Append-only SQLite audit records for non-executing proposal decisions.
use crate::util::unix_nanos;
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use std::path::Path;
use std::time::Duration;

const EVENTS: [&str; 6] = ["SUBMITTED", "DENIED", "EXPIRED", "CANCELLED", "CONSUMED", "MISMATCH"];

pub struct AuditLog {
    conn: Connection,
}

impl AuditLog {
    pub fn open(path: &Path) -> Result<Self, String> {
        let conn = Connection::open(path).map_err(|e| e.to_string())?;
        conn.busy_timeout(Duration::from_millis(5000))
            .map_err(|e| e.to_string())?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS audit (
                seq INTEGER PRIMARY KEY AUTOINCREMENT,
                created_ns INTEGER NOT NULL,
                task_id TEXT NOT NULL,
                proposal_sha256 TEXT NOT NULL,
                event TEXT NOT NULL,
                reason_code TEXT NOT NULL
            );",
        )
        .map_err(|e| e.to_string())?;
        Ok(Self { conn })
    }

    pub fn record(
        &self,
        task_id: &str,
        digest: &str,
        event: &str,
        reason: &str,
    ) -> Result<i64, String> {
        if task_id.is_empty() || digest.is_empty() || event.is_empty() || reason.is_empty() {
            return Err("invalid audit record".to_string());
        }
        if !EVENTS.contains(&event) {
            return Err("invalid event".to_string());
        }
        self.conn
            .execute(
                "INSERT INTO audit(created_ns,task_id,proposal_sha256,event,reason_code) VALUES (?,?,?,?,?)",
                params![unix_nanos(), task_id, digest, event, reason],
            )
            .map_err(|e| e.to_string())?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn list_events(&self, task_id: &str) -> Vec<Value> {
        let Ok(mut stmt) = self.conn.prepare(
            "SELECT seq,event,reason_code FROM audit WHERE task_id=? ORDER BY seq",
        ) else {
            return Vec::new();
        };
        let rows = stmt.query_map(params![task_id], |row| {
            Ok(json!({
                "seq": row.get::<_, i64>(0)?,
                "event": row.get::<_, String>(1)?,
                "reason_code": row.get::<_, String>(2)?
            }))
        });
        rows.map(|iter| iter.filter_map(Result::ok).collect())
            .unwrap_or_default()
    }

    pub fn close(self) {}

    /// Used by tests that need to re-open or inspect a task's existence.
    #[allow(dead_code)]
    fn _exists(&self, task_id: &str) -> Option<i64> {
        self.conn
            .query_row(
                "SELECT 1 FROM audit WHERE task_id=?",
                params![task_id],
                |row| row.get(0),
            )
            .optional()
            .unwrap_or(None)
    }
}
