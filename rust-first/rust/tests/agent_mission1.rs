mod common;

use chappie::broker_session::start_session;
use chappie::command_parser::parse_command;
use chappie::doctor::diagnose;
use chappie::durable_broker::DurableBroker;
use chappie::experience::{lesson_for, ExperienceStore};
use chappie::instance_lock::InstanceLock;
use chappie::journal::TaskJournal;
use chappie::launch_verifier::is_running;
use chappie::local_agent::{
    process, process_with_broker, LocalAgentSession, ProcessOptions, SessionError,
};
use chappie::mission1::{run_command, run_command_with};
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::rc::Rc;

fn open_journal(dir: &PathBuf) -> TaskJournal {
    TaskJournal::open(&dir.join("tasks.sqlite")).unwrap()
}

fn no_call_approval(_: &Value) -> Result<Value, String> {
    Err("prompt invoked".to_string())
}

#[test]
fn process_rejects_injection_shell_and_invalid_input() {
    let dir = common::temp_dir("agent-reject");
    let j = open_journal(&dir);
    let opts = ProcessOptions {
        approval: Some(&no_call_approval),
        ..Default::default()
    };
    let result = process(&j, &json!({"task_id": "x", "action": "open_app", "app": "Safari", "approved": true}), ProcessOptions { approval: Some(&no_call_approval), ..Default::default() });
    assert_eq!(result["reason_code"], "UNKNOWN_FIELDS");
    let result = process(&j, &json!({"task_id": "x", "action": "shell", "command": "whoami"}), ProcessOptions { approval: Some(&no_call_approval), ..Default::default() });
    assert_eq!(result["reason_code"], "UNKNOWN_FIELDS");
    let result = process(&j, &json!([]), ProcessOptions::default());
    assert_eq!(result["reason_code"], "INVALID_REQUEST");
    let result = process(&j, &json!({"task_id": "x", "action": "open_app", "app": "Safari", "url": "https://example.org"}), opts);
    assert_eq!(result["reason_code"], "INVALID_FIELDS");
    let result = process(&j, &json!({"task_id": "", "action": "open_app", "app": "Safari"}), ProcessOptions::default());
    assert_eq!(result["reason_code"], "INVALID_TASK_ID");
    drop(j);
    common::cleanup(&dir);
}

#[test]
fn legacy_approval_denial_and_fail_closed_errors() {
    let dir = common::temp_dir("agent-legacy");
    let j = open_journal(&dir);
    let deny = |_: &Value| -> Result<Value, String> { Ok(json!({"executed": false, "reason_code": "USER_DENIED"})) };
    let result = process(&j, &json!({"task_id": "x", "action": "open_app", "app": "Safari"}), ProcessOptions { approval: Some(&deny), ..Default::default() });
    assert_eq!(result["state"], "FAILED");
    assert_eq!(j.state("x").unwrap()["state"], "FAILED");

    let fail = |_: &Value| -> Result<Value, String> { Err("dialog failure".to_string()) };
    let result = process(&j, &json!({"task_id": "y", "action": "open_app", "app": "Safari"}), ProcessOptions { approval: Some(&fail), ..Default::default() });
    assert_eq!(result["state"], "FAILED");
    assert_eq!(result["reason_code"], "APPROVAL_OR_EXECUTION_ERROR");

    // Replay of an existing task never prompts.
    let req = json!({"task_id": "x", "action": "open_app", "app": "Finder"});
    let result = process(&j, &req, ProcessOptions { approval: Some(&no_call_approval), ..Default::default() });
    assert_eq!(result["reason_code"], "TASK_ALREADY_EXISTS");
    drop(j);
    common::cleanup(&dir);
}

#[test]
fn legacy_launch_requires_verification_and_verifies_success() {
    let dir = common::temp_dir("agent-verify");
    let j = open_journal(&dir);
    let approved = |_: &Value| -> Result<Value, String> { Ok(json!({"executed": true, "reason_code": "EXECUTED"})) };

    // open_url has no process probe -> VERIFYING, never COMPLETED.
    let result = process(&j, &json!({"task_id": "u", "action": "open_url", "url": "https://example.org"}), ProcessOptions { approval: Some(&approved), ..Default::default() });
    assert_eq!(result["state"], "VERIFYING");
    assert_eq!(result["reason_code"], "VERIFICATION_UNAVAILABLE");
    assert_eq!(j.state("u").unwrap()["state"], "VERIFYING");

    let checks = Rc::new(RefCell::new(VecDeque::from([Some(false), Some(true)])));
    let checks_clone = checks.clone();
    let probe = move |_: &Value| -> Result<Option<bool>, String> {
        Ok(checks_clone.borrow_mut().pop_front().unwrap_or(None))
    };
    let result = process(&j, &json!({"task_id": "x", "action": "open_app", "app": "Safari"}), ProcessOptions { approval: Some(&approved), probe: Some(&probe), ..Default::default() });
    assert_eq!(result["ok"], true);
    assert_eq!(result["state"], "COMPLETED");
    assert_eq!(result["reason_code"], "VERIFIED_APP_RUNNING");
    assert_eq!(j.state("x").unwrap()["state"], "COMPLETED");
    drop(j);
    common::cleanup(&dir);
}

