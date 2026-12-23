//! CHAPPIE local-only command runner. No server, shell, or autonomous execution.
//!
//! Every request goes through DurableBroker: single-use nonce, expiry, user
//! decision recorded in the ledger, and execution only when the broker records
//! approval before expiry. One process at a time via InstanceLock.
use crate::action_verifier::{probe as action_probe, verification_codes};
use crate::durable_broker::DurableBroker;
use crate::emergency_stop::{is_engaged, EMERGENCY_STOP_ACTIVE};
use crate::instance_lock::{InstanceLock, LockError};
use crate::journal::TaskJournal;
use crate::local_control::{all_allowed_fields, classify, proposal_from_request};
use crate::mac_approval::request_consent;
use crate::util::{home_dir, uuid_v4};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::Path;

pub type OutcomeFn<'a> = &'a dyn Fn(&Value) -> Result<Value, String>;
pub type ExecutorFn<'a> = &'a dyn Fn(&Value, bool) -> Result<Value, String>;
pub type ProbeFn<'a> = &'a dyn Fn(&Value) -> Result<Option<bool>, String>;

pub struct ProcessOptions<'a> {
    pub approval: Option<OutcomeFn<'a>>,
    pub probe: Option<ProbeFn<'a>>,
    pub consent: Option<OutcomeFn<'a>>,
    pub executor: Option<ExecutorFn<'a>>,
    pub clock: Option<Box<dyn Fn() -> f64>>,
    pub ttl_seconds: i64,
}

impl Default for ProcessOptions<'_> {
    fn default() -> Self {
        Self {
            approval: None,
            probe: None,
            consent: None,
            executor: None,
            clock: None,
            ttl_seconds: 60,
        }
    }
}

fn safe_probe(probe: ProbeFn, request: &Value) -> Option<bool> {
    match probe(request) {
        Ok(value) => value,
        Err(_) => None,
    }
}

fn audit_code(reason: &str) -> String {
    if !reason.is_empty() && reason.chars().count() <= 64 {
        reason.to_string()
    } else {
        "UNKNOWN_REASON".to_string()
    }
}

fn default_probe(request: &Value) -> Result<Option<bool>, String> {
    Ok(action_probe(request, None, None))
}

fn fail(journal: &TaskJournal, broker: &DurableBroker, task_id: &str, reason: &str) -> Value {
    let code = audit_code(reason);
    let terminal_or_rejected: HashSet<&str> = [
        "DENIED",
        "EXPIRED",
        "CANCELLED",
        "MISMATCH",
        "RECORDED",
        "UNKNOWN_OR_USED_NONCE",
        "INVALID_NONCE",
        "INVALID_DECISION",
    ]
    .into_iter()
    .collect();
    if !terminal_or_rejected.contains(code.as_str()) {
        broker.record_result(task_id, &code);
    }
    journal.transition(&uuid_v4(), task_id, "FAILED", false, Some(1));
    json!({"ok": false, "task_id": task_id, "state": "FAILED", "reason_code": code})
}

fn stop_gate(
    journal: &TaskJournal,
    broker: &DurableBroker,
    nonce: &Value,
    proposal: &Value,
    task_id: &str,
) -> Option<Value> {
    if !is_engaged(&journal.path) {
        return None;
    }
    broker.decide(nonce, proposal, "cancel");
    Some(fail(journal, broker, task_id, EMERGENCY_STOP_ACTIVE))
}

