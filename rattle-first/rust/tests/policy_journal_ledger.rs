mod common;

use chappie::approval_broker::ApprovalBroker;
use chappie::audit_log::AuditLog;
use chappie::audited_broker::AuditedBroker;
use chappie::chappie_core::{decide, transition_allowed};
use chappie::durable_broker::DurableBroker;
use chappie::journal::TaskJournal;
use chappie::proposal_protocol::{prepare_proposal, verify_binding};
use chappie::recovery::assess;
use chappie::session_recovery::invalidate_pending;
use chappie::tool_gateway::normalize_proposal;
use serde_json::{json, Value};
use std::cell::Cell;
use std::rc::Rc;

fn base() -> Value {
    json!({
        "protocol_version": 1,
        "request_id": "r1",
        "task_id": "t1",
        "operation": "transition",
        "current_state": "VERIFYING",
        "requested_state": "COMPLETED"
    })
}

fn with(mut value: Value, key: &str, replacement: Value) -> Value {
    value[key] = replacement;
    value
}

#[test]
fn core_requires_verification_and_accepts_verified_true() {
    assert_eq!(decide(&base())["reason_code"], "VERIFICATION_REQUIRED");
    let ok = decide(&with(base(), "verified_result", json!(true)));
    assert_eq!(ok["allowed"], true);
    assert_eq!(ok["reason_code"], "ALLOWED");
}

#[test]
fn core_rejects_string_true_and_invalid_transitions() {
    let bad = decide(&with(base(), "verified_result", json!("true")));
    assert_eq!(bad["allowed"], false);
    assert_eq!(bad["reason_code"], "VERIFICATION_REQUIRED");

    let invalid = decide(&with(with(base(), "current_state", json!("PENDING")), "verified_result", json!(true)));
    assert_eq!(invalid["allowed"], false);
    assert_eq!(invalid["reason_code"], "TRANSITION_FORBIDDEN");

    let terminal = decide(&with(with(base(), "current_state", json!("COMPLETED")), "requested_state", json!("RUNNING")));
    assert_eq!(terminal["reason_code"], "TRANSITION_FORBIDDEN");
}

#[test]
fn core_rejects_bad_protocol_ids_states_and_non_object() {
    assert_eq!(decide(&with(base(), "protocol_version", json!(2)))["reason_code"], "INVALID_PROTOCOL");
    assert_eq!(decide(&with(base(), "protocol_version", json!(true)))["reason_code"], "INVALID_PROTOCOL");
    assert_eq!(decide(&with(base(), "task_id", json!("")))["reason_code"], "INVALID_TASK_ID");
    assert_eq!(decide(&with(base(), "request_id", json!(null)))["reason_code"], "INVALID_REQUEST_ID");
    assert_eq!(decide(&with(base(), "current_state", json!("UNKNOWN")))["reason_code"], "INVALID_STATE");
    assert_eq!(decide(&with(base(), "current_state", json!([])))["reason_code"], "INVALID_STATE");
    assert_eq!(decide(&json!([]))["reason_code"], "INVALID_REQUEST");
    assert_eq!(decide(&json!({"protocol_version":1,"request_id":"r","task_id":"t","operation":"transition","current_state":"PENDING","requested_state":"RUNNING"}))["allowed"], true);
    assert_eq!(decide(&json!({"protocol_version":1,"request_id":"r","task_id":"t","operation":"transition","current_state":"PENDING","requested_state":"CANCELLED"}))["allowed"], true);
}

#[test]
fn core_transition_table_matches_contract() {
    let states = ["PENDING", "RUNNING", "VERIFYING", "FAILED", "COMPLETED", "CANCELLED"];
    let allowed: Vec<(&str, &str)> = states
        .iter()
        .flat_map(|c| states.iter().map(move |r| (*c, *r)))
        .filter(|(c, r)| transition_allowed(c, r, false) || (*c == "VERIFYING" && *r == "COMPLETED"))
        .collect();
    assert_eq!(allowed.len(), 8);
    assert!(!transition_allowed("COMPLETED", "RUNNING", true));
    assert!(!transition_allowed("CANCELLED", "PENDING", false));
    assert!(transition_allowed("VERIFYING", "COMPLETED", true));
    assert!(!transition_allowed("VERIFYING", "COMPLETED", false));
}