#[test]
fn verification_failures_and_inconclusive_cases() {
    let dir = common::temp_dir("agent-vfail");
    let j = open_journal(&dir);
    let approved = |_: &Value| -> Result<Value, String> { Ok(json!({"executed": true, "reason_code": "EXECUTED"})) };

    let false_probe = |_: &Value| -> Result<Option<bool>, String> { Ok(Some(false)) };
    let result = process(&j, &json!({"task_id": "a", "action": "open_app", "app": "Safari"}), ProcessOptions { approval: Some(&approved), probe: Some(&false_probe), ..Default::default() });
    assert_eq!(result["ok"], false);
    assert_eq!(result["state"], "FAILED");
    assert_eq!(result["reason_code"], "VERIFICATION_FAILED_APP_NOT_RUNNING");

    let true_probe = |_: &Value| -> Result<Option<bool>, String> { Ok(Some(true)) };
    let result = process(&j, &json!({"task_id": "b", "action": "open_app", "app": "Finder"}), ProcessOptions { approval: Some(&approved), probe: Some(&true_probe), ..Default::default() });
    assert_eq!(result["state"], "VERIFYING");
    assert_eq!(result["reason_code"], "VERIFICATION_INCONCLUSIVE_ALREADY_RUNNING");
    assert_eq!(j.state("b").unwrap()["state"], "VERIFYING");

    let none_probe = |_: &Value| -> Result<Option<bool>, String> { Ok(None) };
    let result = process(&j, &json!({"task_id": "c", "action": "open_app", "app": "Safari"}), ProcessOptions { approval: Some(&approved), probe: Some(&none_probe), ..Default::default() });
    assert_eq!(result["state"], "VERIFYING");
    assert_eq!(result["reason_code"], "VERIFICATION_UNAVAILABLE");

    let calls = Rc::new(Cell::new(0));
    let calls_clone = calls.clone();
    let error_probe = move |_: &Value| -> Result<Option<bool>, String> {
        let n = calls_clone.get() + 1;
        calls_clone.set(n);
        if n == 1 { Ok(Some(false)) } else { Err("probe failed".to_string()) }
    };
    let result = process(&j, &json!({"task_id": "d", "action": "open_app", "app": "Safari"}), ProcessOptions { approval: Some(&approved), probe: Some(&error_probe), ..Default::default() });
    assert_eq!(result["ok"], false);
    assert_eq!(result["state"], "FAILED");
    assert_eq!(result["reason_code"], "VERIFICATION_ERROR");
    drop(j);
    common::cleanup(&dir);
}

#[test]
fn denied_request_never_verifies_after_launch() {
    let dir = common::temp_dir("agent-deny-probe");
    let j = open_journal(&dir);
    let calls = Rc::new(Cell::new(0));
    let calls_clone = calls.clone();
    let probe = move |_: &Value| -> Result<Option<bool>, String> {
        calls_clone.set(calls_clone.get() + 1);
        Ok(Some(false))
    };
    let deny = |_: &Value| -> Result<Value, String> { Ok(json!({"executed": false, "reason_code": "USER_DENIED"})) };
    let result = process(&j, &json!({"task_id": "x", "action": "open_app", "app": "Safari"}), ProcessOptions { approval: Some(&deny), probe: Some(&probe), ..Default::default() });
    assert_eq!(result["state"], "FAILED");
    assert_eq!(result["reason_code"], "USER_DENIED");
    assert_eq!(calls.get(), 1);
    drop(j);
    common::cleanup(&dir);
}