fn prepare_request(journal: &TaskJournal, request: &Value) -> Result<(String, serde_json::Map<String, Value>), Value> {
    let Some(obj) = request.as_object() else {
        return Err(json!({"ok": false, "reason_code": "INVALID_REQUEST"}));
    };
    let allowed = all_allowed_fields();
    if obj.keys().any(|k| !allowed.contains(k.as_str())) {
        return Err(json!({"ok": false, "reason_code": "UNKNOWN_FIELDS"}));
    }
    let task_id = obj.get("task_id").and_then(Value::as_str).unwrap_or("");
    if task_id.is_empty() || task_id.chars().count() > 128 {
        return Err(json!({"ok": false, "reason_code": "INVALID_TASK_ID"}));
    }
    let decision = classify(request);
    if decision != "APPROVAL_REQUIRED" {
        return Err(json!({"ok": false, "reason_code": decision}));
    }
    let Some(proposal) = proposal_from_request(request) else {
        return Err(json!({"ok": false, "reason_code": "INVALID_FIELDS"}));
    };
    if journal.state(task_id).is_some() {
        return Err(json!({"ok": false, "reason_code": "TASK_ALREADY_EXISTS"}));
    }
    Ok((task_id.to_string(), proposal))
}

pub fn process(journal: &TaskJournal, request: &Value, mut opts: ProcessOptions) -> Value {
    let prepared = match prepare_request(journal, request) {
        Ok(p) => p,
        Err(result) => return result,
    };
    let broker = match DurableBroker::new(&journal.path, opts.clock.take(), opts.ttl_seconds) {
        Ok(b) => b,
        Err(_) => return json!({"ok": false, "reason_code": "BROKER_UNAVAILABLE"}),
    };
    run_with_broker(journal, request, prepared, &broker, &opts)
}

pub fn process_with_broker(
    journal: &TaskJournal,
    request: &Value,
    broker: &DurableBroker,
    opts: &ProcessOptions,
) -> Value {
    let prepared = match prepare_request(journal, request) {
        Ok(p) => p,
        Err(result) => return result,
    };
    run_with_broker(journal, request, prepared, broker, opts)
}