#[test]
fn journal_persists_and_is_idempotent() {
    let dir = common::temp_dir("journal");
    let path = dir.join("journal.sqlite");
    let j = TaskJournal::open(&path).unwrap();
    j.create("task1").unwrap();
    let first = j.transition("r1", "task1", "RUNNING", false, None);
    assert_eq!(first["allowed"], true);
    let second = j.transition("r1", "task1", "RUNNING", false, None);
    assert_eq!(first, second);
    assert_eq!(j.state("task1").unwrap(), json!({"state": "RUNNING", "version": 1}));
    drop(j);
    let j = TaskJournal::open(&path).unwrap();
    assert_eq!(j.state("task1").unwrap(), json!({"state": "RUNNING", "version": 1}));
    assert!(j.create("task1").is_err());
    drop(j);
    common::cleanup(&dir);
}

#[test]
fn journal_conflicts_and_verification_rule() {
    let dir = common::temp_dir("journal-conflict");
    let j = TaskJournal::open(&dir.join("journal.sqlite")).unwrap();
    j.create("task1").unwrap();
    assert_eq!(j.transition("r1", "task1", "RUNNING", false, Some(1))["reason_code"], "VERSION_CONFLICT");
    assert_eq!(j.transition("r1", "task1", "RUNNING", false, None)["allowed"], true);
    assert_eq!(j.transition("r1", "task1", "CANCELLED", false, None)["reason_code"], "IDEMPOTENCY_CONFLICT");
    assert_eq!(j.transition("r2", "task1", "VERIFYING", false, None)["allowed"], true);
    assert_eq!(j.transition("r3", "task1", "COMPLETED", false, None)["reason_code"], "VERIFICATION_REQUIRED");
    assert_eq!(j.state("task1").unwrap()["state"], "VERIFYING");
    assert_eq!(j.transition("r4", "task1", "COMPLETED", true, None)["allowed"], true);
    assert_eq!(j.transition("r5", "missing", "RUNNING", false, None)["reason_code"], "TASK_NOT_FOUND");
    assert_eq!(j.transition("", "task1", "RUNNING", false, None)["reason_code"], "INVALID_REQUEST_ID");
    assert_eq!(j.transition("r6", "", "RUNNING", false, None)["reason_code"], "INVALID_TASK_ID");
    drop(j);
    common::cleanup(&dir);
}

#[test]
fn journal_reconciles_interrupted_tasks() {
    let dir = common::temp_dir("journal-reconcile");
    let path = dir.join("journal.sqlite");
    let j = TaskJournal::open(&path).unwrap();
    j.create("task1").unwrap();
    j.transition("r1", "task1", "RUNNING", false, None);
    j.create("task2").unwrap();
    j.transition("r2", "task2", "RUNNING", false, None);
    j.transition("r3", "task2", "VERIFYING", false, None);
    j.create("task3").unwrap();
    j.transition("r4", "task3", "RUNNING", false, None);
    j.transition("r5", "task3", "VERIFYING", false, None);
    j.transition("r6", "task3", "COMPLETED", true, None);
    drop(j);
    let j = TaskJournal::open(&path).unwrap();
    let result = j.reconcile_interrupted();
    assert_eq!(result["reconciled"], 2);
    assert_eq!(j.state("task1").unwrap()["state"], "FAILED");
    assert_eq!(j.state("task2").unwrap()["state"], "FAILED");
    assert_eq!(j.state("task3").unwrap()["state"], "COMPLETED");
    assert_eq!(j.reconcile_interrupted()["reconciled"], 0);
    drop(j);
    common::cleanup(&dir);
}

