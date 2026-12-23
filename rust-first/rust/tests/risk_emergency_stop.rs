mod common;

use chappie::durable_broker::DurableBroker;
use chappie::emergency_stop::{is_engaged, EmergencyStop, EMERGENCY_STOP_ACTIVE};
use chappie::journal::TaskJournal;
use chappie::local_agent::{LocalAgentSession, ProcessOptions};
use chappie::local_control::default_file_roots;
use chappie::mac_approval::approval_message;
use chappie::risk::{risk_tier, risk_tier_name, RiskTier};
use chappie::tool_gateway::normalize_proposal;
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::rc::Rc;

#[test]
fn risk_tiers_cover_all_actions_and_reach_gateway_and_dialog() {
    for action in ["open_app", "open_url"] {
        assert_eq!(risk_tier(action), Some(RiskTier::Low));
        assert_eq!(risk_tier_name(action), Some("LOW"));
    }
    for action in ["read_file", "list_directory"] {
        assert_eq!(risk_tier(action), Some(RiskTier::Medium));
        assert_eq!(risk_tier_name(action), Some("MEDIUM"));
    }
    for action in ["write_file", "run_command"] {
        assert_eq!(risk_tier(action), Some(RiskTier::High));
        assert_eq!(risk_tier_name(action), Some("HIGH"));
    }
    for action in ["shell", "delete_everything", ""] {
        assert_eq!(risk_tier(action), None);
        assert_eq!(risk_tier_name(action), None);
    }

    let low = normalize_proposal(&json!({"task_id": "r1", "action": "open_app", "app": "Safari"}));
    assert_eq!(low["risk_tier"], "LOW");
    let high = normalize_proposal(&json!({"task_id": "r2", "action": "run_command", "argv": ["pwd"]}));
    assert_eq!(high["risk_tier"], "HIGH");
    let note = default_file_roots()[0].join("note.txt").to_string_lossy().to_string();
    let write = normalize_proposal(&json!({"task_id": "r3", "action": "write_file", "path": note, "content": "x"}));
    assert_eq!(write["accepted"], true);
    assert_eq!(write["risk_tier"], "HIGH");

    let low_msg = approval_message(&json!({"task_id": "t1", "action": "open_app", "app": "Safari"}), "abc");
    assert!(low_msg.contains("Risk: LOW"));
    let high_msg = approval_message(&json!({"task_id": "t2", "action": "write_file", "path": note, "content": "x"}), "abc");
    assert!(high_msg.contains("Risk: HIGH"));
    let med_msg = approval_message(&json!({"task_id": "t3", "action": "read_file", "path": note}), "abc");
    assert!(med_msg.contains("Risk: MEDIUM"));
}