#[test]
fn real_flow_records_approval_execution_and_verification() {
    let dir = common::temp_dir("agent-real");
    let db = dir.join("local.sqlite");
    let j = TaskJournal::open(&db).unwrap();
    let executed = Rc::new(RefCell::new(Vec::<(Value, bool)>::new()));
    let executed_clone = executed.clone();
    let consent = |_: &Value| -> Result<Value, String> { Ok(json!({"approved": true, "reason_code": "USER_APPROVED"})) };
    let executor = move |request: &Value, approved: bool| -> Result<Value, String> {
        executed_clone.borrow_mut().push((request.clone(), approved));
        Ok(json!({"executed": true, "reason_code": "EXECUTED"}))
    };
    let probes = Rc::new(RefCell::new(VecDeque::from([Some(false), Some(true)])));
    let probes_clone = probes.clone();
    let probe = move |_: &Value| -> Result<Option<bool>, String> {
        Ok(probes_clone.borrow_mut().pop_front().unwrap_or(None))
    };
    let result = process(
        &j,
        &json!({"task_id": "x", "action": "open_app", "app": "Safari"}),
        ProcessOptions { consent: Some(&consent), executor: Some(&executor), probe: Some(&probe), ..Default::default() },
    );
    assert_eq!(result["state"], "COMPLETED");
    assert_eq!(executed.borrow().len(), 1);
    assert_eq!(executed.borrow()[0].1, true);
    let broker = DurableBroker::new(&db, None, 60).unwrap();
    assert_eq!(broker.history("x"), vec!["SUBMITTED", "RECORDED", "EXECUTED", "VERIFIED_APP_RUNNING"]);
    assert!(broker.pending().is_empty());

    // Denied real flow never calls executor.
    let deny_consent = |_: &Value| -> Result<Value, String> { Ok(json!({"approved": false, "reason_code": "USER_DENIED"})) };
    let executor_calls = Rc::new(Cell::new(0));
    let executor_calls_clone = executor_calls.clone();
    let no_exec = move |_: &Value, _: bool| -> Result<Value, String> {
        executor_calls_clone.set(executor_calls_clone.get() + 1);
        Ok(json!({"executed": true, "reason_code": "EXECUTED"}))
    };
    let result = process(
        &j,
        &json!({"task_id": "d", "action": "open_app", "app": "Safari"}),
        ProcessOptions { consent: Some(&deny_consent), executor: Some(&no_exec), ..Default::default() },
    );
    assert_eq!(result["state"], "FAILED");
    assert_eq!(result["reason_code"], "USER_DENIED");
    assert_eq!(executor_calls.get(), 0);
    assert_eq!(broker.history("d"), vec!["SUBMITTED", "DENIED", "USER_DENIED"]);

    // Execution failure is logged.
    let fail_exec = |_: &Value, _: bool| -> Result<Value, String> { Ok(json!({"executed": false, "reason_code": "EXECUTION_FAILED"})) };
    let result = process(
        &j,
        &json!({"task_id": "f", "action": "open_app", "app": "Safari"}),
        ProcessOptions { consent: Some(&consent), executor: Some(&fail_exec), ..Default::default() },
    );
    assert_eq!(result["state"], "FAILED");
    assert_eq!(result["reason_code"], "EXECUTION_FAILED");
    assert_eq!(broker.history("f"), vec!["SUBMITTED", "RECORDED", "EXECUTION_FAILED"]);
    drop(j);
    drop(broker);
    common::cleanup(&dir);
}

#[test]
fn expiry_blocks_execution_in_both_flows() {
    let dir = common::temp_dir("agent-expiry");
    let db = dir.join("local.sqlite");
    let j = TaskJournal::open(&db).unwrap();
    let now = Rc::new(Cell::new(1000.0));
    let broker_now = now.clone();
    let broker = DurableBroker::new(&db, Some(Box::new(move || broker_now.get())), 5).unwrap();

    let consent_now = now.clone();
    let consent = move |_: &Value| -> Result<Value, String> {
        consent_now.set(consent_now.get() + 10.0);
        Ok(json!({"approved": true, "reason_code": "USER_APPROVED"}))
    };
    let executor_calls = Rc::new(Cell::new(0));
    let executor_calls_clone = executor_calls.clone();
    let executor = move |_: &Value, _: bool| -> Result<Value, String> {
        executor_calls_clone.set(executor_calls_clone.get() + 1);
        Ok(json!({"executed": true, "reason_code": "EXECUTED"}))
    };
    let opts = ProcessOptions { consent: Some(&consent), executor: Some(&executor), ..Default::default() };
    let result = process_with_broker(&j, &json!({"task_id": "x", "action": "open_app", "app": "Safari"}), &broker, &opts);
    assert_eq!(result["state"], "FAILED");
    assert_eq!(result["reason_code"], "EXPIRED");
    assert_eq!(j.state("x").unwrap()["state"], "FAILED");
    assert_eq!(broker.history("x"), vec!["SUBMITTED", "EXPIRED"]);
    assert_eq!(executor_calls.get(), 0);

    // Legacy seam expires too, and verification must not run.
    now.set(1000.0);
    let approval_now = now.clone();
    let approval = move |_: &Value| -> Result<Value, String> {
        approval_now.set(approval_now.get() + 10.0);
        Ok(json!({"executed": true, "reason_code": "EXECUTED"}))
    };
    let probe_calls = Rc::new(Cell::new(0));
    let probe_calls_clone = probe_calls.clone();
    let probe = move |_: &Value| -> Result<Option<bool>, String> {
        probe_calls_clone.set(probe_calls_clone.get() + 1);
        Ok(Some(false))
    };
    let opts = ProcessOptions { approval: Some(&approval), probe: Some(&probe), ..Default::default() };
    let result = process_with_broker(&j, &json!({"task_id": "y", "action": "open_app", "app": "Safari"}), &broker, &opts);
    assert_eq!(result["state"], "FAILED");
    assert_eq!(result["reason_code"], "EXPIRED");
    assert_eq!(broker.history("y"), vec!["SUBMITTED", "EXPIRED"]);
    // Probe runs once before approval; it must not run for post-launch verification.
    assert_eq!(probe_calls.get(), 1);
    drop(j);
    drop(broker);
    common::cleanup(&dir);
}

