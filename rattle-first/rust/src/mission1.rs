//! Mission 1 entry point: natural-language command to verified Safari launch.
//!
//! Flow: parse one command, take the single-instance lock, get interactive user
//! consent through the platform dialog, record approval in the broker ledger,
//! launch, verify with a process probe, and save the outcome as an experience.
//!
//! Supported desktop platforms are macOS, Linux and Windows. When the platform
//! or app is unavailable, nothing executes and the outcome is still saved as an
//! experience.
use crate::command_parser::parse_command;
use crate::experience::ExperienceStore;
use crate::local_agent::{
    expand_tilde, home_default, make_private_dir, LocalAgentSession, ProcessOptions, SessionError,
};
use crate::util::uuid_v4;
use serde_json::{json, Map, Value};
use std::path::Path;

pub fn run_command_with(db: &Path, text: &Value, task_id: Option<&str>, opts: ProcessOptions) -> Value {
    let parsed = parse_command(text);
    if parsed.get("ok") != Some(&Value::Bool(true)) {
        return parsed;
    }
    let action = parsed.get("action").and_then(Value::as_str).unwrap_or("open_app");
    let app = parsed.get("app").and_then(Value::as_str).unwrap_or("");
    let owned_task_id;
    let task_id = match task_id {
        Some(id) => id,
        None => {
            owned_task_id = format!("mission1-{}", uuid_v4());
            &owned_task_id
        }
    };
    let request = json!({"task_id": task_id, "action": action, "app": app});
    let ttl = opts.ttl_seconds;
    let mut session = match LocalAgentSession::open(db, ttl) {
        Ok(s) => s,
        Err(SessionError::AlreadyRunning) => {
            return json!({"ok": false, "reason_code": "AGENT_ALREADY_RUNNING"});
        }
        Err(_) => return json!({"ok": false, "reason_code": "STORAGE_ERROR"}),
    };
    let result = match session.process_with(&request, &opts) {
        Ok(value) => value,
        Err(_) => json!({"ok": false, "reason_code": "SESSION_ERROR"}),
    };
    let recorded = if result.get("state").and_then(Value::as_str).is_some() {
        match ExperienceStore::open(db) {
            Ok(store) => match store.record(
                task_id,
                &request,
                &result,
                text.as_str(),
                None,
            ) {
                Ok(value) => value,
                Err(_) => json!({"recorded": false, "reason_code": "EXPERIENCE_ERROR"}),
            },
            Err(_) => json!({"recorded": false, "reason_code": "EXPERIENCE_ERROR"}),
        }
    } else {
        json!({"recorded": false, "reason_code": "NO_TASK_STATE"})
    };
    session.close();
    let mut output = result.as_object().cloned().unwrap_or_else(Map::new);
    output.insert("task_id".to_string(), json!(task_id));
    output.insert("action".to_string(), json!(action));
    output.insert("app".to_string(), json!(app));
    output.insert("experience".to_string(), recorded);
    Value::Object(output)
}

pub fn run_command(db: &Path, text: &Value) -> Value {
    run_command_with(db, text, None, ProcessOptions::default())
}

pub fn main_cli(args: &[String]) -> i32 {
    let mut db = home_default(".chappie/local.sqlite");
    let mut command_parts: Vec<String> = Vec::new();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if arg == "--db" {
            if let Some(value) = iter.next() {
                db = expand_tilde(value);
            }
        } else {
            command_parts.push(arg.clone());
        }
    }
    let text = if command_parts.is_empty() {
        use std::io::BufRead;
        let mut line = String::new();
        let _ = std::io::stdin().lock().read_line(&mut line);
        line.trim().to_string()
    } else {
        command_parts.join(" ").trim().to_string()
    };
    if let Some(parent) = db.parent() {
        let _ = std::fs::create_dir_all(parent);
        make_private_dir(parent);
    }
    let result = run_command(&db, &Value::String(text));
    println!("{}", result);
    if result.get("state").and_then(Value::as_str) == Some("COMPLETED") {
        0
    } else {
        1
    }
}