fn run_with_broker(
    journal: &TaskJournal,
    request: &Value,
    prepared: (String, serde_json::Map<String, Value>),
    broker: &DurableBroker,
    opts: &ProcessOptions,
) -> Value {
    let (task_id, proposal_map) = prepared;
    let proposal = Value::Object(proposal_map);
    if is_engaged(&journal.path) {
        return json!({"ok": false, "reason_code": EMERGENCY_STOP_ACTIVE});
    }
    let submitted = broker.submit(&json!({"protocol_version": 1, "proposal": proposal}));
    if submitted.get("accepted") != Some(&Value::Bool(true)) {
        return json!({
            "ok": false,
            "reason_code": submitted.get("reason_code").cloned().unwrap_or(json!("BROKER_REJECTED"))
        });
    }
    let nonce = submitted.get("nonce").cloned().unwrap_or(Value::Null);
    if journal.create(&task_id).is_err() {
        broker.decide(&nonce, &proposal, "cancel");
        return json!({"ok": false, "reason_code": "TASK_ALREADY_EXISTS"});
    }
    let first = journal.transition(&uuid_v4(), &task_id, "RUNNING", false, Some(0));
    if first.get("allowed") != Some(&Value::Bool(true)) {
        broker.decide(&nonce, &proposal, "cancel");
        return json!({
            "ok": false,
            "reason_code": first.get("reason_code").cloned().unwrap_or(json!("TRANSITION_FORBIDDEN"))
        });
    }
    let probe = opts.probe.unwrap_or(&default_probe);
    if let Some(stopped) = stop_gate(journal, broker, &nonce, &proposal, &task_id) {
        return stopped;
    }
    let was_running = safe_probe(probe, request);
    if let Some(stopped) = stop_gate(journal, broker, &nonce, &proposal, &task_id) {
        return stopped;
    }

    let exec_output: Option<Value>;
    if let Some(approval) = opts.approval {
        let outcome = match approval(request) {
            Ok(value) if value.is_object() => value,
            _ => {
                broker.decide(&nonce, &proposal, "cancel");
                return fail(journal, broker, &task_id, "APPROVAL_OR_EXECUTION_ERROR");
            }
        };
        if outcome.get("executed") != Some(&Value::Bool(true)) {
            let reason = outcome
                .get("reason_code")
                .and_then(Value::as_str)
                .unwrap_or("EXECUTION_FAILED");
            broker.decide(&nonce, &proposal, "deny");
            return fail(journal, broker, &task_id, reason);
        }
        exec_output = outcome.get("output").cloned();
        if let Some(stopped) = stop_gate(journal, broker, &nonce, &proposal, &task_id) {
            return stopped;
        }
        let recorded = broker.decide(&nonce, &proposal, "record");
        if recorded.get("recorded") != Some(&Value::Bool(true)) {
            let reason = recorded
                .get("reason_code")
                .and_then(Value::as_str)
                .unwrap_or("APPROVAL_REJECTED");
            return fail(journal, broker, &task_id, reason);
        }
        if let Some(stopped) = stop_gate(journal, broker, &nonce, &proposal, &task_id) {
            return stopped;
        }
        broker.record_result(&task_id, "EXECUTED");
    } else {
        let consent_outcome = match opts.consent {
            Some(consent) => consent(request),
            None => Ok(request_consent(request, None, None)),
        };
        let consent_outcome = match consent_outcome {
            Ok(value) if value.is_object() => value,
            _ => {
                broker.decide(&nonce, &proposal, "cancel");
                return fail(journal, broker, &task_id, "APPROVAL_OR_EXECUTION_ERROR");
            }
        };
        if consent_outcome.get("approved") != Some(&Value::Bool(true)) {
            let reason = consent_outcome
                .get("reason_code")
                .and_then(Value::as_str)
                .unwrap_or("USER_DENIED");
            broker.decide(&nonce, &proposal, "deny");
            return fail(journal, broker, &task_id, reason);
        }
        if let Some(stopped) = stop_gate(journal, broker, &nonce, &proposal, &task_id) {
            return stopped;
        }
        // Record approval in the ledger before any side effect.
        let recorded = broker.decide(&nonce, &proposal, "record");
        if recorded.get("recorded") != Some(&Value::Bool(true)) {
            let reason = recorded
                .get("reason_code")
                .and_then(Value::as_str)
                .unwrap_or("APPROVAL_REJECTED");
            return fail(journal, broker, &task_id, reason);
        }
        let outcome = match opts.executor {
            Some(executor) => executor(request, true),
            None => Ok(crate::local_control::execute_approved(request, true)),
        };
        let outcome = match outcome {
            Ok(value) if value.is_object() => value,
            _ => json!({"executed": false, "reason_code": "EXECUTION_FAILED"}),
        };
        if outcome.get("executed") != Some(&Value::Bool(true)) {
            let reason = outcome
                .get("reason_code")
                .and_then(Value::as_str)
                .unwrap_or("EXECUTION_FAILED");
            return fail(journal, broker, &task_id, reason);
        }
        exec_output = outcome.get("output").cloned();
        if let Some(stopped) = stop_gate(journal, broker, &nonce, &proposal, &task_id) {
            return stopped;
        }
        broker.record_result(&task_id, "EXECUTED");
    }

    if let Some(stopped) = stop_gate(journal, broker, &nonce, &proposal, &task_id) {
        return stopped;
    }
    journal.transition(&uuid_v4(), &task_id, "VERIFYING", false, Some(1));
    let mut result = verify_after_launch(journal, broker, request, &task_id, was_running, probe);
    if let Some(output) = exec_output {
        let keep = matches!(
            result.get("state").and_then(Value::as_str),
            Some("COMPLETED") | Some("VERIFYING")
        );
        if keep {
            if let Some(obj) = result.as_object_mut() {
                obj.insert("output".to_string(), output);
            }
        }
    }
    result
}