#[test]
fn mission2_actions_are_recorded_but_unverified() {
    let dir = common::temp_dir("mission2-agent");
    let db = dir.join("local.sqlite");
    let consent = |_: &Value| -> Result<Value, String> { Ok(json!({"approved": true, "reason_code": "USER_APPROVED"})) };
    let executor = |_: &Value, _: bool| -> Result<Value, String> { Ok(json!({"executed": true, "reason_code": "EXECUTED"})) };
    let probe = |_: &Value| -> Result<Option<bool>, String> { Ok(None) };
    let mut session = LocalAgentSession::open(&db, 60).unwrap();
    let opts = ProcessOptions { consent: Some(&consent), executor: Some(&executor), probe: Some(&probe), ..Default::default() };
    let result = session
        .process_with(&json!({"task_id": "m2-1", "action": "run_command", "argv": ["pwd"]}), &opts)
        .unwrap();
    assert_eq!(result["state"], "VERIFYING");
    assert_eq!(result["reason_code"], "VERIFICATION_UNAVAILABLE");
    let broker = DurableBroker::new(&db, None, 60).unwrap();
    assert_eq!(
        broker.history("m2-1"),
        vec!["SUBMITTED", "RECORDED", "EXECUTED", "VERIFICATION_UNAVAILABLE"]
    );

    for (task_id, request) in [
        ("m2-2", json!({"task_id": "m2-2", "action": "run_command", "argv": ["rm", "-rf", "/"]})),
        ("m2-3", json!({"task_id": "m2-3", "action": "run_command", "argv": "ls -la"})),
        ("m2-4", json!({"task_id": "m2-4", "action": "read_file", "path": "/etc/passwd"})),
    ] {
        let result = session.process(&request).unwrap();
        assert_eq!(result["ok"], false, "{}", task_id);
        assert!(session.journal.as_ref().unwrap().state(task_id).is_none());
    }
    assert!(broker.pending().is_empty());
    drop(broker);
    session.close();
    common::cleanup(&dir);
}

#[test]
fn session_lock_is_exclusive_private_and_released() {
    let dir = common::temp_dir("session-lock");
    let db = dir.join("local.sqlite");
    let mut first = LocalAgentSession::open(&db, 60).unwrap();
    assert!(first.journal.is_some());
    assert!(first.broker.is_some());
    assert_eq!(LocalAgentSession::open(&db, 60).err(), Some(SessionError::AlreadyRunning));
    let deny = |_: &Value| -> Result<Value, String> { Ok(json!({"executed": false, "reason_code": "USER_DENIED"})) };
    let opts = ProcessOptions { approval: Some(&deny), ..Default::default() };
    let result = first
        .process_with(&json!({"task_id": "t1", "action": "open_app", "app": "Safari"}), &opts)
        .unwrap();
    assert_eq!(result["state"], "FAILED");
    assert_eq!(first.broker.as_ref().unwrap().history("t1"), vec!["SUBMITTED", "DENIED", "USER_DENIED"]);

    let lock_path = dir.join("local.sqlite.lock");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&lock_path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }
    #[cfg(windows)]
    {
        assert!(lock_path.exists());
    }
    first.close();
    let second = LocalAgentSession::open(&db, 60).unwrap();
    assert_eq!(second.recovery.as_ref().unwrap()["tasks"]["reconciled"], 0);
    assert_eq!(second.recovery.as_ref().unwrap()["broker"]["invalidated"], 0);

    // Invalid TTL must not keep the lock.
    assert_eq!(LocalAgentSession::open(&db, 0).err(), Some(SessionError::InvalidTtl));
    drop(second);
    let _third = LocalAgentSession::open(&db, 60).unwrap();

    let mut closed = LocalAgentSession::open(&dir.join("other.sqlite"), 60).unwrap();
    closed.close();
    assert!(closed.process(&json!({"task_id": "x", "action": "open_app", "app": "Safari"})).is_err());
    common::cleanup(&dir);
}

