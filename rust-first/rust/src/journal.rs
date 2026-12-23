//! SQLite-backed event journal for recoverable task transitions.
//!
//! The journal is the authority for current state; callers cannot supply it.
//! No external tools are executed by this module.
use crate::chappie_core::decide;
use crate::util::uuid_v4;
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use std::path::Path;
use std::time::Duration;

pub struct TaskJournal {
    pub path: std::path::PathBuf,
    conn: Connection,
}

impl TaskJournal {
    pub fn open(path: &Path) -> Result<Self, String> {
        let conn = Connection::open(path).map_err(|e| e.to_string())?;
        conn.busy_timeout(Duration::from_millis(5000))
            .map_err(|e| e.to_string())?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS tasks (
                task_id TEXT PRIMARY KEY, state TEXT NOT NULL, version INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS events (
                seq INTEGER PRIMARY KEY AUTOINCREMENT,
                task_id TEXT NOT NULL,
                request_id TEXT NOT NULL UNIQUE,
                from_state TEXT NOT NULL,
                to_state TEXT NOT NULL,
                version INTEGER NOT NULL,
                result TEXT NOT NULL
            );",
        )
        .map_err(|e| e.to_string())?;
        Ok(Self {
            path: path.to_path_buf(),
            conn,
        })
    }

    pub fn create(&self, task_id: &str) -> Result<(), String> {
        if task_id.is_empty() {
            return Err("task_id must be a nonempty string".to_string());
        }
        self.conn
            .execute("INSERT INTO tasks VALUES (?, 'PENDING', 0)", params![task_id])
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn state(&self, task_id: &str) -> Option<Value> {
        let row: Option<(String, i64)> = self
            .conn
            .query_row(
                "SELECT state, version FROM tasks WHERE task_id=?",
                params![task_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .ok()
            .flatten();
        row.map(|(state, version)| json!({"state": state, "version": version}))
    }

    pub fn transition(
        &self,
        request_id: &str,
        task_id: &str,
        requested_state: &str,
        verified_result: bool,
        expected_version: Option<i64>,
    ) -> Value {
        if request_id.is_empty() {
            return json!({"allowed": false, "reason_code": "INVALID_REQUEST_ID"});
        }
        if task_id.is_empty() {
            return json!({"allowed": false, "reason_code": "INVALID_TASK_ID"});
        }
        let tx = match self.conn.unchecked_transaction() {
            Ok(tx) => tx,
            Err(_) => return json!({"allowed": false, "reason_code": "STORAGE_ERROR"}),
        };
        let existing: Option<(String, String, String)> = tx
            .query_row(
                "SELECT task_id, to_state, result FROM events WHERE request_id=?",
                params![request_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()
            .unwrap_or(None);
        if let Some((existing_task, existing_state, stored_result)) = existing {
            if existing_task != task_id || existing_state != requested_state {
                return json!({"allowed": false, "reason_code": "IDEMPOTENCY_CONFLICT"});
            }
            return serde_json::from_str(&stored_result)
                .unwrap_or_else(|_| json!({"allowed": false, "reason_code": "STORAGE_ERROR"}));
        }
        let row: Option<(String, i64)> = tx
            .query_row(
                "SELECT state, version FROM tasks WHERE task_id=?",
                params![task_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .unwrap_or(None);
        let Some((state, version)) = row else {
            return json!({"allowed": false, "reason_code": "TASK_NOT_FOUND"});
        };
        if let Some(expected) = expected_version {
            if expected != version {
                return json!({"allowed": false, "reason_code": "VERSION_CONFLICT"});
            }
        }
        let decision = decide(&json!({
            "protocol_version": 1,
            "request_id": request_id,
            "task_id": task_id,
            "operation": "transition",
            "current_state": state,
            "requested_state": requested_state,
            "verified_result": verified_result
        }));
        if decision.get("allowed") != Some(&Value::Bool(true)) {
            return decision;
        }
        let updated = tx.execute(
            "UPDATE tasks SET state=?, version=? WHERE task_id=? AND version=?",
            params![requested_state, version + 1, task_id, version],
        );
        match updated {
            Ok(1) => {}
            _ => return json!({"allowed": false, "reason_code": "VERSION_CONFLICT"}),
        }
        let stored = serde_json::to_string(&decision).unwrap_or_else(|_| "{}".to_string());
        if tx
            .execute(
                "INSERT INTO events (task_id, request_id, from_state, to_state, version, result) VALUES (?,?,?,?,?,?)",
                params![task_id, request_id, state, requested_state, version + 1, stored],
            )
            .is_err()
        {
            return json!({"allowed": false, "reason_code": "STORAGE_ERROR"});
        }
        if tx.commit().is_err() {
            return json!({"allowed": false, "reason_code": "STORAGE_ERROR"});
        }
        decision
    }

    /// Fail-closed startup reconciliation: mark stale active tasks FAILED.
    pub fn reconcile_interrupted(&self) -> Value {
        let mut stmt = match self.conn.prepare(
            "SELECT task_id, state, version FROM tasks WHERE state IN ('RUNNING', 'VERIFYING') ORDER BY task_id",
        ) {
            Ok(stmt) => stmt,
            Err(_) => {
                return json!({"reason_code": "INTERRUPTED_BY_RESTART", "reconciled": 0, "tasks": []})
            }
        };
        let rows: Vec<(String, String, i64)> = stmt
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .map(|iter| iter.filter_map(Result::ok).collect())
            .unwrap_or_default();
        let mut reconciled = Vec::new();
        for (task_id, state, version) in rows {
            let result = self.transition(&uuid_v4(), &task_id, "FAILED", false, Some(version));
            if result.get("allowed") == Some(&Value::Bool(true)) {
                reconciled.push(json!({"task_id": task_id, "from_state": state}));
            }
        }
        json!({
            "reason_code": "INTERRUPTED_BY_RESTART",
            "reconciled": reconciled.len(),
            "tasks": reconciled
        })
    }
}