fn verify_after_launch(
    journal: &TaskJournal,
    broker: &DurableBroker,
    request: &Value,
    task_id: &str,
    was_running: Option<bool>,
    probe: ProbeFn,
) -> Value {
    if is_engaged(&journal.path) {
        broker.record_result(task_id, EMERGENCY_STOP_ACTIVE);
        journal.transition(&uuid_v4(), task_id, "FAILED", false, Some(2));
        return json!({"ok": false, "task_id": task_id, "state": "FAILED",
                      "reason_code": EMERGENCY_STOP_ACTIVE});
    }
    let action = request.get("action").and_then(Value::as_str).unwrap_or("");
    let Some((verified_code, failed_code)) = verification_codes(action) else {
        broker.record_result(task_id, "VERIFICATION_UNAVAILABLE");
        return json!({"ok": true, "task_id": task_id, "state": "VERIFYING",
                      "reason_code": "VERIFICATION_UNAVAILABLE"});
    };
    // App launches compare before and after. Other actions check the result
    // after execution; a result that was already true before is not a gate.
    if action == "open_app" {
        if was_running.is_none() {
            broker.record_result(task_id, "VERIFICATION_UNAVAILABLE");
            return json!({"ok": true, "task_id": task_id, "state": "VERIFYING",
                          "reason_code": "VERIFICATION_UNAVAILABLE"});
        }
        if was_running == Some(true) {
            broker.record_result(task_id, "VERIFICATION_INCONCLUSIVE_ALREADY_RUNNING");
            return json!({"ok": true, "task_id": task_id, "state": "VERIFYING",
                          "reason_code": "VERIFICATION_INCONCLUSIVE_ALREADY_RUNNING"});
        }
    }
    let now_running = match probe(request) {
        Ok(value) => value,
        Err(_) => {
            broker.record_result(task_id, "VERIFICATION_ERROR");
            journal.transition(&uuid_v4(), task_id, "FAILED", false, Some(2));
            return json!({"ok": false, "task_id": task_id, "state": "FAILED",
                          "reason_code": "VERIFICATION_ERROR"});
        }
    };
    if is_engaged(&journal.path) {
        broker.record_result(task_id, EMERGENCY_STOP_ACTIVE);
        journal.transition(&uuid_v4(), task_id, "FAILED", false, Some(2));
        return json!({"ok": false, "task_id": task_id, "state": "FAILED",
                      "reason_code": EMERGENCY_STOP_ACTIVE});
    }
    match now_running {
        Some(true) => {
            let completed = journal.transition(&uuid_v4(), task_id, "COMPLETED", true, Some(2));
            if completed.get("allowed") == Some(&Value::Bool(true)) {
                broker.record_result(task_id, verified_code);
                json!({"ok": true, "task_id": task_id, "state": "COMPLETED",
                       "reason_code": verified_code})
            } else {
                broker.record_result(task_id, "VERIFICATION_ERROR");
                json!({"ok": false, "task_id": task_id, "state": "VERIFYING",
                       "reason_code": completed.get("reason_code").cloned().unwrap_or(json!("VERIFICATION_FAILED"))})
            }
        }
        Some(false) => {
            broker.record_result(task_id, failed_code);
            journal.transition(&uuid_v4(), task_id, "FAILED", false, Some(2));
            json!({"ok": false, "task_id": task_id, "state": "FAILED",
                   "reason_code": failed_code})
        }
        None => {
            broker.record_result(task_id, "VERIFICATION_UNAVAILABLE");
            json!({"ok": true, "task_id": task_id, "state": "VERIFYING",
                   "reason_code": "VERIFICATION_UNAVAILABLE"})
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionError {
    AlreadyRunning,
    InvalidTtl,
    Storage(String),
}

impl std::fmt::Display for SessionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SessionError::AlreadyRunning => write!(f, "another session holds the lock"),
            SessionError::InvalidTtl => write!(f, "invalid TTL"),
            SessionError::Storage(msg) => write!(f, "{}", msg),
        }
    }
}

impl std::error::Error for SessionError {}

