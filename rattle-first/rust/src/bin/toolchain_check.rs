//! Fail-closed Rattle toolchain discovery for macOS, Linux and Windows.
//! It never downloads or executes a compiler.
//!
//! Usage:
//!   toolchain_check [pin_file] [--field repository|pinned_commit|license]
use chappie::util::{current_system, run_command_timeout};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

const PIN_KEYS: [&str; 4] = ["repository", "pinned_commit", "license", "requirements"];

fn round1(value: f64) -> f64 {
    (value * 10.0).round() / 10.0
}

fn load_pin(path: &Path) -> Option<Value> {
    let text = std::fs::read_to_string(path).ok()?;
    let pin: Value = serde_json::from_str(&text).ok()?;
    let obj = pin.as_object()?;
    if !PIN_KEYS.iter().all(|key| obj.contains_key(*key)) {
        return None;
    }
    Some(pin)
}

fn default_pin_path() -> PathBuf {
    for candidate in [
        "toolchain/upstream.json",
        "../toolchain/upstream.json",
        "../../toolchain/upstream.json",
    ] {
        let path = PathBuf::from(candidate);
        if path.is_file() {
            return path;
        }
    }
    PathBuf::from("toolchain/upstream.json")
}

fn memory_gib() -> Option<f64> {
    match current_system() {
        "Linux" => {
            let text = std::fs::read_to_string("/proc/meminfo").ok()?;
            let line = text.lines().find(|line| line.starts_with("MemTotal:"))?;
            let kb: f64 = line.split_whitespace().nth(1)?.parse().ok()?;
            Some(round1(kb / (1024.0 * 1024.0)))
        }
        "Darwin" => {
            let args = vec![
                "sysctl".to_string(),
                "-n".to_string(),
                "hw.memsize".to_string(),
            ];
            let (code, out) = run_command_timeout(&args, 2, None).ok()?;
            if code != 0 {
                return None;
            }
            let bytes: f64 = out.trim().parse().ok()?;
            Some(round1(bytes / 1024.0_f64.powi(3)))
        }
        _ => None,
    }
}

fn disk_free_gib(path: &str) -> Option<f64> {
    match current_system() {
        "Linux" | "Darwin" => {
            let args = vec!["df".to_string(), "-Pk".to_string(), path.to_string()];
            let (code, out) = run_command_timeout(&args, 5, None).ok()?;
            if code != 0 {
                return None;
            }
            let line = out.lines().nth(1)?;
            let kb: f64 = line.split_whitespace().nth(3)?.parse().ok()?;
            Some(round1(kb / (1024.0 * 1024.0)))
        }
        "Windows" => {
            let script = "(Get-PSDrive -Name ($env:SystemDrive.TrimEnd(':'))).Free";
            let args = vec![
                "powershell.exe".to_string(),
                "-NoProfile".to_string(),
                "-NonInteractive".to_string(),
                "-Command".to_string(),
                script.to_string(),
            ];
            let (code, out) = run_command_timeout(&args, 5, None).ok()?;
            if code != 0 {
                return None;
            }
            let bytes: f64 = out.trim().parse().ok()?;
            Some(round1(bytes / 1024.0_f64.powi(3)))
        }
        _ => None,
    }
}

fn rattle_binary() -> Option<String> {
    let from_env = std::env::var("RATTLE_BIN").ok().filter(|value| !value.is_empty());
    let candidate = from_env.or_else(|| {
        let path = std::env::var_os("PATH")?;
        let names: &[&str] = if cfg!(windows) {
            &["rattle.exe", "rattle"]
        } else {
            &["rattle"]
        };
        for dir in std::env::split_paths(&path) {
            for name in names {
                let candidate = dir.join(name);
                if candidate.is_file() {
                    return Some(candidate.to_string_lossy().to_string());
                }
            }
        }
        None
    });
    candidate.filter(|value| Path::new(value).is_file())
}

fn report(pin_path: &Path) -> Value {
    let pin = load_pin(pin_path);
    let system = current_system();
    let arch = match std::env::consts::ARCH {
        "x86_64" => "x86_64",
        "aarch64" => "arm64",
        other => other,
    };
    let target_supported = system == "Linux" && arch == "x86_64";
    let empty = serde_json::Map::new();
    let requirements = pin
        .as_ref()
        .and_then(|value| value.get("requirements"))
        .and_then(Value::as_object)
        .unwrap_or(&empty);
    let req = |key: &str, default: f64| -> f64 {
        requirements
            .get(key)
            .and_then(Value::as_f64)
            .unwrap_or(default)
    };
    let work_memory = req("work_memory_gib", 16.0);
    let bootstrap_memory = req("bootstrap_memory_gib", 32.0);
    let work_disk = req("disk_gib", 10.0);
    let memory = memory_gib();
    let disk = disk_free_gib(".");
    let executable = rattle_binary();
    let pin_field = |key: &str| -> Option<String> {
        pin.as_ref()
            .and_then(|value| value.get(key))
            .and_then(Value::as_str)
            .map(str::to_string)
    };
    let pin_loaded = pin.is_some();
    let ready_for_official_compiler_test = executable.is_some()
        && target_supported
        && pin_loaded
        && memory.map(|value| value >= work_memory).unwrap_or(false);
    let ready_for_bootstrap = target_supported
        && pin_loaded
        && memory.map(|value| value >= bootstrap_memory).unwrap_or(false)
        && disk.map(|value| value >= work_disk).unwrap_or(false);
    json!({
        "platform": system,
        "architecture": arch,
        "upstream_repository": pin_field("repository"),
        "upstream_commit": pin_field("pinned_commit"),
        "upstream_license": pin_field("license"),
        "upstream_pin_loaded": pin_loaded,
        "official_target_supported": target_supported,
        "host_memory_gib": memory,
        "host_disk_free_gib": disk,
        "work_memory_supported": memory.map(|value| value >= work_memory).unwrap_or(false),
        "bootstrap_memory_supported": memory.map(|value| value >= bootstrap_memory).unwrap_or(false),
        "bootstrap_disk_supported": disk.map(|value| value >= work_disk).unwrap_or(false),
        "rattle_binary": executable,
        "ready_for_official_compiler_test": ready_for_official_compiler_test,
        "ready_for_bootstrap": ready_for_bootstrap,
        "formal_proofs_verified": false,
        "note": "Tool discovery only. No compiler execution or proof is implied."
    })
}

fn main() {
    let mut pin_path = default_pin_path();
    let mut field: Option<String> = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--field" {
            match args.next() {
                Some(value) => field = Some(value),
                None => std::process::exit(1),
            }
        } else if arg == "--pin" {
            match args.next() {
                Some(value) => pin_path = PathBuf::from(value),
                None => std::process::exit(1),
            }
        } else {
            pin_path = PathBuf::from(arg);
        }
    }
    if let Some(field) = field {
        if !["repository", "pinned_commit", "license"].contains(&field.as_str()) {
            std::process::exit(1);
        }
        let value = load_pin(&pin_path).and_then(|pin| {
            pin.get(&field)
                .and_then(Value::as_str)
                .map(str::to_string)
        });
        match value {
            Some(text) => println!("{}", text),
            None => std::process::exit(1),
        }
        return;
    }
    println!(
        "{}",
        serde_json::to_string_pretty(&report(&pin_path)).unwrap_or_default()
    );
}