#[test]
fn proposal_protocol_binding_and_injection() {
    let p = json!({"task_id": "t1", "action": "open_app", "app": "Safari"});
    let prepared = prepare_proposal(&json!({"protocol_version": 1, "proposal": p}));
    assert_eq!(prepared["accepted"], true);
    assert!(verify_binding(&prepared, &p));
    assert!(!verify_binding(&prepared, &json!({"task_id": "t1", "action": "open_app", "app": "Finder"})));
    assert_eq!(prepare_proposal(&json!({"protocol_version": true, "proposal": p}))["accepted"], false);
    let injected = json!({"task_id": "t1", "action": "open_app", "app": "Safari", "approved": true});
    assert_eq!(prepare_proposal(&json!({"protocol_version": 1, "proposal": injected}))["accepted"], false);
    let bad_id = json!({"task_id": "../bad", "action": "open_app", "app": "Safari"});
    assert_eq!(prepare_proposal(&json!({"protocol_version": 1, "proposal": bad_id}))["reason_code"], "INVALID_TASK_ID");
    assert_eq!(prepare_proposal(&json!({"protocol_version": 1}))["reason_code"], "INVALID_ENVELOPE");
}

#[test]
fn gateway_accepts_actions_and_rejects_unknown_or_mixed_fields() {
    let result = normalize_proposal(&json!({"task_id": "a", "action": "open_app", "app": "Safari"}));
    assert_eq!(result["accepted"], true);
    assert_eq!(result["reason_code"], "REQUIRES_LOCAL_USER_APPROVAL");
    assert_eq!(normalize_proposal(&json!({"task_id": "b", "action": "open_url", "url": "https://example.org"}))["accepted"], true);
    assert_eq!(normalize_proposal(&json!({"task_id": "a", "action": "open_app", "app": "Safari", "approved": true}))["reason_code"], "UNKNOWN_FIELDS");
    assert_eq!(normalize_proposal(&json!({"task_id": "a", "action": "shell"}))["reason_code"], "ACTION_NOT_ALLOWED");
    assert_eq!(normalize_proposal(&json!({"task_id": "a", "action": "open_app", "app": "Safari", "url": "https://example.org"}))["reason_code"], "INVALID_FIELDS");
    let big = json!({"task_id": "a".repeat(5000), "action": "open_app", "app": "Safari"});
    assert_eq!(normalize_proposal(&big)["reason_code"], "PROPOSAL_TOO_LARGE");
    assert_eq!(normalize_proposal(&json!([]))["accepted"], false);
    assert_eq!(normalize_proposal(&json!({"task_id": "a", "action": "open_url", "url": "file:///etc/passwd"}))["accepted"], false);
    let run = normalize_proposal(&json!({"task_id": "t1", "action": "run_command", "argv": ["pwd"]}));
    assert_eq!(run["accepted"], true);
    assert_eq!(run["proposal"], json!({"action": "run_command", "argv": ["pwd"], "task_id": "t1"}));
    assert_eq!(normalize_proposal(&json!({"task_id": "t2", "action": "run_command", "argv": ["rm", "-rf", "/"]}))["reason_code"], "COMMAND_NOT_ALLOWED");
    assert_eq!(normalize_proposal(&json!({"task_id": "t3", "action": "read_file", "path": "/etc/passwd"}))["reason_code"], "PATH_NOT_ALLOWED");
    assert_eq!(normalize_proposal(&json!({"task_id": "t4", "action": "write_file", "path": "/tmp/x"}))["reason_code"], "INVALID_FIELDS");
}

