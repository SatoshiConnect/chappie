//! CHAPPIE local control for macOS, Linux and Windows: allowlisted,
//! approval-gated, no shell.
//!
//! Mission 1 actions: open_app, open_url.
//! Mission 2 actions: read_file, list_directory, write_file, run_command.
//! They have strict fields and validation. Real approved execution lives in
//! `execute_mission2_with` and `execute_approved` (used by the local agent
//! after the broker records approval). The legacy `execute_with` helper keeps
//! Mission 1 launches only and fails closed for Mission 2 actions.

use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use url::Url;

pub const ALLOWED_APPS: [&str; 7] = [
    "Safari",
    "TextEdit",
    "Finder",
    "Firefox",
    "Files",
    "Notepad",
    "Explorer",
];
pub const MAX_URL_LENGTH: usize = 2048;
pub const MAX_PATH_LENGTH: usize = 1024;
pub const MAX_CONTENT_BYTES: usize = 1024;
pub const MAX_ARGV_LENGTH: usize = 8;
pub const MAX_ARG_LENGTH: usize = 512;

/// Exact proposal fields for each action. task_id is optional in classify and
/// required by the agent and the gateway.
pub fn action_fields(action: &str) -> Option<&'static [&'static str]> {
    match action {
        "open_app" => Some(&["task_id", "action", "app"]),
        "open_url" => Some(&["task_id", "action", "url"]),
        "read_file" => Some(&["task_id", "action", "path"]),
        "list_directory" => Some(&["task_id", "action", "path"]),
        "write_file" => Some(&["task_id", "action", "path", "content"]),
        "run_command" => Some(&["task_id", "action", "argv"]),
        _ => None,
    }
}

pub fn all_allowed_fields() -> HashSet<&'static str> {
    let mut set = HashSet::new();
    for action in [
        "open_app",
        "open_url",
        "read_file",
        "list_directory",
        "write_file",
        "run_command",
    ] {
        for field in action_fields(action).unwrap() {
            set.insert(*field);
        }
    }
    set
}

pub fn executable_action(action: &str) -> bool {
    matches!(action, "open_app" | "open_url")
}

pub fn default_file_roots() -> Vec<PathBuf> {
    let home = crate::util::home_dir();
    ["Documents", "Desktop", "Downloads"]
        .iter()
        .map(|name| home.join(name))
        .collect()
}

fn expand_tilde(value: &str) -> PathBuf {
    if value == "~" {
        return crate::util::home_dir();
    }
    if let Some(rest) = value.strip_prefix("~/") {
        return crate::util::home_dir().join(rest);
    }
    PathBuf::from(value)
}

/// Absolute path check that accepts POSIX paths on Unix and drive/UNC paths on
/// Windows. Relative paths are always rejected.
fn is_absolute_path(text: &str) -> bool {
    #[cfg(windows)]
    {
        Path::new(text).is_absolute()
    }
    #[cfg(not(windows))]
    {
        text.starts_with('/')
    }
}

fn has_dot_segment(text: &str) -> bool {
    text.split(|c| c == '/' || c == '\\')
        .any(|part| part == "." || part == "..")
}

/// Resolve an absolute path like `Path.resolve(strict=False)`: follow
/// symlinks on the longest existing prefix, then normalize the rest.
fn resolve_path(path: &Path) -> Result<PathBuf, ()> {
    let mut existing = path.to_path_buf();
    let mut tail: Vec<std::ffi::OsString> = Vec::new();
    loop {
        match std::fs::canonicalize(&existing) {
            Ok(mut resolved) => {
                for part in tail.iter().rev() {
                    resolved.push(part);
                }
                return Ok(resolved);
            }
            Err(_) => {
                match existing.file_name() {
                    Some(name) => {
                        tail.push(name.to_os_string());
                        if !existing.pop() {
                            return Err(());
                        }
                    }
                    None => return Err(()),
                }
            }
        }
    }
}