/// Own the journal and ledger for one agent process under an exclusive lock.
pub struct LocalAgentSession {
    pub journal: Option<TaskJournal>,
    pub broker: Option<DurableBroker>,
    pub recovery: Option<Value>,
    _lock: Option<InstanceLock>,
}

impl LocalAgentSession {
    pub fn open(path: &Path, ttl_seconds: i64) -> Result<Self, SessionError> {
        if !(1..=300).contains(&ttl_seconds) {
            return Err(SessionError::InvalidTtl);
        }
        let lock = match InstanceLock::acquire(&lock_path(path)) {
            Ok(lock) => lock,
            Err(LockError::AlreadyRunning) => return Err(SessionError::AlreadyRunning),
            Err(LockError::Io(msg)) => return Err(SessionError::Storage(msg)),
        };
        let journal = TaskJournal::open(path).map_err(SessionError::Storage)?;
        let broker = DurableBroker::new(path, None, ttl_seconds).map_err(SessionError::Storage)?;
        // Never resume or authorize tasks/proposals left active by a previous process.
        let tasks = journal.reconcile_interrupted();
        let broker_recovery = crate::session_recovery::invalidate_pending(&broker);
        let recovery = json!({"tasks": tasks, "broker": broker_recovery});
        Ok(Self {
            journal: Some(journal),
            broker: Some(broker),
            recovery: Some(recovery),
            _lock: Some(lock),
        })
    }

    pub fn process(&self, request: &Value) -> Result<Value, String> {
        let opts = ProcessOptions::default();
        self.process_with(request, &opts)
    }

    pub fn process_with(&self, request: &Value, opts: &ProcessOptions) -> Result<Value, String> {
        let (Some(journal), Some(broker)) = (&self.journal, &self.broker) else {
            return Err("session is not open".to_string());
        };
        Ok(process_with_broker(journal, request, broker, opts))
    }

    pub fn close(&mut self) {
        self.broker = None;
        self.journal = None;
        self._lock = None;
    }
}

fn lock_path(path: &Path) -> std::path::PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(".lock");
    std::path::PathBuf::from(name)
}

/// CLI main for the local agent. Returns the exit code.
pub fn main_cli(args: &[String]) -> i32 {
    let mut db = home_default(".chappie/local.sqlite");
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if arg == "--db" {
            if let Some(value) = iter.next() {
                db = expand_tilde(value);
            }
        }
    }
    if let Some(parent) = db.parent() {
        let _ = std::fs::create_dir_all(parent);
        make_private_dir(parent);
    }
    let mut session = match LocalAgentSession::open(&db, 60) {
        Ok(s) => s,
        Err(SessionError::AlreadyRunning) => {
            println!("{}", json!({"ok": false, "reason_code": "AGENT_ALREADY_RUNNING"}));
            return 3;
        }
        Err(err) => {
            println!("{}", json!({"ok": false, "reason_code": "STORAGE_ERROR", "detail": err.to_string()}));
            return 2;
        }
    };
    use std::io::BufRead;
    let stdin = std::io::stdin();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let result = match serde_json::from_str::<Value>(&line) {
            Ok(request) => match session.process(&request) {
                Ok(value) => value,
                Err(err) => json!({"ok": false, "reason_code": "SESSION_ERROR", "detail": err}),
            },
            Err(_) => json!({"ok": false, "reason_code": "INVALID_JSON"}),
        };
        println!("{}", result);
    }
    session.close();
    0
}

pub fn home_default(relative: &str) -> std::path::PathBuf {
    home_dir().join(relative)
}

pub fn expand_tilde(path: &str) -> std::path::PathBuf {
    if path == "~" {
        return home_dir();
    }
    if let Some(rest) = path.strip_prefix("~/") {
        return home_default(rest);
    }
    std::path::PathBuf::from(path)
}

pub fn make_private_dir(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700));
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
}