#[test]
fn session_startup_recovery_runs_under_lock() {
    let dir = common::temp_dir("session-recovery");
    let db = dir.join("local.sqlite");
    {
        let journal = TaskJournal::open(&db).unwrap();
        journal.create("stale").unwrap();
        journal.transition("r1", "stale", "RUNNING", false, None);
    }
    {
        let broker = DurableBroker::new(&db, None, 60).unwrap();
        broker.submit(&json!({"protocol_version": 1, "proposal": {"task_id": "pending", "action": "open_app", "app": "Safari"}}));
    }
    let session = LocalAgentSession::open(&db, 60).unwrap();
    let recovery = session.recovery.as_ref().unwrap();
    assert_eq!(recovery["tasks"]["reconciled"], 1);
    assert_eq!(recovery["broker"]["invalidated"], 1);
    assert_eq!(session.journal.as_ref().unwrap().state("stale").unwrap()["state"], "FAILED");
    assert_eq!(session.broker.as_ref().unwrap().history("pending"), vec!["SUBMITTED", "CANCELLED"]);
    assert!(session.broker.as_ref().unwrap().pending().is_empty());
    drop(session);
    common::cleanup(&dir);
}

#[test]
fn command_parser_english_thai_and_rejections() {
    for text in [
        "open Safari",
        "Open safari.",
        "please launch the Safari app",
        "show the app Safari",
        "start Safari please",
    ] {
        assert_eq!(parse_command(&json!(text)), json!({"ok": true, "action": "open_app", "app": "Safari"}), "{}", text);
    }
    for text in ["เปิด Safari", "ช่วยเปิด Safari หน่อย", "เปิดแอป Safari ครับ", "เปิดโปรแกรม safari"] {
        assert_eq!(parse_command(&json!(text)), json!({"ok": true, "action": "open_app", "app": "Safari"}), "{}", text);
    }
    assert_eq!(parse_command(&json!("open Terminal"))["reason_code"], "APP_NOT_ALLOWED");
    assert_eq!(parse_command(&json!("เปิด Calculator"))["reason_code"], "APP_NOT_ALLOWED");
    for text in [
        "open Safari and run Terminal",
        "open Safari; rm -rf /",
        "run whoami",
        "open https://example.org",
        "",
    ] {
        assert_eq!(parse_command(&json!(text))["ok"], false, "{}", text);
    }
    assert_eq!(parse_command(&json!("x".repeat(201)))["ok"], false);
    assert_eq!(parse_command(&json!("run whoami"))["reason_code"], "COMMAND_NOT_UNDERSTOOD");
    assert_eq!(parse_command(&json!(null))["reason_code"], "INVALID_COMMAND");
    assert_eq!(parse_command(&json!("open Finder")), json!({"ok": true, "action": "open_app", "app": "Finder"}));
}

#[test]
fn experience_store_records_lessons_and_rejects_bad_input() {
    let dir = common::temp_dir("experience");
    let db = dir.join("experience.sqlite");
    let store = ExperienceStore::open(&db).unwrap();
    let request = json!({"task_id": "t1", "action": "open_app", "app": "Safari"});
    let result = json!({"ok": true, "state": "COMPLETED", "reason_code": "VERIFIED_APP_RUNNING"});
    let saved = store.record("t1", &request, &result, Some("open Safari"), Some(10.0)).unwrap();
    assert_eq!(saved["recorded"], true);
    let rows = store.recent(20).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["task_id"], "t1");
    assert_eq!(rows[0]["target"], "Safari");
    assert_eq!(rows[0]["ok"], true);
    assert!(rows[0]["lesson"].as_str().unwrap().contains("Verified"));
    assert_eq!(saved["lesson"], rows[0]["lesson"]);

    let duplicate = store.record("t1", &request, &json!({"ok": false, "state": "FAILED", "reason_code": "USER_DENIED"}), None, None).unwrap();
    assert_eq!(duplicate["recorded"], false);
    assert_eq!(duplicate["reason_code"], "EXPERIENCE_EXISTS");

    assert!(store.record("t2", &request, &json!({"ok": true}), None, None).is_err());
    assert!(store.record("t2", &request, &json!({"state": "COMPLETED", "reason_code": "bad code"}), None, None).is_err());
    assert!(store.recent(0).is_err());

    let denied = lesson_for(&request, &json!({"state": "FAILED", "reason_code": "USER_DENIED"}));
    assert!(denied.contains("Do not retry"));
    let unverified = lesson_for(&request, &json!({"state": "VERIFYING", "reason_code": "VERIFICATION_UNAVAILABLE"}));
    assert!(unverified.contains("unverified"));
    let failed = lesson_for(&request, &json!({"state": "FAILED", "reason_code": "VERIFICATION_FAILED_APP_NOT_RUNNING"}));
    assert!(failed.contains("Treat the launch as failed"));

    for i in 0..3 {
        store.record(&format!("x{}", i), &json!({"action": "open_app", "app": "Safari"}), &json!({"ok": true, "state": "COMPLETED", "reason_code": "VERIFIED_APP_RUNNING"}), None, Some(i as f64)).unwrap();
    }
    let recent = store.recent(2).unwrap();
    assert_eq!(recent.iter().map(|r| r["task_id"].clone()).collect::<Vec<_>>(), vec![json!("x2"), json!("x1")]);
    store.close();
    common::cleanup(&dir);
}