fn allowed_roots(roots: Option<&[PathBuf]>) -> Vec<PathBuf> {
    let defaults;
    let source: &[PathBuf] = match roots {
        Some(r) => r,
        None => {
            defaults = default_file_roots();
            &defaults
        }
    };
    let mut resolved = Vec::new();
    for root in source {
        let root_str = root.to_string_lossy().to_string();
        let expanded = if root_str.starts_with('~') {
            expand_tilde(&root_str)
        } else {
            root.clone()
        };
        if let Ok(r) = resolve_path(&expanded) {
            resolved.push(r);
        }
    }
    resolved
}

fn path_is_under(candidate: &Path, root: &Path) -> bool {
    candidate == root || candidate.starts_with(root)
}

/// Lexically normalize a path that has no `.`/`..` segments left.
fn lexical_normalize(path: &Path) -> PathBuf {
    let mut result = PathBuf::new();
    for component in path.components() {
        match component {
            Component::ParentDir => {
                result.pop();
            }
            Component::CurDir => {}
            other => result.push(other.as_os_str()),
        }
    }
    result
}

fn checked_path(value: Option<&Value>, roots: &[PathBuf]) -> Result<PathBuf, &'static str> {
    let Some(value) = value else {
        return Err("INVALID_PATH");
    };
    let Some(text) = value.as_str() else {
        return Err("INVALID_PATH");
    };
    if text.is_empty() || text.chars().count() > MAX_PATH_LENGTH {
        return Err("INVALID_PATH");
    }
    if crate::util::has_control(text) || !is_absolute_path(text) {
        return Err("INVALID_PATH");
    }
    if has_dot_segment(text) {
        return Err("PATH_NOT_ALLOWED");
    }
    let resolved = match resolve_path(Path::new(text)) {
        Ok(r) => lexical_normalize(&r),
        Err(_) => return Err("INVALID_PATH"),
    };
    for root in allowed_roots(Some(roots)) {
        if path_is_under(&resolved, &root) {
            return Ok(resolved);
        }
    }
    Err("PATH_NOT_ALLOWED")
}

fn classify_path(value: Option<&Value>, roots: &[PathBuf]) -> &'static str {
    match checked_path(value, roots) {
        Ok(_) => "APPROVAL_REQUIRED",
        Err(code) => code,
    }
}

/// Re-check the path against the same roots at execution time.
fn resolve_request_path(request: &Value, roots: Option<&[PathBuf]>) -> Result<PathBuf, &'static str> {
    let defaults;
    let source: &[PathBuf] = match roots {
        Some(r) => r,
        None => {
            defaults = default_file_roots();
            &defaults
        }
    };
    checked_path(request.get("path"), source)
}

fn classify_content(value: Option<&Value>) -> &'static str {
    let Some(value) = value else {
        return "INVALID_CONTENT";
    };
    let Some(text) = value.as_str() else {
        return "INVALID_CONTENT";
    };
    if text.as_bytes().len() > MAX_CONTENT_BYTES {
        return "INVALID_CONTENT";
    }
    if text
        .chars()
        .any(|c| ((c as u32) < 32 && c != '\n' && c != '\t') || (c as u32) == 127)
    {
        return "INVALID_CONTENT";
    }
    "APPROVAL_REQUIRED"
}

#[cfg(not(windows))]
const SHELL_METACHARS: &str = ";|&$`<>(){}[]*?~\\'\"";
#[cfg(windows)]
const SHELL_METACHARS_WINDOWS: &str = ";|&$`<>(){}[]*?~'\"";

fn has_shell_metachars(arg: &str) -> bool {
    #[cfg(windows)]
    let banned = SHELL_METACHARS_WINDOWS;
    #[cfg(not(windows))]
    let banned = SHELL_METACHARS;
    arg.chars().any(|c| banned.contains(c))
}

struct CommandSpec {
    flags: &'static [&'static str],
    min_paths: usize,
    max_paths: usize,
}