#[test]
fn emergency_stop_blocks_new_requests_and_survives_restart_until_release() {
    let dir = common::temp_dir("stop-block");
    let db = dir.join("local.sqlite");
    let stop = EmergencyStop::open(&db).unwrap();
    assert_eq!(stop.status()["engaged"], false);
    assert_eq!(stop.status()["reason_code"], "EMERGENCY_STOP_CLEAR");
    assert!(!is_engaged(&db));

    let consent_calls = Rc::new(Cell::new(0));
    let consent_calls_clone = consent_calls.clone();
    let no_consent = move |_: &Value| -> Result<Value, String> {
        consent_calls_clone.set(consent_calls_clone.get() + 1);
        Ok(json!({"approved": true, "reason_code": "USER_APPROVED"}))
    };
    let executor_calls = Rc::new(Cell::new(0));
    let executor_calls_clone = executor_calls.clone();
    let executor = move |_: &Value, _: bool| -> Result<Value, String> {
        executor_calls_clone.set(executor_calls_clone.get() + 1);
        Ok(json!({"executed": true, "reason_code": "EXECUTED"}))
    };
    let probe = |_: &Value| -> Result<Option<bool>, String> { Ok(Some(false)) };

    let engaged = stop.engage(Some("test emergency"));
    assert_eq!(engaged["engaged"], true);
    assert_eq!(engaged["reason_code"], "EMERGENCY_STOP_ENGAGED");
    assert_eq!(engaged["cancelled_proposals"], 0);
    assert_eq!(engaged["failed_tasks"], 0);
    assert!(is_engaged(&db));
    assert_eq!(stop.status()["engaged"], true);
    assert_eq!(stop.status()["reason"], "test emergency");
    assert_eq!(stop.status()["reason_code"], EMERGENCY_STOP_ACTIVE);

    let mut session = LocalAgentSession::open(&db, 60).unwrap();
    let opts = ProcessOptions {
        consent: Some(&no_consent),
        executor: Some(&executor),
        probe: Some(&probe),
        ..Default::default()
    };
    let result = session
        .process_with(&json!({"task_id": "blocked-1", "action": "open_app", "app": "Safari"}), &opts)
        .unwrap();
    assert_eq!(result["ok"], false);
    assert_eq!(result["reason_code"], EMERGENCY_STOP_ACTIVE);
    assert_eq!(result.get("state"), None);
    assert_eq!(consent_calls.get(), 0);
    assert_eq!(executor_calls.get(), 0);
    assert!(session.journal.as_ref().unwrap().state("blocked-1").is_none());
    assert!(session.broker.as_ref().unwrap().pending().is_empty());
    assert!(session.broker.as_ref().unwrap().history("blocked-1").is_empty());
    session.close();

    // A restart keeps the stop engaged.
    let reopened = EmergencyStop::open(&db).unwrap();
    assert!(reopened.is_engaged().unwrap());
    let mut session = LocalAgentSession::open(&db, 60).unwrap();
    let result = session
        .process_with(&json!({"task_id": "blocked-2", "action": "run_command", "argv": ["pwd"]}), &opts)
        .unwrap();
    assert_eq!(result["reason_code"], EMERGENCY_STOP_ACTIVE);
    assert_eq!(consent_calls.get(), 0);
    assert_eq!(executor_calls.get(), 0);

    // Explicit release lets new requests run again.
    let released = reopened.release(Some("operator checked"));
    assert_eq!(released["engaged"], false);
    assert_eq!(released["reason_code"], "EMERGENCY_STOP_RELEASED");
    assert!(!is_engaged(&db));
    assert_eq!(reopened.status()["reason_code"], "EMERGENCY_STOP_CLEAR");
    let probes = Rc::new(RefCell::new(VecDeque::from([Some(false), Some(true)])));
    let probes_clone = probes.clone();
    let probe = move |_: &Value| -> Result<Option<bool>, String> {
        Ok(probes_clone.borrow_mut().pop_front().unwrap_or(None))
    };
    let opts = ProcessOptions {
        consent: Some(&no_consent),
        executor: Some(&executor),
        probe: Some(&probe),
        ..Default::default()
    };
    let result = session
        .process_with(&json!({"task_id": "after-release", "action": "open_app", "app": "Safari"}), &opts)
        .unwrap();
    assert_eq!(result["state"], "COMPLETED");
    assert_eq!(result["reason_code"], "VERIFIED_APP_RUNNING");
    assert_eq!(consent_calls.get(), 1);
    assert_eq!(executor_calls.get(), 1);
    session.close();
    common::cleanup(&dir);
}