#[test]
fn mission1_verified_denied_unverified_and_guard_paths() {
    let dir = common::temp_dir("mission1");
    let db = dir.join("local.sqlite");
    let consent = |_: &Value| -> Result<Value, String> { Ok(json!({"approved": true, "reason_code": "USER_APPROVED"})) };
    let executor = |_: &Value, _: bool| -> Result<Value, String> { Ok(json!({"executed": true, "reason_code": "EXECUTED"})) };
    let probes = Rc::new(RefCell::new(VecDeque::from([Some(false), Some(true)])));
    let probes_clone = probes.clone();
    let probe = move |_: &Value| -> Result<Option<bool>, String> {
        Ok(probes_clone.borrow_mut().pop_front().unwrap_or(None))
    };
    let opts = ProcessOptions { consent: Some(&consent), executor: Some(&executor), probe: Some(&probe), ..Default::default() };
    let result = run_command_with(&db, &json!("open Safari"), None, opts);
    assert_eq!(result["ok"], true);
    assert_eq!(result["state"], "COMPLETED");
    assert_eq!(result["reason_code"], "VERIFIED_APP_RUNNING");
    assert_eq!(result["app"], "Safari");
    assert_eq!(result["experience"]["recorded"], true);
    let task_id = result["task_id"].as_str().unwrap().to_string();
    let store = ExperienceStore::open(&db).unwrap();
    let rows = store.recent(20).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["state"], "COMPLETED");
    assert_eq!(rows[0]["command"], "open Safari");
    store.close();
    let broker = DurableBroker::new(&db, None, 60).unwrap();
    assert_eq!(broker.history(&task_id), vec!["SUBMITTED", "RECORDED", "EXECUTED", "VERIFIED_APP_RUNNING"]);

    // Denied command: no execution, lesson saved.
    let deny_consent = |_: &Value| -> Result<Value, String> { Ok(json!({"approved": false, "reason_code": "USER_DENIED"})) };
    let no_exec = |_: &Value, _: bool| -> Result<Value, String> { Err("executor invoked".to_string()) };
    let opts = ProcessOptions { consent: Some(&deny_consent), executor: Some(&no_exec), ..Default::default() };
    let result = run_command_with(&db, &json!("เปิด Safari"), None, opts);
    assert_eq!(result["state"], "FAILED");
    assert_eq!(result["reason_code"], "USER_DENIED");
    let store = ExperienceStore::open(&db).unwrap();
    let rows = store.recent(20).unwrap();
    assert_eq!(rows[0]["state"], "FAILED");
    assert_eq!(rows[0]["ok"], false);
    assert!(rows[0]["lesson"].as_str().unwrap().contains("Do not retry"));

    // Unverified launch is not a success.
    let probe_false = |_: &Value| -> Result<Option<bool>, String> { Ok(Some(false)) };
    let opts = ProcessOptions { consent: Some(&consent), executor: Some(&executor), probe: Some(&probe_false), ..Default::default() };
    let result = run_command_with(&db, &json!("open Safari"), None, opts);
    assert_eq!(result["state"], "FAILED");
    assert_eq!(result["reason_code"], "VERIFICATION_FAILED_APP_NOT_RUNNING");
    let rows = store.recent(20).unwrap();
    assert_eq!(rows[0]["state"], "FAILED");
    assert!(rows[0]["lesson"].as_str().unwrap().contains("Treat the launch as failed"));

    // Parse error does not create or touch the database.
    let untouched = dir.join("untouched.sqlite");
    let result = run_command(&untouched, &json!("run whoami"));
    assert_eq!(result["ok"], false);
    assert_eq!(result["reason_code"], "COMMAND_NOT_UNDERSTOOD");
    assert!(!untouched.exists());

    // Second agent is rejected and saves no experience.
    let session = LocalAgentSession::open(&db, 60).unwrap();
    let no_consent = |_: &Value| -> Result<Value, String> { Err("consent invoked".to_string()) };
    let opts = ProcessOptions { consent: Some(&no_consent), executor: Some(&no_exec), ..Default::default() };
    let result = run_command_with(&db, &json!("open Safari"), None, opts);
    assert_eq!(result["reason_code"], "AGENT_ALREADY_RUNNING");
    assert_eq!(store.recent(20).unwrap().len(), 3);
    drop(session);
    drop(store);
    drop(broker);

    // Unsupported host platform fails closed and records the lesson.
    let unsupported = |_: &Value| -> Result<Value, String> {
        Ok(json!({"approved": false, "reason_code": "UNSUPPORTED_PLATFORM"}))
    };
    let opts = ProcessOptions { consent: Some(&unsupported), executor: Some(&no_exec), ..Default::default() };
    let unsupported_db = dir.join("unsupported.sqlite");
    let result = run_command_with(&unsupported_db, &json!("open Safari"), None, opts);
    assert_eq!(result["state"], "FAILED");
    assert_eq!(result["reason_code"], "UNSUPPORTED_PLATFORM");
    let store = ExperienceStore::open(&unsupported_db).unwrap();
    let rows = store.recent(20).unwrap();
    assert_eq!(rows[0]["reason_code"], "UNSUPPORTED_PLATFORM");
    assert!(rows[0]["lesson"].as_str().unwrap().contains("not supported"));
    store.close();
    common::cleanup(&dir);
}