fn command_spec(name: &str) -> Option<CommandSpec> {
    match name {
        "pwd" | "date" | "whoami" => Some(CommandSpec {
            flags: &[],
            min_paths: 0,
            max_paths: 0,
        }),
        "ls" => Some(CommandSpec {
            flags: &["-l", "-a", "-la", "-al"],
            min_paths: 1,
            max_paths: 1,
        }),
        "cat" => Some(CommandSpec {
            flags: &[],
            min_paths: 1,
            max_paths: 1,
        }),
        "wc" => Some(CommandSpec {
            flags: &["-l", "-w", "-c"],
            min_paths: 1,
            max_paths: 1,
        }),
        _ => None,
    }
}

fn classify_argv(value: Option<&Value>, roots: &[PathBuf]) -> &'static str {
    let Some(value) = value else {
        return "INVALID_ARGV";
    };
    if value.is_string() {
        return "SHELL_NOT_ALLOWED";
    }
    let Some(items) = value.as_array() else {
        return "INVALID_ARGV";
    };
    if items.is_empty() || items.len() > MAX_ARGV_LENGTH {
        return "INVALID_ARGV";
    }
    for item in items {
        let Some(arg) = item.as_str() else {
            return "INVALID_ARGV";
        };
        if arg.is_empty() || arg.chars().count() > MAX_ARG_LENGTH {
            return "INVALID_ARGV";
        }
        if crate::util::has_control(arg) || has_shell_metachars(arg) {
            return "SHELL_NOT_ALLOWED";
        }
    }
    let name = items[0].as_str().unwrap();
    let Some(spec) = command_spec(name) else {
        return "COMMAND_NOT_ALLOWED";
    };
    let mut paths: Vec<&str> = Vec::new();
    for item in &items[1..] {
        let arg = item.as_str().unwrap();
        if arg.starts_with('-') {
            if !spec.flags.contains(&arg) {
                return "ARG_NOT_ALLOWED";
            }
        } else {
            paths.push(arg);
        }
    }
    if paths.len() < spec.min_paths || paths.len() > spec.max_paths {
        return "INVALID_ARGV";
    }
    for path in paths {
        let reason = classify_path(Some(&Value::String(path.to_string())), roots);
        if reason != "APPROVAL_REQUIRED" {
            return reason;
        }
    }
    "APPROVAL_REQUIRED"
}

fn valid_url(value: Option<&Value>) -> bool {
    let Some(value) = value else {
        return false;
    };
    let Some(text) = value.as_str() else {
        return false;
    };
    if text.is_empty() || text.chars().count() > MAX_URL_LENGTH {
        return false;
    }
    if crate::util::has_control(text) || text.chars().any(|c| c.is_whitespace()) {
        return false;
    }
    let Ok(parsed) = Url::parse(text) else {
        return false;
    };
    if parsed.scheme() != "https" {
        return false;
    }
    if parsed.host_str().map(|h| h.is_empty()).unwrap_or(true) {
        return false;
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return false;
    }
    true
}

pub fn classify_with_roots(request: &Value, roots: Option<&[PathBuf]>) -> &'static str {
    let default_roots_value;
    let roots_slice: &[PathBuf] = match roots {
        Some(r) => r,
        None => {
            default_roots_value = default_file_roots();
            &default_roots_value
        }
    };
    let Some(obj) = request.as_object() else {
        return "INVALID_REQUEST";
    };
    let Some(action) = obj.get("action").and_then(Value::as_str) else {
        return "ACTION_NOT_ALLOWED";
    };
    let Some(fields) = action_fields(action) else {
        return "ACTION_NOT_ALLOWED";
    };
    let field_set: HashSet<&str> = fields.iter().copied().collect();
    let keys: HashSet<&str> = obj.keys().map(|k| k.as_str()).collect();
    if keys.difference(&field_set).next().is_some() {
        return "INVALID_FIELDS";
    }
    let required: HashSet<&str> = fields
        .iter()
        .copied()
        .filter(|f| *f != "task_id")
        .collect();
    if required.difference(&keys).next().is_some() {
        return "INVALID_FIELDS";
    }
    match action {
        "open_app" => match obj.get("app").and_then(Value::as_str) {
            Some(app) if ALLOWED_APPS.contains(&app) => "APPROVAL_REQUIRED",
            _ => "APP_NOT_ALLOWED",
        },
        "open_url" => {
            if valid_url(obj.get("url")) {
                "APPROVAL_REQUIRED"
            } else {
                "INVALID_URL"
            }
        }
        "read_file" | "list_directory" => classify_path(obj.get("path"), roots_slice),
        "write_file" => {
            let reason = classify_path(obj.get("path"), roots_slice);
            if reason != "APPROVAL_REQUIRED" {
                return reason;
            }
            classify_content(obj.get("content"))
        }
        "run_command" => classify_argv(obj.get("argv"), roots_slice),
        _ => "ACTION_NOT_ALLOWED",
    }
}