#[test]
fn engaging_emergency_stop_cancels_pending_proposals_and_fails_active_tasks() {
    let dir = common::temp_dir("stop-reconcile");
    let db = dir.join("local.sqlite");
    {
        let broker = DurableBroker::new(&db, None, 60).unwrap();
        let submitted = broker.submit(&json!({
            "protocol_version": 1,
            "proposal": {"task_id": "pending-1", "action": "open_app", "app": "Safari"}
        }));
        assert_eq!(submitted["accepted"], true);
        assert_eq!(broker.pending(), vec!["pending-1".to_string()]);
    }
    {
        let journal = TaskJournal::open(&db).unwrap();
        journal.create("run-1").unwrap();
        assert_eq!(journal.transition("r1", "run-1", "RUNNING", false, Some(0))["allowed"], true);
        journal.create("verify-1").unwrap();
        assert_eq!(journal.transition("r2", "verify-1", "RUNNING", false, Some(0))["allowed"], true);
        assert_eq!(journal.transition("r3", "verify-1", "VERIFYING", false, Some(1))["allowed"], true);
        journal.create("pending-task").unwrap();
    }
    let stop = EmergencyStop::open(&db).unwrap();
    let result = stop.engage(Some("kill switch"));
    assert_eq!(result["engaged"], true);
    assert_eq!(result["reason_code"], "EMERGENCY_STOP_ENGAGED");
    assert_eq!(result["cancelled_proposals"], 1);
    assert_eq!(result["failed_tasks"], 2);

    let broker = DurableBroker::new(&db, None, 60).unwrap();
    assert_eq!(broker.history("pending-1"), vec!["SUBMITTED", "CANCELLED"]);
    assert!(broker.pending().is_empty());

    let journal = TaskJournal::open(&db).unwrap();
    assert_eq!(journal.state("run-1").unwrap()["state"], "FAILED");
    assert_eq!(journal.state("verify-1").unwrap()["state"], "FAILED");
    // PENDING tasks were never started and are not touched.
    assert_eq!(journal.state("pending-task").unwrap()["state"], "PENDING");
    drop(journal);
    drop(broker);
    common::cleanup(&dir);
}

#[test]
fn emergency_stop_checks_mid_flow_before_and_after_execution() {
    let dir = common::temp_dir("stop-midflow");
    let db = dir.join("local.sqlite");
    let stop = Rc::new(EmergencyStop::open(&db).unwrap());
    let session = LocalAgentSession::open(&db, 60).unwrap();
    let executor_calls = Rc::new(Cell::new(0));
    let executor_calls_clone = executor_calls.clone();
    let no_exec = move |_: &Value, _: bool| -> Result<Value, String> {
        executor_calls_clone.set(executor_calls_clone.get() + 1);
        Ok(json!({"executed": true, "reason_code": "EXECUTED"}))
    };
    let probe = |_: &Value| -> Result<Option<bool>, String> { Ok(Some(false)) };

    // Stop engaged while the user dialog is open: no record, no execution.
    let stop_in_consent = stop.clone();
    let consent = move |_: &Value| -> Result<Value, String> {
        stop_in_consent.engage(Some("engaged during dialog"));
        Ok(json!({"approved": true, "reason_code": "USER_APPROVED"}))
    };
    let opts = ProcessOptions {
        consent: Some(&consent),
        executor: Some(&no_exec),
        probe: Some(&probe),
        ..Default::default()
    };
    let result = session
        .process_with(&json!({"task_id": "mid-1", "action": "open_app", "app": "Safari"}), &opts)
        .unwrap();
    assert_eq!(result["ok"], false);
    assert_eq!(result["state"], "FAILED");
    assert_eq!(result["reason_code"], EMERGENCY_STOP_ACTIVE);
    assert_eq!(executor_calls.get(), 0);
    let broker = DurableBroker::new(&db, None, 60).unwrap();
    assert_eq!(
        broker.history("mid-1"),
        vec!["SUBMITTED", "CANCELLED", EMERGENCY_STOP_ACTIVE]
    );
    assert_eq!(session.journal.as_ref().unwrap().state("mid-1").unwrap()["state"], "FAILED");
    stop.release(None);

    // Stop engaged inside the executor: the task must not verify or complete.
    let stop_in_executor = stop.clone();
    let executor_calls_exec = executor_calls.clone();
    let executor = move |_: &Value, _: bool| -> Result<Value, String> {
        executor_calls_exec.set(executor_calls_exec.get() + 1);
        stop_in_executor.engage(Some("engaged during execution"));
        Ok(json!({"executed": true, "reason_code": "EXECUTED"}))
    };
    let consent = |_: &Value| -> Result<Value, String> {
        Ok(json!({"approved": true, "reason_code": "USER_APPROVED"}))
    };
    let probe_calls = Rc::new(Cell::new(0));
    let probe_calls_clone = probe_calls.clone();
    let probe = move |_: &Value| -> Result<Option<bool>, String> {
        probe_calls_clone.set(probe_calls_clone.get() + 1);
        Ok(Some(false))
    };
    let opts = ProcessOptions {
        consent: Some(&consent),
        executor: Some(&executor),
        probe: Some(&probe),
        ..Default::default()
    };
    let result = session
        .process_with(&json!({"task_id": "mid-2", "action": "open_app", "app": "Safari"}), &opts)
        .unwrap();
    assert_eq!(result["ok"], false);
    assert_eq!(result["state"], "FAILED");
    assert_eq!(result["reason_code"], EMERGENCY_STOP_ACTIVE);
    assert_eq!(executor_calls.get(), 1);
    // Only the pre-launch probe ran; post-launch verification did not.
    assert_eq!(probe_calls.get(), 1);
    assert_eq!(
        broker.history("mid-2"),
        vec!["SUBMITTED", "RECORDED", EMERGENCY_STOP_ACTIVE]
    );
    assert_eq!(session.journal.as_ref().unwrap().state("mid-2").unwrap()["state"], "FAILED");
    drop(broker);
    drop(session);
    common::cleanup(&dir);
}