#[test]
fn launch_verifier_probe_rules() {
    let calls: Rc<RefCell<Vec<Vec<String>>>> = Rc::new(RefCell::new(Vec::new()));
    let calls_clone = calls.clone();
    let running = move |args: &[String]| -> Result<(i32, String), String> {
        calls_clone.borrow_mut().push(args.to_vec());
        Ok((0, "1234\n".to_string()))
    };
    assert_eq!(is_running(&json!({"action": "open_app", "app": "Safari"}), Some("Darwin"), Some(&running)), Some(true));
    assert_eq!(calls.borrow()[0], vec!["pgrep".to_string(), "-x".to_string(), "Safari".to_string()]);
    let not_running = |_: &[String]| -> Result<(i32, String), String> { Ok((1, String::new())) };
    assert_eq!(is_running(&json!({"action": "open_app", "app": "Safari"}), Some("Darwin"), Some(&not_running)), Some(false));
    let no_probe = |_: &[String]| -> Result<(i32, String), String> { Err("probe invoked".to_string()) };
    assert_eq!(is_running(&json!({"action": "open_app", "app": "Safari"}), Some("Linux"), Some(&no_probe)), None);
    assert_eq!(is_running(&json!({"action": "open_url", "url": "https://example.org"}), Some("Darwin"), Some(&no_probe)), None);
    assert_eq!(is_running(&json!({"action": "open_app", "app": "Terminal"}), Some("Darwin"), Some(&no_probe)), None);
    assert_eq!(is_running(&json!({"action": "open_app", "app": "Safari"}), Some("Darwin"), Some(&not_running)), Some(false));
    let timeout = |_: &[String]| -> Result<(i32, String), String> { Err("timeout".to_string()) };
    assert_eq!(is_running(&json!({"action": "open_app", "app": "Safari"}), Some("Darwin"), Some(&timeout)), None);
    let unexpected = |_: &[String]| -> Result<(i32, String), String> { Ok((2, String::new())) };
    assert_eq!(is_running(&json!({"action": "open_app", "app": "Safari"}), Some("Darwin"), Some(&unexpected)), None);

    // Linux probe uses pgrep for the Linux app table.
    let linux_calls: Rc<RefCell<Vec<Vec<String>>>> = Rc::new(RefCell::new(Vec::new()));
    let linux_calls_clone = linux_calls.clone();
    let linux_running = move |args: &[String]| -> Result<(i32, String), String> {
        linux_calls_clone.borrow_mut().push(args.to_vec());
        Ok((0, "77\n".to_string()))
    };
    assert_eq!(is_running(&json!({"action": "open_app", "app": "Firefox"}), Some("Linux"), Some(&linux_running)), Some(true));
    assert_eq!(linux_calls.borrow()[0], vec!["pgrep".to_string(), "-x".to_string(), "firefox".to_string()]);

    // Windows probe uses tasklist for the Windows app table.
    let win_calls: Rc<RefCell<Vec<Vec<String>>>> = Rc::new(RefCell::new(Vec::new()));
    let win_calls_clone = win_calls.clone();
    let win_running = move |args: &[String]| -> Result<(i32, String), String> {
        win_calls_clone.borrow_mut().push(args.to_vec());
        Ok((0, "\"notepad.exe\",\"4321\",\"Console\",\"1\",\"5,000 K\"\n".to_string()))
    };
    assert_eq!(is_running(&json!({"action": "open_app", "app": "Notepad"}), Some("Windows"), Some(&win_running)), Some(true));
    assert_eq!(win_calls.borrow()[0][0], "tasklist");
    assert_eq!(win_calls.borrow()[0][2], "IMAGENAME eq notepad.exe");
    let win_none = |_: &[String]| -> Result<(i32, String), String> { Ok((0, "INFO: No tasks are running which match the specified criteria.\r\n".to_string())) };
    assert_eq!(is_running(&json!({"action": "open_app", "app": "Notepad"}), Some("Windows"), Some(&win_none)), Some(false));
    let win_unknown = |_: &[String]| -> Result<(i32, String), String> { Ok((0, "unexpected".to_string())) };
    assert_eq!(is_running(&json!({"action": "open_app", "app": "Notepad"}), Some("Windows"), Some(&win_unknown)), None);
    let plan9_probe = |_: &[String]| -> Result<(i32, String), String> { Err("probe must not run".to_string()) };
    assert_eq!(is_running(&json!({"action": "open_app", "app": "Safari"}), Some("Plan9"), Some(&plan9_probe)), None);
}