pub fn classify(request: &Value) -> &'static str {
    classify_with_roots(request, None)
}

pub type Runner<'a> = &'a dyn Fn(&[String]) -> Result<i32, String>;

/// Program name for an allowlisted app on a given desktop platform.
pub fn app_program(system: &str, app: &str) -> Option<&'static str> {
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

fn launch_args(system: &str, action: &str, request: &Value) -> Result<Vec<String>, &'static str> {
    let app = request.get("app").and_then(Value::as_str).unwrap_or("");
    let url = request.get("url").and_then(Value::as_str).unwrap_or("");
    match (system, action) {
        ("Darwin", "open_app") => Ok(vec!["open".to_string(), "-a".to_string(), app.to_string()]),
        ("Darwin", "open_url") => Ok(vec!["open".to_string(), url.to_string()]),
        ("Linux", "open_app") => match app_program(system, app) {
            Some(program) => Ok(vec![program.to_string()]),
            None => Err("APP_NOT_AVAILABLE"),
        },
        ("Linux", "open_url") => Ok(vec!["xdg-open".to_string(), url.to_string()]),
        ("Windows", "open_app") => match app_program(system, app) {
            Some(program) => Ok(vec![program.to_string()]),
            None => Err("APP_NOT_AVAILABLE"),
        },
        ("Windows", "open_url") => Ok(vec![
            "rundll32".to_string(),
            "url.dll,FileProtocolHandler".to_string(),
            url.to_string(),
        ]),
        ("Darwin" | "Linux" | "Windows", _) => Err("ACTION_NOT_ALLOWED"),
        _ => Err("UNSUPPORTED_PLATFORM"),
    }
}

pub fn execute_with(
    request: &Value,
    approved: bool,
    system: Option<&str>,
    runner: Option<Runner>,
) -> Value {
    let reason = classify(request);
    if reason != "APPROVAL_REQUIRED" {
        return json!({"executed": false, "reason_code": reason});
    }
    if !approved {
        return json!({"executed": false, "reason_code": "APPROVAL_REQUIRED"});
    }
    let action = request.get("action").and_then(Value::as_str).unwrap_or("");
    if !executable_action(action) {
        return json!({"executed": false, "reason_code": "EXECUTION_NOT_IMPLEMENTED"});
    }
    let system = match system {
        Some(value) => value,
        None => crate::util::current_system(),
    };
    let args = match launch_args(system, action, request) {
        Ok(args) => args,
        Err(code) => return json!({"executed": false, "reason_code": code}),
    };
    let result = match runner {
        Some(run) => run(&args),
        None => crate::util::run_command_timeout(&args, 15, None).map(|(code, _)| code),
    };
    match result {
        Ok(0) => json!({"executed": true, "reason_code": "EXECUTED"}),
        _ => json!({"executed": false, "reason_code": "EXECUTION_FAILED"}),
    }
}

pub fn execute(request: &Value, approved: bool) -> Value {
    execute_with(request, approved, None, None)
}

pub const MAX_READ_BYTES: usize = 1024 * 1024;
pub const MAX_STDOUT_BYTES: usize = 64 * 1024;
pub const MAX_LIST_ENTRIES: usize = 1000;

/// Injected command runner: returns (exit code, stdout). No shell is used.
pub type CommandRunner<'a> = &'a dyn Fn(&[String]) -> Result<(i32, String), String>;

fn execution_failed() -> Value {
    json!({"executed": false, "reason_code": "EXECUTION_FAILED"})
}

