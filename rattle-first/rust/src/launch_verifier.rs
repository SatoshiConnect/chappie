//! Independent, read-only verification of local app launches.
//!
//! Probe results:
//! - Some(true): the process is running now.
//! - Some(false): the process is not running now.
//! - None: verification is unavailable (non-macOS, unsupported action or error).
//!
//! A task is only verified complete when the probe was Some(false) before the
//! launch and Some(true) after it.
use serde_json::Value;

pub const MAX_VERIFY_SECONDS: u64 = 5;

pub type ProbeRunner<'a> = &'a dyn Fn(&[String]) -> Result<(i32, String), String>;

fn process_name(app: &str) -> Option<&'static str> {
    match app {
        "Safari" => Some("Safari"),
        "TextEdit" => Some("TextEdit"),
        "Finder" => Some("Finder"),
        _ => None,
    }
}

pub fn is_running(request: &Value, system: Option<&str>, runner: Option<ProbeRunner>) -> Option<bool> {
    let obj = request.as_object()?;
    if obj.get("action").and_then(Value::as_str) != Some("open_app") {
        return None;
    }
    let app = obj.get("app").and_then(Value::as_str)?;
    let name = process_name(app)?;
    let system = match system {
        Some(value) => value,
        None => crate::util::current_system(),
    };
    if system != "Darwin" {
        return None;
    }
    let args = vec!["pgrep".to_string(), "-x".to_string(), name.to_string()];
    let result = match runner {
        Some(run) => run(&args),
        None => crate::util::run_command_timeout(&args, MAX_VERIFY_SECONDS, None),
    };
    match result {
        Ok((0, stdout)) if !stdout.trim().is_empty() => Some(true),
        Ok((1, _)) => Some(false),
        _ => None,
    }
}