#[test]
fn approval_broker_single_use_expiry_denial_mismatch_cancel_replay() {
    let now = Rc::new(Cell::new(100.0));
    let clock_now = now.clone();
    let mut b = ApprovalBroker::new(Some(Box::new(move || clock_now.get())), 10).unwrap();
    let p = json!({"task_id": "task-1", "action": "open_app", "app": "Safari"});
    let e = json!({"protocol_version": 1, "proposal": p});
    let nonce = b.submit(&e)["nonce"].clone();
    assert_eq!(b.consume(&nonce, &p, true)["authorized"], true);
    assert_eq!(b.consume(&nonce, &p, true)["authorized"], false);

    let nonce = b.submit(&json!({"protocol_version": 1, "proposal": {"task_id": "task-2", "action": "open_app", "app": "Safari"}}))["nonce"].clone();
    now.set(110.0);
    assert_eq!(b.consume(&nonce, &json!({"task_id": "task-2", "action": "open_app", "app": "Safari"}), true)["reason_code"], "EXPIRED");

    let nonce = b.submit(&json!({"protocol_version": 1, "proposal": {"task_id": "task-3", "action": "open_app", "app": "Safari"}}))["nonce"].clone();
    let p3 = json!({"task_id": "task-3", "action": "open_app", "app": "Safari"});
    assert_eq!(b.consume(&nonce, &p3, false)["reason_code"], "DENIED");
    assert_eq!(b.consume(&nonce, &p3, true)["authorized"], false);

    let nonce = b.submit(&json!({"protocol_version": 1, "proposal": {"task_id": "task-4", "action": "open_app", "app": "Safari"}}))["nonce"].clone();
    let p4 = json!({"task_id": "task-4", "action": "open_app", "app": "Safari"});
    assert_eq!(b.consume(&nonce, &json!({"task_id": "task-4", "action": "open_app", "app": "Finder"}), true)["reason_code"], "PROPOSAL_MISMATCH");
    assert_eq!(b.consume(&nonce, &p4, true)["authorized"], false);

    let nonce = b.submit(&json!({"protocol_version": 1, "proposal": {"task_id": "task-5", "action": "open_app", "app": "Safari"}}))["nonce"].clone();
    assert!(b.cancel(&nonce));
    assert_eq!(b.consume(&nonce, &json!({"task_id": "task-5", "action": "open_app", "app": "Safari"}), true)["authorized"], false);

    assert_eq!(b.submit(&e)["reason_code"], "TASK_ALREADY_USED");
    assert_eq!(b.consume(&json!(true), &p, true)["reason_code"], "INVALID_NONCE");
    assert!(ApprovalBroker::new(None, 0).is_err());
}

#[test]
fn durable_broker_atomic_history_replay_expiry_mismatch_and_results() {
    let dir = common::temp_dir("durable");
    let path = dir.join("broker.sqlite");
    let now = Rc::new(Cell::new(1000.0));
    let clock_now = now.clone();
    let b = DurableBroker::new(&path, Some(Box::new(move || clock_now.get())), 10).unwrap();
    let p = json!({"task_id": "task-1", "action": "open_app", "app": "Safari"});
    let e = json!({"protocol_version": 1, "proposal": p});
    let nonce = b.submit(&e)["nonce"].clone();
    assert_eq!(b.history("task-1"), vec!["SUBMITTED"]);
    assert_eq!(b.decide(&nonce, &p, "deny")["reason_code"], "DENIED");
    assert_eq!(b.history("task-1"), vec!["SUBMITTED", "DENIED"]);

    let n2 = b.submit(&json!({"protocol_version": 1, "proposal": {"task_id": "task-2", "action": "open_app", "app": "Safari"}}))["nonce"].clone();
    let p2 = json!({"task_id": "task-2", "action": "open_app", "app": "Safari"});
    assert_eq!(b.decide(&n2, &p2, "record")["reason_code"], "RECORDED");
    assert_eq!(b.decide(&n2, &p2, "record")["reason_code"], "UNKNOWN_OR_USED_NONCE");
    assert_eq!(b.submit(&e)["accepted"], false);

    let n3 = b.submit(&json!({"protocol_version": 1, "proposal": {"task_id": "task-3", "action": "open_app", "app": "Safari"}}))["nonce"].clone();
    let p3 = json!({"task_id": "task-3", "action": "open_app", "app": "Safari"});
    now.set(1010.0);
    assert_eq!(b.decide(&n3, &p3, "record")["reason_code"], "EXPIRED");

    let n4 = b.submit(&json!({"protocol_version": 1, "proposal": {"task_id": "task-4", "action": "open_app", "app": "Safari"}}))["nonce"].clone();
    assert_eq!(b.decide(&n4, &json!({"task_id": "task-4", "action": "open_app", "app": "Finder"}), "record")["reason_code"], "MISMATCH");

    let n5 = b.submit(&json!({"protocol_version": 1, "proposal": {"task_id": "task-5", "action": "open_app", "app": "Safari"}}))["nonce"].clone();
    let p5 = json!({"task_id": "task-5", "action": "open_app", "app": "Safari"});
    assert_eq!(b.decide(&n5, &p5, "execute")["reason_code"], "INVALID_DECISION");
    assert_eq!(b.pending(), vec!["task-5"]);

    assert_eq!(b.record_result("task-5", "EXECUTED")["recorded"], true);
    assert_eq!(b.history("task-5"), vec!["SUBMITTED", "EXECUTED"]);
    assert_eq!(b.pending(), vec!["task-5"]);
    assert_eq!(b.decide(&n5, &p5, "record")["reason_code"], "RECORDED");
    assert_eq!(b.record_result("task-5", "bad-status")["reason_code"], "INVALID_STATUS");
    assert_eq!(b.record_result("missing", "EXECUTED")["reason_code"], "UNKNOWN_TASK");
    assert_eq!(b.record_result("", "EXECUTED")["reason_code"], "INVALID_TASK_ID");
    drop(b);

    let b = DurableBroker::new(&path, None, 10).unwrap();
    let n6 = b.submit(&json!({"protocol_version": 1, "proposal": {"task_id": "task-6", "action": "open_app", "app": "Safari"}}))["nonce"].clone();
    let p6 = json!({"task_id": "task-6", "action": "open_app", "app": "Safari"});
    drop(b);
    let b = DurableBroker::new(&path, None, 10).unwrap();
    assert_eq!(b.pending(), vec!["task-6"]);
    assert_eq!(b.decide(&n6, &p6, "cancel")["reason_code"], "CANCELLED");
    drop(b);
    common::cleanup(&dir);
}