fn truncate_stdout(mut stdout: String) -> (String, bool) {
    if stdout.len() <= MAX_STDOUT_BYTES {
        return (stdout, false);
    }
    let mut end = MAX_STDOUT_BYTES;
    while end > 0 && !stdout.is_char_boundary(end) {
        end -= 1;
    }
    stdout.truncate(end);
    (stdout, true)
}

fn execute_read_file(request: &Value, roots: Option<&[PathBuf]>) -> Value {
    let path = match resolve_request_path(request, roots) {
        Ok(path) => path,
        Err(code) => return json!({"executed": false, "reason_code": code}),
    };
    let metadata = match std::fs::metadata(&path) {
        Ok(metadata) => metadata,
        Err(_) => return execution_failed(),
    };
    if !metadata.is_file() {
        return execution_failed();
    }
    if metadata.len() > MAX_READ_BYTES as u64 {
        return json!({"executed": false, "reason_code": "FILE_TOO_LARGE"});
    }
    match std::fs::read_to_string(&path) {
        Ok(content) => json!({
            "executed": true,
            "reason_code": "EXECUTED",
            "output": content
        }),
        Err(_) => execution_failed(),
    }
}

fn execute_list_directory(request: &Value, roots: Option<&[PathBuf]>) -> Value {
    let path = match resolve_request_path(request, roots) {
        Ok(path) => path,
        Err(code) => return json!({"executed": false, "reason_code": code}),
    };
    let metadata = match std::fs::metadata(&path) {
        Ok(metadata) => metadata,
        Err(_) => return execution_failed(),
    };
    if !metadata.is_dir() {
        return execution_failed();
    }
    let entries_iter = match std::fs::read_dir(&path) {
        Ok(iter) => iter,
        Err(_) => return execution_failed(),
    };
    let mut entries: Vec<String> = Vec::new();
    let mut truncated = false;
    for entry in entries_iter {
        let Ok(entry) = entry else {
            return execution_failed();
        };
        if entries.len() >= MAX_LIST_ENTRIES {
            truncated = true;
            break;
        }
        entries.push(entry.file_name().to_string_lossy().to_string());
    }
    entries.sort();
    let count = entries.len();
    json!({
        "executed": true,
        "reason_code": "EXECUTED",
        "output": {"entries": entries, "count": count, "truncated": truncated}
    })
}

fn execute_write_file(request: &Value, roots: Option<&[PathBuf]>) -> Value {
    let path = match resolve_request_path(request, roots) {
        Ok(path) => path,
        Err(code) => return json!({"executed": false, "reason_code": code}),
    };
    let Some(content) = request.get("content").and_then(Value::as_str) else {
        return json!({"executed": false, "reason_code": "INVALID_CONTENT"});
    };
    if content.as_bytes().len() > MAX_CONTENT_BYTES {
        return json!({"executed": false, "reason_code": "INVALID_CONTENT"});
    }
    match std::fs::write(&path, content.as_bytes()) {
        Ok(_) => json!({
            "executed": true,
            "reason_code": "EXECUTED",
            "output": {"path": path.to_string_lossy().to_string(), "bytes": content.as_bytes().len()}
        }),
        Err(_) => execution_failed(),
    }
}

fn execute_run_command(
    request: &Value,
    roots: Option<&[PathBuf]>,
    runner: Option<CommandRunner>,
) -> Value {
    let classification = classify_with_roots(request, roots);
    if classification != "APPROVAL_REQUIRED" {
        return json!({"executed": false, "reason_code": classification});
    }
    let argv: Vec<String> = match request.get("argv").and_then(Value::as_array) {
        Some(items) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                match item.as_str() {
                    Some(arg) => out.push(arg.to_string()),
                    None => return json!({"executed": false, "reason_code": "INVALID_ARGV"}),
                }
            }
            out
        }
        None => return json!({"executed": false, "reason_code": "INVALID_ARGV"}),
    };
    let result = match runner {
        Some(run) => run(&argv),
        None => crate::util::run_command_timeout(&argv, 15, None),
    };
    let (code, stdout) = match result {
        Ok((code, stdout)) => (code, stdout),
        Err(_) => return execution_failed(),
    };
    let (stdout, truncated) = truncate_stdout(stdout);
    if code == 0 {
        json!({
            "executed": true,
            "reason_code": "EXECUTED",
            "output": {"exit_code": code, "stdout": stdout, "truncated": truncated}
        })
    } else {
        json!({
            "executed": false,
            "reason_code": "EXECUTION_FAILED",
            "output": {"exit_code": code, "stdout": stdout, "truncated": truncated}
        })
    }
}

