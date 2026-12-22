//! Read-only CHAPPIE macOS environment diagnostics. No install or permission prompts.
use crate::util::current_system;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

fn default_which(tool: &str) -> Option<String> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let candidate = dir.join(tool);
        if candidate.is_file() {
            return Some(candidate.to_string_lossy().to_string());
        }
    }
    None
}

fn default_home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn diagnose(
    system: Option<&str>,
    home: Option<&Path>,
    which: Option<&dyn Fn(&str) -> Option<String>>,
) -> Value {
    let system = match system {
        Some(value) => value,
        None => current_system(),
    };
    let home_buf;
    let home = match home {
        Some(h) => h,
        None => {
            home_buf = default_home();
            &home_buf
        }
    };
    let which_fn: &dyn Fn(&str) -> Option<String> = match which {
        Some(f) => f,
        None => &default_which,
    };
    let osascript = which_fn("osascript").is_some();
    let open = which_fn("open").is_some();
    let home_exists = home.is_dir();
    let macos = system == "Darwin";
    let checks = json!({
        "macos": macos,
        "rust_supported": true,
        "osascript_available": osascript,
        "open_available": open,
        "home_exists": home_exists,
        "sqlite_available": true
    });
    let ready = macos && osascript && open && home_exists;
    let macos_version = if macos {
        crate::util::run_command_timeout(
            &["sw_vers".to_string(), "-productVersion".to_string()],
            2,
            None,
        )
        .map(|(_, out)| out.trim().to_string())
        .unwrap_or_default()
    } else {
        String::new()
    };
    json!({
        "component": "chappie-local-control",
        "platform": system,
        "macos_version": macos_version,
        "runtime_version": env!("CARGO_PKG_VERSION"),
        "checks": checks,
        "ready_for_interactive_demo": ready,
        "limitations": [
            "Does not test GUI permissions",
            "Does not test application launch",
            "Does not install dependencies",
            "No agent/LLM integration"
        ]
    })
}
