//! Independent, read-only verification of local app launches.
//!
//! Probe results:
//! - Some(true): the process is running now.
//! - Some(false): the process is not running now.
//! - None: verification is unavailable (unsupported platform, unsupported
//!   action or app, or a probe error).
//!
//! A task is only verified complete when the probe was Some(false) before the
//! launch and Some(true) after it.
use serde_json::Value;

pub const MAX_VERIFY_SECONDS: u64 = 5;

pub type ProbeRunner<'a> = &'a dyn Fn(&[String]) -> Result<(i32, String), String>;

/// Process name per platform and allowlisted app. Returns only names that can
/// be probed on that platform.
pub fn process_name(system: &str, app: &str) -> Option<&'static str> {
    match (system, app) {
        ("Darwin", "Safari") => Some("Safari"),
        ("Darwin", "TextEdit") => Some("TextEdit"),
        ("Darwin", "Finder") => Some("Finder"),
        ("Linux", "Firefox") => Some("firefox"),
        ("Linux", "Files") => Some("nautilus"),
        ("Windows", "Notepad") => Some("notepad.exe"),
        ("Windows", "Explorer") => Some("explorer.exe"),
        ("Windows", "Firefox") => Some("firefox.exe"),
        _ => None,
    }
}

pub fn probe_args(system: &str, name: &str) -> Option<Vec<String>> {
    match system {
        "Darwin" | "Linux" => Some(vec![
            "pgrep".to_string(),
            "-x".to_string(),
            name.to_string(),
        ]),
        "Windows" => Some(vec![
            "tasklist".to_string(),
            "/FI".to_string(),
            format!("IMAGENAME eq {}", name),
            "/NH".to_string(),
            "/FO".to_string(),
            "CSV".to_string(),
        ]),
        _ => None,
    }
}

fn parse_probe(system: &str, name: &str, result: Result<(i32, String), String>) -> Option<bool> {
    match system {
        "Darwin" | "Linux" => match result {
            Ok((0, stdout)) if !stdout.trim().is_empty() => Some(true),
            Ok((1, _)) => Some(false),
            _ => None,
        },
        "Windows" => match result {
            Ok((0, stdout)) => {
                let lower = stdout.to_lowercase();
                if lower.contains("no tasks are running") {
                    Some(false)
                } else if lower.contains(&name.to_lowercase()) {
                    Some(true)
                } else {
                    None
                }
            }
            _ => None,
        },
        _ => None,
    }
}

pub fn is_running(request: &Value, system: Option<&str>, runner: Option<ProbeRunner>) -> Option<bool> {
    let obj = request.as_object()?;
    if obj.get("action").and_then(Value::as_str) != Some("open_app") {
        return None;
    }
    let app = obj.get("app").and_then(Value::as_str)?;
    let system = match system {
        Some(value) => value,
        None => crate::util::current_system(),
    };
    let name = process_name(system, app)?;
    let args = probe_args(system, name)?;
    let result = match runner {
        Some(run) => run(&args),
        None => crate::util::run_command_timeout(&args, MAX_VERIFY_SECONDS, None),
    };
    parse_probe(system, name, result)
}
