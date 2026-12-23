//! Read-only per-action verification probes.
//!
//! Each probe checks one observable result. It never executes, approves or
//! authorizes an action.
//!
//! Probe results:
//! - Some(true): the checked result is observed now.
//! - Some(false): the checked result is not observed now.
//! - None: no read-only probe exists for this action, or the request is invalid.
//!
//! `open_app` uses the process probe in `launch_verifier`. `open_url` has no
//! reliable local probe. `run_command` allows only read-only commands with no
//! file system change, so it has no probe. `read_file`, `list_directory` and
//! `write_file` check the file system directly.
use crate::launch_verifier::{is_running, ProbeRunner};
use serde_json::Value;
use std::path::Path;

/// Verified and failed reason codes for each allowlisted action.
pub fn verification_codes(action: &str) -> Option<(&'static str, &'static str)> {
    match action {
        "open_app" => Some(("VERIFIED_APP_RUNNING", "VERIFICATION_FAILED_APP_NOT_RUNNING")),
        "open_url" => Some(("VERIFIED_ACTION_EFFECT", "VERIFICATION_FAILED_ACTION_EFFECT")),
        "read_file" => Some(("VERIFIED_FILE_READABLE", "VERIFICATION_FAILED_FILE_NOT_READABLE")),
        "list_directory" => Some((
            "VERIFIED_DIRECTORY_LISTABLE",
            "VERIFICATION_FAILED_DIRECTORY_NOT_LISTABLE",
        )),
        "write_file" => Some(("VERIFIED_FILE_WRITTEN", "VERIFICATION_FAILED_FILE_NOT_WRITTEN")),
        "run_command" => Some(("VERIFIED_ACTION_EFFECT", "VERIFICATION_FAILED_ACTION_EFFECT")),
        _ => None,
    }
}

fn target_path(request: &Value) -> Option<&str> {
    request
        .get("path")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
}

fn read_file_probe(request: &Value) -> Option<bool> {
    let path = Path::new(target_path(request)?);
    Some(match std::fs::metadata(path) {
        Ok(meta) if meta.is_file() => std::fs::read(path)
            .map(|bytes| std::str::from_utf8(&bytes).is_ok())
            .unwrap_or(false),
        _ => false,
    })
}

fn list_directory_probe(request: &Value) -> Option<bool> {
    let path = Path::new(target_path(request)?);
    Some(match std::fs::metadata(path) {
        Ok(meta) if meta.is_dir() => std::fs::read_dir(path).is_ok(),
        _ => false,
    })
}

fn write_file_probe(request: &Value) -> Option<bool> {
    let path = Path::new(target_path(request)?);
    let content = request.get("content").and_then(Value::as_str)?;
    Some(match std::fs::metadata(path) {
        Ok(meta) if meta.is_file() => std::fs::read(path)
            .map(|bytes| bytes == content.as_bytes())
            .unwrap_or(false),
        _ => false,
    })
}

pub fn probe(request: &Value, system: Option<&str>, runner: Option<ProbeRunner>) -> Option<bool> {
    match request.get("action").and_then(Value::as_str)? {
        "open_app" => is_running(request, system, runner),
        "open_url" | "run_command" => None,
        "read_file" => read_file_probe(request),
        "list_directory" => list_directory_probe(request),
        "write_file" => write_file_probe(request),
        _ => None,
    }
}