#[test]
fn session_recovery_invalidates_pending_and_preserves_terminal() {
    let dir = common::temp_dir("recovery");
    let path = dir.join("ledger.sqlite");
    let p = json!({"task_id": "t1", "action": "open_app", "app": "Safari"});
    let e = json!({"protocol_version": 1, "proposal": p});
    {
        let b = DurableBroker::new(&path, None, 60).unwrap();
        b.submit(&e);
        b.submit(&json!({"protocol_version": 1, "proposal": {"task_id": "t2", "action": "open_app", "app": "Safari"}}));
        let n = b.submit(&json!({"protocol_version": 1, "proposal": {"task_id": "t3", "action": "open_app", "app": "Safari"}}))["nonce"].clone();
        b.decide(&n, &json!({"task_id": "t3", "action": "open_app", "app": "Safari"}), "deny");
    }
    let b = DurableBroker::new(&path, None, 60).unwrap();
    let result = invalidate_pending(&b);
    assert_eq!(result["invalidated"], 2);
    assert_eq!(b.pending(), Vec::<String>::new());
    assert_eq!(b.history("t1"), vec!["SUBMITTED", "CANCELLED"]);
    assert_eq!(b.history("t3"), vec!["SUBMITTED", "DENIED"]);
    assert_eq!(invalidate_pending(&b)["invalidated"], 0);
    drop(b);
    common::cleanup(&dir);
}