#[test]
fn broker_session_and_doctor_and_cli_behaviour() {
    let dir = common::temp_dir("broker-doctor");
    let path = dir.join("broker.sqlite");
    {
        let broker = DurableBroker::new(&path, None, 60).unwrap();
        broker.submit(&json!({"protocol_version": 1, "proposal": {"task_id": "task-1", "action": "open_app", "app": "Safari"}}));
    }
    let result = start_session(&path).unwrap();
    assert_eq!(result["recovery"]["invalidated"], 1);
    assert_eq!(result["execution_enabled"], false);
    assert_eq!(result["pending"], json!([]));
    let broker = DurableBroker::new(&path, None, 60).unwrap();
    assert_eq!(broker.history("task-1"), vec!["SUBMITTED", "CANCELLED"]);
    drop(broker);
    let empty = start_session(&dir.join("empty.sqlite")).unwrap();
    assert_eq!(empty["recovery"]["invalidated"], 0);

    let lock_path = dir.join("locked.sqlite.lock");
    let _lock = InstanceLock::acquire(&lock_path).unwrap();
    assert!(start_session(&dir.join("locked.sqlite")).is_err());

    let report = diagnose(Some("Linux"), Some(&dir), Some(&|_| Some("/bin/true".to_string())));
    assert_eq!(report["ready_for_interactive_demo"], true);
    assert_eq!(report["checks"]["macos"], false);
    assert_eq!(report["checks"]["platform_supported"], true);
    let report = diagnose(Some("Windows"), Some(&dir), Some(&|_| Some("C:\\tool.exe".to_string())));
    assert_eq!(report["ready_for_interactive_demo"], true);
    assert_eq!(report["checks"]["platform_supported"], true);
    let report = diagnose(Some("Plan9"), Some(&dir), Some(&|_| Some("/bin/true".to_string())));
    assert_eq!(report["ready_for_interactive_demo"], false);
    assert_eq!(report["checks"]["platform_supported"], false);
    let empty_home = dir.join("empty-home");
    std::fs::create_dir_all(&empty_home).unwrap();
    let report = diagnose(Some("Darwin"), Some(&empty_home), Some(&|_| None));
    assert_eq!(report["ready_for_interactive_demo"], false);
    assert!(std::fs::read_dir(&empty_home).unwrap().next().is_none());

    // CLI paths that never open a dialog are deterministic on every OS.
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_mission1"))
        .args(["--db", dir.join("cli.sqlite").to_str().unwrap(), "run", "whoami"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let payload: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(payload["reason_code"], "COMMAND_NOT_UNDERSTOOD");

    let out = std::process::Command::new(env!("CARGO_BIN_EXE_local_agent"))
        .args(["--db", dir.join("agent.sqlite").to_str().unwrap()])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    common::cleanup(&dir);
}
