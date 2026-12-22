//! Interactive, on-device macOS approval demo. Not an authenticated agent API.
//!
//! The dialog shows the exact action, target, task ID (when present) and a
//! short SHA-256 fingerprint of the request. If the request changes between
//! display and approval, or the action is not allowlisted, the request is
//! rejected and nothing executes.
use crate::local_control::{classify, execute_with, Runner};
use crate::util::{canonical_json, safe_text, sha256_hex};
use serde_json::{json, Map, Value};

pub const SCRIPT: &str = r#"
on run argv
    set promptText to item 1 of argv
    try
        set response to display dialog promptText buttons {"Deny", "Allow Once"} default button "Deny" with title "CHAPPIE Local Control" with icon caution giving up after 30
        if gave up of response then
            return "DENIED"
        end if
        if button returned of response is "Allow Once" then
            return "APPROVED"
        end if
    on error
        return "DENIED"
    end try
    return "DENIED"
end run
"#;

fn target_key(action: &str) -> Option<&'static str> {
    match action {
        "open_app" => Some("app"),
        "open_url" => Some("url"),
        "read_file" | "list_directory" | "write_file" => Some("path"),
        "run_command" => Some("argv"),
        _ => None,
    }
}

pub fn request_fingerprint(request: &Value) -> Result<String, String> {
    let Some(obj) = request.as_object() else {
        return Err("invalid request".to_string());
    };
    let mut core = Map::new();
    for key in ["action", "app", "url", "path", "content", "argv"] {
        if let Some(value) = obj.get(key) {
            core.insert(key.to_string(), value.clone());
        }
    }
    let encoded = canonical_json(&Value::Object(core));
    Ok(sha256_hex(encoded.as_bytes()).chars().take(12).collect())
}

fn target_text(request: &Value) -> Option<String> {
    let action = request.get("action").and_then(Value::as_str)?;
    let key = target_key(action)?;
    let value = request.get(key)?;
    if action == "run_command" && value.is_array() {
        let items = value.as_array().unwrap();
        if items.iter().all(Value::is_string) {
            let parts: Vec<&str> = items.iter().filter_map(Value::as_str).collect();
            return Some(parts.join(" "));
        }
        return None;
    }
    value.as_str().map(|s| s.to_string())
}

pub fn approval_message(request: &Value, fingerprint: &str) -> String {
    let target = target_text(request);
    let mut lines = vec![
        "CHAPPIE requests permission".to_string(),
        format!("Action: {}", safe_text(request.get("action"), 200)),
        format!(
            "Target: {}",
            match &target {
                Some(t) => safe_text(Some(&Value::String(t.clone())), 200),
                None => "<invalid>".to_string(),
            }
        ),
    ];
    if request.get("action").and_then(Value::as_str) == Some("write_file") {
        if let Some(content) = request.get("content").and_then(Value::as_str) {
            lines.push(format!("Content bytes: {}", content.as_bytes().len()));
        }
    }
    if let Some(task_id) = request.get("task_id") {
        if !task_id.is_null() {
            lines.push(format!("Task: {}", safe_text(Some(task_id), 128)));
        }
    }
    lines.push(format!("Request code: {}", fingerprint));
    lines.push("This request is single-use and expires in 30 seconds.".to_string());
    lines.join("\n")
}

/// Verify that the request still matches what the user was shown.
pub fn consent_verdict(fingerprint_before: &str, request_after: &Value) -> &'static str {
    match request_fingerprint(request_after) {
        Ok(after) if after == fingerprint_before && classify(request_after) == "APPROVAL_REQUIRED" => {
            "USER_APPROVED"
        }
        _ => "REQUEST_CHANGED",
    }
}

pub type DialogRunner<'a> = &'a dyn Fn(&[String], &str) -> Result<(i32, String), String>;

pub fn request_consent(
    request: &Value,
    system: Option<&str>,
    dialog_runner: Option<DialogRunner>,
) -> Value {
    if !request.is_object() {
        return json!({"approved": false, "reason_code": "INVALID_REQUEST"});
    }
    let classification = classify(request);
    if classification != "APPROVAL_REQUIRED" {
        return json!({"approved": false, "reason_code": classification});
    }
    let system = match system {
        Some(value) => value,
        None => crate::util::current_system(),
    };
    if system != "Darwin" {
        return json!({"approved": false, "reason_code": "MACOS_REQUIRED"});
    }
    let fingerprint = match request_fingerprint(request) {
        Ok(fp) => fp,
        Err(_) => return json!({"approved": false, "reason_code": "INVALID_REQUEST"}),
    };
    let message = approval_message(request, &fingerprint);
    let args = vec![
        "osascript".to_string(),
        "-".to_string(),
        message,
    ];
    let response = match dialog_runner {
        Some(run) => run(&args, SCRIPT),
        None => crate::util::run_command_timeout(&args, 40, Some(SCRIPT)),
    };
    let (code, stdout) = match response {
        Ok((code, stdout)) => (code, stdout),
        Err(_) => return json!({"approved": false, "reason_code": "APPROVAL_UNAVAILABLE"}),
    };
    if code != 0 || stdout.trim() != "APPROVED" {
        return json!({"approved": false, "reason_code": "USER_DENIED"});
    }
    let verdict = consent_verdict(&fingerprint, request);
    if verdict != "USER_APPROVED" {
        return json!({"approved": false, "reason_code": verdict});
    }
    json!({"approved": true, "reason_code": "USER_APPROVED"})
}

pub fn approval_prompt_with(
    request: &Value,
    system: Option<&str>,
    dialog_runner: Option<DialogRunner>,
    executor_runner: Option<Runner>,
) -> Value {
    let consent = request_consent(request, system, dialog_runner);
    if consent.get("approved") != Some(&Value::Bool(true)) {
        return json!({
            "executed": false,
            "reason_code": consent.get("reason_code").cloned().unwrap_or(json!("USER_DENIED"))
        });
    }
    execute_with(request, true, system, executor_runner)
}

pub fn approval_prompt(request: &Value, system: Option<&str>, dialog_runner: Option<DialogRunner>) -> Value {
    approval_prompt_with(request, system, dialog_runner, None)
}