#[test]
fn audit_log_and_audited_broker_events() {
    let dir = common::temp_dir("audit");
    let path = dir.join("audit.sqlite");
    let log = AuditLog::open(&path).unwrap();
    log.record("t1", "abc", "SUBMITTED", "PENDING").unwrap();
    log.record("t1", "abc", "DENIED", "USER_DENIED").unwrap();
    assert_eq!(log.list_events("t1").iter().map(|e| e["event"].clone()).collect::<Vec<_>>(), vec![json!("SUBMITTED"), json!("DENIED")]);
    assert!(log.record("t1", "abc", "EXECUTE_SHELL", "ALLOW").is_err());
    assert!(log.list_events("t2").is_empty());
    drop(log);
    let log = AuditLog::open(&path).unwrap();
    assert_eq!(log.list_events("t1").len(), 2);
    drop(log);

    let audit_path = dir.join("audited.sqlite");
    let now = Rc::new(Cell::new(100.0));
    let clock_now = now.clone();
    let mut b = AuditedBroker::new(&audit_path, Some(Box::new(move || clock_now.get())), 10).unwrap();
    let p = json!({"task_id": "task-1", "action": "open_app", "app": "Safari"});
    let e = json!({"protocol_version": 1, "proposal": p});
    let n = b.submit(&e)["nonce"].clone();
    assert_eq!(b.consume(&n, &p, true)["authorized"], true);
    assert_eq!(b.history("task-1").iter().map(|e| e["event"].clone()).collect::<Vec<_>>(), vec![json!("SUBMITTED"), json!("CONSUMED")]);
    let n = b.submit(&json!({"protocol_version": 1, "proposal": {"task_id": "task-2", "action": "open_app", "app": "Safari"}}))["nonce"].clone();
    b.consume(&n, &json!({"task_id": "task-2", "action": "open_app", "app": "Safari"}), false);
    assert_eq!(b.history("task-2").last().unwrap()["event"], "DENIED");
    let n = b.submit(&json!({"protocol_version": 1, "proposal": {"task_id": "task-3", "action": "open_app", "app": "Safari"}}))["nonce"].clone();
    assert!(b.cancel(&n));
    assert_eq!(b.history("task-3").last().unwrap()["event"], "CANCELLED");
    let n = b.submit(&json!({"protocol_version": 1, "proposal": {"task_id": "task-4", "action": "open_app", "app": "Safari"}}))["nonce"].clone();
    now.set(111.0);
    b.consume(&n, &json!({"task_id": "task-4", "action": "open_app", "app": "Safari"}), true);
    assert_eq!(b.history("task-4").last().unwrap()["event"], "EXPIRED");
    let n = b.submit(&json!({"protocol_version": 1, "proposal": {"task_id": "task-5", "action": "open_app", "app": "Safari"}}))["nonce"].clone();
    b.consume(&n, &json!({"task_id": "task-5", "action": "open_app", "app": "Finder"}), true);
    assert_eq!(b.history("task-5").last().unwrap()["event"], "MISMATCH");
    let n = b.submit(&json!({"protocol_version": 1, "proposal": {"task_id": "task-6", "action": "open_app", "app": "Safari"}}))["nonce"].clone();
    b.close();
    let mut b = AuditedBroker::new(&audit_path, None, 10).unwrap();
    assert_eq!(b.history("task-1")[0]["event"], "SUBMITTED");
    assert_eq!(b.consume(&n, &json!({"task_id": "task-6", "action": "open_app", "app": "Safari"}), true)["authorized"], false);
    common::cleanup(&dir);
}

#[test]
fn recovery_assessment_is_read_only_and_strict() {
    let rows = vec![json!({"task_id": "t", "seq": 1, "event": "SUBMITTED"})];
    assert_eq!(assess(&rows).unwrap()[0]["status"], "UNRESOLVED_REQUIRES_MANUAL_REVIEW");
    let rows = vec![
        json!({"task_id": "t", "seq": 1, "event": "SUBMITTED"}),
        json!({"task_id": "t", "seq": 2, "event": "DENIED"}),
    ];
    assert_eq!(assess(&rows).unwrap()[0]["status"], "TERMINAL_RECORDED");
    let rows = vec![
        json!({"task_id": "t", "seq": 1, "event": "SUBMITTED"}),
        json!({"task_id": "t", "seq": 1, "event": "CONSUMED"}),
    ];
    assert_eq!(assess(&rows).unwrap()[0]["status"], "INCONSISTENT_AUDIT");
    let rows = vec![json!({"task_id": "t", "seq": 1, "event": "EXECUTED"})];
    assert_eq!(assess(&rows).unwrap()[0]["status"], "INCONSISTENT_AUDIT");
    assert!(assess(&[]).unwrap().is_empty());
    assert!(assess(&[json!({"task_id": "t", "seq": true, "event": "SUBMITTED"})]).is_err());
}
