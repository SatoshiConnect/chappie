//! Read-only CHAPPIE environment diagnostics for macOS, Linux and Windows.
//! No install or permission prompts.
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
    crate::util::home_dir()
}

fn approval_tool(system: &str) -> Option<&'static str> {
    match system {
        "Darwin" => Some("osascript"),
        "Linux" => Some("zenity"),
        "Windows" => Some("powershell.exe"),
        _ => None,
    }
}

fn launcher_tool(system: &str) -> Option<&'static str> {
    match system {
        "Darwin" => Some("open"),
        "Linux" => Some("xdg-open"),
        "Windows" => Some("rundll32"),
        _ => None,
    }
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
    let supported = approval_tool(system).is_some();
    let approval = approval_tool(system)
        .map(|tool| which_fn(tool).is_some())
        .unwrap_or(false);
    let launcher = launcher_tool(system)
        .map(|tool| which_fn(tool).is_some())
        .unwrap_or(false);
    let home_exists = home.is_dir();
    let macos = system == "Darwin";
    let checks = json!({
        "macos": macos,
        "platform_supported": supported,
        "rust_supported": true,
        "approval_tool_available": approval,
        "launcher_available": launcher,
        "home_exists": home_exists,
        "sqlite_available": true
    });
    let ready = supported && approval && launcher && home_exists;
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