/// Real execution for Mission 2 actions. Caller must have recorded approval.
/// The request is re-validated here, and file paths are re-checked at execution.
pub fn execute_mission2_with(
    request: &Value,
    approved: bool,
    roots: Option<&[PathBuf]>,
    runner: Option<CommandRunner>,
) -> Value {
    let reason = classify_with_roots(request, roots);
    if reason != "APPROVAL_REQUIRED" {
        return json!({"executed": false, "reason_code": reason});
    }
    if !approved {
        return json!({"executed": false, "reason_code": "APPROVAL_REQUIRED"});
    }
    let action = request.get("action").and_then(Value::as_str).unwrap_or("");
    match action {
        "read_file" => execute_read_file(request, roots),
        "list_directory" => execute_list_directory(request, roots),
        "write_file" => execute_write_file(request, roots),
        "run_command" => execute_run_command(request, roots, runner),
        _ => json!({"executed": false, "reason_code": "EXECUTION_NOT_IMPLEMENTED"}),
    }
}

/// Default approved executor for the local agent: real Mission 2 actions and
/// the allowlisted Mission 1 launches. No shell is used.
pub fn execute_approved(request: &Value, approved: bool) -> Value {
    let action = request.get("action").and_then(Value::as_str).unwrap_or("");
    if matches!(action, "read_file" | "list_directory" | "write_file" | "run_command") {
        execute_mission2_with(request, approved, None, None)
    } else {
        execute_with(request, approved, None, None)
    }
}

/// Dry-run JSONL CLI helper.
pub fn jsonl_decide(line: &str) -> Value {
    match serde_json::from_str::<Value>(line) {
        Ok(req) => json!({"executed": false, "reason_code": classify(&req)}),
        Err(_) => json!({"executed": false, "reason_code": "INVALID_JSON"}),
    }
}

/// Build a proposal object with sorted keys for an action request.
pub fn proposal_from_request(request: &Value) -> Option<Map<String, Value>> {
    let obj = request.as_object()?;
    let action = obj.get("action")?.as_str()?;
    let fields = action_fields(action)?;
    let keys: HashSet<&str> = obj.keys().map(|k| k.as_str()).collect();
    let field_set: HashSet<&str> = fields.iter().copied().collect();
    if keys != field_set {
        return None;
    }
    let mut out = Map::new();
    for field in fields.iter() {
        out.insert((*field).to_string(), obj.get(*field).unwrap().clone());
    }
    Some(out)
}

/// Allowed action names (for gateways).
pub fn action_names() -> &'static [&'static str] {
    &[
        "open_app",
        "open_url",
        "read_file",
        "list_directory",
        "write_file",
        "run_command",
    ]
}

/// Allowed commands map helper used by tests/documentation.
pub fn allowed_commands() -> HashMap<&'static str, (Vec<&'static str>, usize, usize)> {
    let mut m = HashMap::new();
    m.insert("pwd", (vec![], 0, 0));
    m.insert("date", (vec![], 0, 0));
    m.insert("whoami", (vec![], 0, 0));
    m.insert("ls", (vec!["-l", "-a", "-la", "-al"], 1, 1));
    m.insert("cat", (vec![], 1, 1));
    m.insert("wc", (vec!["-l", "-w", "-c"], 1, 1));
    m
}

/// For callers that want to add a field table entry at compile time only.
pub fn required_fields(action: &str) -> Option<Vec<&'static str>> {
    action_fields(action).map(|fields| {
        fields
            .iter()
            .copied()
            .filter(|f| *f != "task_id")
            .collect()
    })
}
