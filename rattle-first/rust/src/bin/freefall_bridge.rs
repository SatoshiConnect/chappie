//! CHAPPIE -> Freefall: local, dry-run-only bridge.
//! This command deliberately never forwards --live or arbitrary CLI flags.
use std::process::{Command, Stdio};
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() != 1 || args[0].trim().is_empty() || args[0].starts_with('-') {
        eprintln!("Usage: freefall_bridge 'describe desktop task' (dry-run only)");
        std::process::exit(2);
    }
    let task = &args[0];
    if task.len() > 4096 || task.chars().any(|c| c == '\0' || (c.is_control() && c != '\n')) {
        eprintln!("Invalid task input");
        std::process::exit(2);
    }
    let binary = std::env::var("CHAPPIE_FREEFALL_BIN").unwrap_or_else(|_| "freefall".into());
    // Never invoke a shell. Freefall's CLI defaults to dry-run unless --live is passed.
    let result = Command::new(binary).arg("run").arg("--dry-run").arg("--text").arg(task)
        .stdin(Stdio::null()).status();
    match result {
        Ok(status) => std::process::exit(status.code().unwrap_or(1)),
        Err(err) => { eprintln!("Freefall unavailable: {err}"); std::process::exit(127); }
    }
}