#[test]
fn emergency_stop_fails_closed_when_state_cannot_be_read() {
    let dir = common::temp_dir("stop-failclosed");
    // Opening a directory as SQLite fails, so the stop check must block.
    assert!(is_engaged(&dir));
    let missing_parent = dir.join("no-such-dir").join("local.sqlite");
    assert!(is_engaged(&missing_parent));
    let fresh = dir.join("fresh.sqlite");
    assert!(!is_engaged(&fresh));
    common::cleanup(&dir);
}

#[test]
fn emergency_stop_cli_engages_reports_blocks_mission1_and_releases() {
    let dir = common::temp_dir("stop-cli");
    let db: PathBuf = dir.join("stop-cli.sqlite");
    let db_arg = db.to_string_lossy().to_string();
    let bin = env!("CARGO_BIN_EXE_emergency_stop");

    let run = |args: &[&str]| -> (i32, Value) {
        let out = std::process::Command::new(bin).args(args).output().unwrap();
        let payload: Value = serde_json::from_slice(&out.stdout).unwrap();
        (out.status.code().unwrap_or(-1), payload)
    };

    let (code, status) = run(&["--db", &db_arg, "status"]);
    assert_eq!(code, 0);
    assert_eq!(status["engaged"], false);
    assert_eq!(status["reason_code"], "EMERGENCY_STOP_CLEAR");

    let (code, engaged) = run(&["--db", &db_arg, "engage", "manual", "stop"]);
    assert_eq!(code, 0);
    assert_eq!(engaged["engaged"], true);
    assert_eq!(engaged["reason_code"], "EMERGENCY_STOP_ENGAGED");

    let (code, status) = run(&["--db", &db_arg, "status"]);
    assert_eq!(code, 0);
    assert_eq!(status["engaged"], true);
    assert_eq!(status["reason"], "manual stop");
    assert_eq!(status["reason_code"], EMERGENCY_STOP_ACTIVE);

    // Mission 1 fails closed before any dialog or launch while engaged.
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_mission1"))
        .args(["--db", &db_arg, "open", "Safari"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let payload: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(payload["reason_code"], EMERGENCY_STOP_ACTIVE);
    assert!(payload.get("state").is_none());

    let (code, released) = run(&["--db", &db_arg, "release", "operator", "checked"]);
    assert_eq!(code, 0);
    assert_eq!(released["engaged"], false);
    assert_eq!(released["reason_code"], "EMERGENCY_STOP_RELEASED");

    let (code, status) = run(&["--db", &db_arg, "status"]);
    assert_eq!(code, 0);
    assert_eq!(status["engaged"], false);
    assert_eq!(status["reason"], "operator checked");
    assert_eq!(status["reason_code"], "EMERGENCY_STOP_CLEAR");

    let (code, bad) = run(&["--db", &db_arg, "bogus"]);
    assert_eq!(code, 2);
    assert_eq!(bad["reason_code"], "INVALID_ARGS");
    let (code, bad) = run(&["--db"]);
    assert_eq!(code, 2);
    assert_eq!(bad["reason_code"], "INVALID_ARGS");
    let (code, bad) = run(&[]);
    assert_eq!(code, 2);
    assert_eq!(bad["reason_code"], "INVALID_ARGS");
    common::cleanup(&dir);
}
