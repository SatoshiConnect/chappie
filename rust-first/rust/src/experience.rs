//! Persistent experience memory for Mission 1.
//!
//! Stores the outcome of real task results, including failures and unverified
//! results. Experience is a record, not an approval or an instruction.
use crate::durable_broker::valid_result_status;
use crate::util::now_seconds;
use rusqlite::{params, Connection, ErrorCode};
use serde_json::{json, Value};
use std::path::Path;
use std::time::Duration;

fn target_of(request: &Value) -> Option<String> {
    let obj = request.as_object()?;
    let action = obj.get("action").and_then(Value::as_str);
    let key = if action == Some("open_app") { "app" } else { "url" };
    obj.get(key).and_then(Value::as_str).map(|s| s.to_string())
}

pub fn lesson_for(request: &Value, result: &Value) -> String {
    let target = target_of(request).unwrap_or_else(|| "the target".to_string());
    let state = result.get("state").and_then(Value::as_str).unwrap_or("");
    let code = result.get("reason_code").and_then(Value::as_str).unwrap_or("");
    match (state, code) {
        ("COMPLETED", "VERIFIED_APP_RUNNING") => format!(
            "Verified: {} was not running before launch and is running after user approval.",
            target
        ),
        (_, "USER_DENIED") => format!(
            "User denied the request to open {}. Do not retry automatically.",
            target
        ),
        (_, "UNSUPPORTED_PLATFORM") => {
            "The host platform is not supported. Nothing executed.".to_string()
        }
        (_, "APP_NOT_AVAILABLE") => format!(
            "{} is not available on this platform. Nothing executed.",
            target
        ),
        (_, "MACOS_REQUIRED") => {
            "This host platform is not supported. Local app control is unavailable."
                .to_string()
        }
        (_, "APPROVAL_UNAVAILABLE") => {
            "The approval dialog was unavailable. Nothing executed.".to_string()
        }
        (_, "APPROVAL_OR_EXECUTION_ERROR") => {
            "Approval failed with an error. Nothing is verified as executed.".to_string()
        }
        (_, "EXPIRED") => {
            "Approval expired before it was recorded. Nothing executed.".to_string()
        }
        (_, "REQUEST_CHANGED") => {
            "The request changed during approval. Nothing executed.".to_string()
        }
        (_, "EXECUTION_FAILED") => {
            format!("The launch command for {} did not succeed.", target)
        }
        (_, "VERIFICATION_FAILED_APP_NOT_RUNNING") => format!(
            "{} was not running after the launch command. Treat the launch as failed.",
            target
        ),
        (_, "VERIFICATION_UNAVAILABLE") => format!(
            "Could not verify whether {} is running. Treat the result as unverified.",
            target
        ),
        (_, "VERIFICATION_INCONCLUSIVE_ALREADY_RUNNING") => format!(
            "{} was already running before launch. The result is inconclusive.",
            target
        ),
        (_, "VERIFICATION_ERROR") => format!(
            "The process probe failed after launch. Treat the result for {} as failed.",
            target
        ),
        _ => format!("Task ended with state {} and reason {}.", state, code),
    }
}

pub struct ExperienceStore {
    pub path: std::path::PathBuf,
    conn: Connection,
}

impl ExperienceStore {
    pub fn open(path: &Path) -> Result<Self, String> {
        let conn = Connection::open(path).map_err(|e| e.to_string())?;
        conn.busy_timeout(Duration::from_millis(5000))
            .map_err(|e| e.to_string())?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS experiences (
                seq INTEGER PRIMARY KEY AUTOINCREMENT,
                task_id TEXT NOT NULL UNIQUE,
                command TEXT,
                action TEXT NOT NULL,
                target TEXT,
                state TEXT NOT NULL,
                ok INTEGER NOT NULL,
                reason_code TEXT NOT NULL,
                lesson TEXT NOT NULL,
                recorded_at REAL NOT NULL
            );",
        )
        .map_err(|e| e.to_string())?;
        Ok(Self {
            path: path.to_path_buf(),
            conn,
        })
    }

    pub fn record(
        &self,
        task_id: &str,
        request: &Value,
        result: &Value,
        command: Option<&str>,
        recorded_at: Option<f64>,
    ) -> Result<Value, String> {
        if task_id.is_empty() || task_id.chars().count() > 128 {
            return Err("invalid task_id".to_string());
        }
        if !request.is_object() {
            return Err("invalid request".to_string());
        }
        if !result.is_object() {
            return Err("invalid result".to_string());
        }
        let state = match result.get("state").and_then(Value::as_str) {
            Some(s) if !s.is_empty() => s,
            _ => return Err("result has no state".to_string()),
        };
        let code = match result.get("reason_code").and_then(Value::as_str) {
            Some(c) if valid_result_status(c) => c,
            _ => return Err("result has no valid reason code".to_string()),
        };
        let lesson = lesson_for(request, result);
        let when = recorded_at.unwrap_or_else(now_seconds);
        let action = request
            .get("action")
            .map(|v| match v.as_str() {
                Some(s) => s.to_string(),
                None => v.to_string(),
            })
            .unwrap_or_else(|| "None".to_string());
        let ok = if result.get("ok") == Some(&Value::Bool(true)) { 1 } else { 0 };
        let inserted = self.conn.execute(
            "INSERT INTO experiences (task_id, command, action, target, state, ok, reason_code, lesson, recorded_at) VALUES (?,?,?,?,?,?,?,?,?)",
            params![
                task_id,
                command,
                action,
                target_of(request),
                state,
                ok,
                code,
                lesson,
                when
            ],
        );
        match inserted {
            Ok(_) => Ok(json!({"recorded": true, "task_id": task_id, "lesson": lesson})),
            Err(e) if e.sqlite_error_code() == Some(ErrorCode::ConstraintViolation) => {
                Ok(json!({"recorded": false, "reason_code": "EXPERIENCE_EXISTS"}))
            }
            Err(e) => Err(e.to_string()),
        }
    }

    pub fn recent(&self, limit: i64) -> Result<Vec<Value>, String> {
        if !(1..=100).contains(&limit) {
            return Err("invalid limit".to_string());
        }
        let mut stmt = self
            .conn
            .prepare(
                "SELECT seq, task_id, command, action, target, state, ok, reason_code, lesson, recorded_at FROM experiences ORDER BY seq DESC LIMIT ?",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![limit], |row| {
                let command: Option<String> = row.get(2)?;
                let target: Option<String> = row.get(4)?;
                Ok(json!({
                    "seq": row.get::<_, i64>(0)?,
                    "task_id": row.get::<_, String>(1)?,
                    "command": command,
                    "action": row.get::<_, String>(3)?,
                    "target": target,
                    "state": row.get::<_, String>(5)?,
                    "ok": row.get::<_, i64>(6)? != 0,
                    "reason_code": row.get::<_, String>(7)?,
                    "lesson": row.get::<_, String>(8)?,
                    "recorded_at": row.get::<_, f64>(9)?
                }))
            })
            .map_err(|e| e.to_string())?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    pub fn close(self) {}
}
