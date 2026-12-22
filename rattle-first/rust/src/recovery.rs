//! Read-only recovery assessment for CHAPPIE audit records.
//!
//! This module does not resume, approve, or execute any action.
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};

const TERMINAL: [&str; 5] = ["DENIED", "EXPIRED", "CANCELLED", "CONSUMED", "MISMATCH"];

pub fn assess(events: &[Value]) -> Result<Vec<Value>, String> {
    let mut grouped: BTreeMap<String, Vec<(i64, String)>> = BTreeMap::new();
    for row in events {
        let Some(obj) = row.as_object() else {
            return Err("invalid event".to_string());
        };
        let task = obj.get("task_id").and_then(Value::as_str);
        let seq_value = obj.get("seq");
        let event = obj.get("event").and_then(Value::as_str);
        let seq = seq_value.and_then(Value::as_i64);
        let seq_is_bool = seq_value.map(Value::is_boolean).unwrap_or(false);
        if task.map(|t| t.is_empty()).unwrap_or(true) || seq_is_bool || event.is_none() {
            return Err("invalid event".to_string());
        }
        let seq = match seq {
            Some(n) if n > 0 => n,
            _ => return Err("invalid event".to_string()),
        };
        grouped
            .entry(task.unwrap().to_string())
            .or_default()
            .push((seq, event.unwrap().to_string()));
    }
    let mut result = Vec::new();
    for (task, mut rows) in grouped {
        rows.sort();
        let unique_seqs: HashSet<i64> = rows.iter().map(|(seq, _)| *seq).collect();
        let status = if unique_seqs.len() != rows.len() {
            "INCONSISTENT_AUDIT"
        } else if rows[0].1 != "SUBMITTED" {
            "INCONSISTENT_AUDIT"
        } else if rows
            .iter()
            .any(|(_, event)| event != "SUBMITTED" && !TERMINAL.contains(&event.as_str()))
        {
            "INCONSISTENT_AUDIT"
        } else if rows.len() == 1 {
            "UNRESOLVED_REQUIRES_MANUAL_REVIEW"
        } else if rows.len() == 2 && TERMINAL.contains(&rows[1].1.as_str()) {
            "TERMINAL_RECORDED"
        } else {
            "INCONSISTENT_AUDIT"
        };
        result.push(json!({
            "task_id": task,
            "status": status,
            "last_event": rows.last().unwrap().1
        }));
    }
    Ok(result)
}
