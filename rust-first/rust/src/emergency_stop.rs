//! Independent Emergency Stop persisted in the CHAPPIE SQLite file.
//!
//! The stop is a separate control, not a request field and not an approval
//! endpoint. No JSON request can engage or release it. When engaged, every
//! new task is rejected before the broker, prompt or executor runs. Engaging
//! also cancels pending proposals and fails stale RUNNING/VERIFYING tasks.
//! The engaged flag survives process restart and stays engaged until an
//! explicit local release.

use crate::durable_broker::DurableBroker;
use crate::journal::TaskJournal;
use crate::util::{now_seconds, safe_text};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const EMERGENCY_STOP_ACTIVE: &str = "EMERGENCY_STOP_ACTIVE";

pub struct EmergencyStop {
    pub path: PathBuf,
    conn: Connection,
}

impl EmergencyStop {
    pub fn open(path: &Path) -> Result<Self, String> {
        let conn = Connection::open(path).map_err(|e| e.to_string())?;
        conn.busy_timeout(Duration::from_millis(5000))
            .map_err(|e| e.to_string())?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS emergency_stop(
                id INTEGER PRIMARY KEY CHECK(id = 1),
                engaged INTEGER NOT NULL,
                updated_at REAL NOT NULL,
                reason TEXT
            );",
        )
        .map_err(|e| e.to_string())?;
        Ok(Self {
            path: path.to_path_buf(),
            conn,
        })
    }

    fn read_row(&self) -> Result<Option<(bool, f64, Option<String>)>, String> {
        self.conn
            .query_row(
                "SELECT engaged, updated_at, reason FROM emergency_stop WHERE id=1",
                [],
                |row| {
                    Ok((
                        row.get::<_, i64>(0)? != 0,
                        row.get::<_, f64>(1)?,
                        row.get::<_, Option<String>>(2)?,
                    ))
                },
            )
            .optional()
            .map_err(|e| e.to_string())
    }

    /// True when the stop is engaged. A missing row means not engaged.
    pub fn is_engaged(&self) -> Result<bool, String> {
        Ok(self.read_row()?.map(|(engaged, _, _)| engaged).unwrap_or(false))
    }

    /// Engage the stop, then cancel pending proposals and fail stale tasks.
    pub fn engage(&self, reason: Option<&str>) -> Value {
        let now = now_seconds();
        let cleaned = reason.map(|r| safe_text(Some(&Value::String(r.to_string())), 200));
        let written = self.conn.execute(
            "INSERT INTO emergency_stop(id, engaged, updated_at, reason) VALUES (1, 1, ?, ?)
             ON CONFLICT(id) DO UPDATE SET engaged=1, updated_at=excluded.updated_at, reason=excluded.reason",
            params![now, cleaned],
        );
        if written.is_err() {
            return json!({"engaged": false, "reason_code": "STORAGE_ERROR"});
        }
        // Pending approvals from before the stop must never execute.
        let cancelled = match DurableBroker::new(&self.path, None, 60) {
            Ok(broker) => broker.invalidate_pending(),
            Err(_) => json!({"invalidated": 0, "task_ids": []}),
        };
        // Active tasks fail closed.
        let tasks = match TaskJournal::open(&self.path) {
            Ok(journal) => journal.reconcile_interrupted(),
            Err(_) => json!({"reason_code": "INTERRUPTED_BY_RESTART", "reconciled": 0, "tasks": []}),
        };
        json!({
            "engaged": true,
            "reason_code": "EMERGENCY_STOP_ENGAGED",
            "cancelled_proposals": cancelled.get("invalidated").cloned().unwrap_or(json!(0)),
            "failed_tasks": tasks.get("reconciled").cloned().unwrap_or(json!(0))
        })
    }

    /// Explicit local release. No request field can call this.
    pub fn release(&self, reason: Option<&str>) -> Value {
        let now = now_seconds();
        let cleaned = reason.map(|r| safe_text(Some(&Value::String(r.to_string())), 200));
        let written = self.conn.execute(
            "INSERT INTO emergency_stop(id, engaged, updated_at, reason) VALUES (1, 0, ?, ?)
             ON CONFLICT(id) DO UPDATE SET engaged=0, updated_at=excluded.updated_at, reason=excluded.reason",
            params![now, cleaned],
        );
        match written {
            Ok(_) => json!({"engaged": false, "reason_code": "EMERGENCY_STOP_RELEASED"}),
            Err(_) => json!({"engaged": true, "reason_code": "STORAGE_ERROR"}),
        }
    }

    pub fn status(&self) -> Value {
        match self.read_row() {
            Ok(row) => {
                let (engaged, updated_at, reason) = match row {
                    Some((engaged, updated_at, reason)) => (engaged, Some(updated_at), reason),
                    None => (false, None, None),
                };
                json!({
                    "engaged": engaged,
                    "updated_at": updated_at,
                    "reason": reason,
                    "reason_code": if engaged { EMERGENCY_STOP_ACTIVE } else { "EMERGENCY_STOP_CLEAR" }
                })
            }
            Err(_) => json!({
                "engaged": true,
                "reason_code": "STORAGE_ERROR"
            }),
        }
    }
}

/// Fail-closed stop check for the agent and other callers.
/// Any error opening or reading the stop table counts as engaged.
pub fn is_engaged(path: &Path) -> bool {
    match EmergencyStop::open(path) {
        Ok(stop) => stop.is_engaged().unwrap_or(true),
        Err(_) => true,
    }
}

/// CLI main for `emergency_stop`. Returns the exit code.
pub fn main_cli(args: &[String]) -> i32 {
    let mut db = crate::local_agent::home_default(".chappie/local.sqlite");
    let mut words: Vec<String> = Vec::new();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if arg == "--db" {
            match iter.next() {
                Some(value) => db = crate::local_agent::expand_tilde(value),
                None => {
                    println!("{}", json!({"ok": false, "reason_code": "INVALID_ARGS"}));
                    return 2;
                }
            }
        } else {
            words.push(arg.clone());
        }
    }
    let Some(command) = words.first().map(String::as_str) else {
        println!("{}", json!({"ok": false, "reason_code": "INVALID_ARGS"}));
        return 2;
    };
    if let Some(parent) = db.parent() {
        let _ = std::fs::create_dir_all(parent);
        crate::local_agent::make_private_dir(parent);
    }
    let stop = match EmergencyStop::open(&db) {
        Ok(stop) => stop,
        Err(_) => {
            println!("{}", json!({"ok": false, "reason_code": "STORAGE_ERROR"}));
            return 1;
        }
    };
    let reason = if words.len() > 1 {
        Some(words[1..].join(" "))
    } else {
        None
    };
    let result = match command {
        "engage" => stop.engage(reason.as_deref()),
        "release" => stop.release(reason.as_deref()),
        "status" => stop.status(),
        _ => {
            println!("{}", json!({"ok": false, "reason_code": "INVALID_ARGS"}));
            return 2;
        }
    };
    println!("{}", result);
    if command == "engage" && result.get("engaged") != Some(&Value::Bool(true)) {
        1
    } else if command == "release" && result.get("engaged") != Some(&Value::Bool(false)) {
        1
    } else {
        0
    }
}
