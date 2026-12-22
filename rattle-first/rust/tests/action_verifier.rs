mod common;

use chappie::action_verifier::{probe, verification_codes};
use chappie::durable_broker::DurableBroker;
use chappie::local_agent::{LocalAgentSession, ProcessOptions};
use chappie::local_control::default_file_roots;
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

#[test]
fn file_action_probes_check_postconditions() {
    let dir = common::temp_dir("action-probe");
    let note = dir.join("note.txt");
    std::fs::write(&note, b"hello\n").unwrap();
    let note_str = note.to_string_lossy().to_string();
    let dir_str = dir.to_string_lossy().to_string();
    let missing = dir.join("missing.txt").to_string_lossy().to_string();

    assert_eq!(probe(&json!({"action": "read_file", "path": note_str}), None, None), Some(true));
    assert_eq!(probe(&json!({"action": "read_file", "path": missing}), None, None), Some(false));
    assert_eq!(probe(&json!({"action": "read_file", "path": dir_str}), None, None), Some(false));
    assert_eq!(probe(&json!({"action": "read_file", "path": 5}), None, None), None);
    let binary = dir.join("bad.bin");
    std::fs::write(&binary, [0xff, 0xfe]).unwrap();
    assert_eq!(
        probe(&json!({"action": "read_file", "path": binary.to_string_lossy()}), None, None),
        Some(false)
    );

    assert_eq!(probe(&json!({"action": "list_directory", "path": dir_str}), None, None), Some(true));
    assert_eq!(probe(&json!({"action": "list_directory", "path": note_str}), None, None), Some(false));
    assert_eq!(probe(&json!({"action": "list_directory", "path": missing}), None, None), Some(false));
    assert_eq!(probe(&json!({"action": "list_directory"}), None, None), None);

    assert_eq!(
        probe(&json!({"action": "write_file", "path": note_str, "content": "hello\n"}), None, None),
        Some(true)
    );
    assert_eq!(
        probe(&json!({"action": "write_file", "path": note_str, "content": "other"}), None, None),
        Some(false)
    );
    assert_eq!(
        probe(&json!({"action": "write_file", "path": missing, "content": "hello\n"}), None, None),
        Some(false)
    );
    assert_eq!(probe(&json!({"action": "write_file", "path": note_str}), None, None), None);
    assert_eq!(
        probe(&json!({"action": "write_file", "path": note_str, "content": 5}), None, None),
        None
    );
    assert_eq!(
        probe(&json!({"action": "write_file", "path": dir_str, "content": "x"}), None, None),
        Some(false)
    );

    // No read-only probe exists for URLs or read-only commands.
    let no_call = |_: &[String]| -> Result<(i32, String), String> { Err("runner must not run".to_string()) };
    assert_eq!(
        probe(&json!({"action": "open_url", "url": "https://example.org"}), Some("Darwin"), Some(&no_call)),
        None
    );
    assert_eq!(
        probe(&json!({"action": "run_command", "argv": ["pwd"]}), Some("Darwin"), Some(&no_call)),
        None
    );
    assert_eq!(probe(&json!({"action": "shell", "command": "whoami"}), Some("Darwin"), Some(&no_call)), None);
    assert_eq!(probe(&json!([]), Some("Darwin"), Some(&no_call)), None);

    // open_app delegates to the process probe.
    let calls: Rc<RefCell<Vec<Vec<String>>>> = Rc::new(RefCell::new(Vec::new()));
    let calls_clone = calls.clone();
    let running = move |args: &[String]| -> Result<(i32, String), String> {
        calls_clone.borrow_mut().push(args.to_vec());
        Ok((0, "123\n".to_string()))
    };
    assert_eq!(
        probe(&json!({"action": "open_app", "app": "Safari"}), Some("Darwin"), Some(&running)),
        Some(true)
    );
    assert_eq!(calls.borrow()[0], vec!["pgrep".to_string(), "-x".to_string(), "Safari".to_string()]);

    assert_eq!(verification_codes("read_file").unwrap().0, "VERIFIED_FILE_READABLE");
    assert_eq!(verification_codes("list_directory").unwrap().0, "VERIFIED_DIRECTORY_LISTABLE");
    assert_eq!(verification_codes("write_file").unwrap().0, "VERIFIED_FILE_WRITTEN");
    assert_eq!(verification_codes("open_app").unwrap().0, "VERIFIED_APP_RUNNING");
    assert!(verification_codes("shell").is_none());
    common::cleanup(&dir);
}

#[test]
fn local_agent_uses_per_action_probes() {
    let dir = common::temp_dir("agent-action-probes");
    let db = dir.join("local.sqlite");
    // The broker re-checks file paths against the default file roots, so use a
    // unique folder under the first default root and remove it at the end.
    let default_roots = default_file_roots();
    let root = default_roots[0].join(format!("chappie-test-{}", chappie::util::uuid_v4()));
    std::fs::create_dir_all(&root).unwrap();
    let note = root.join("note.txt");
    let note_str = note.to_string_lossy().to_string();
    let root_str = root.to_string_lossy().to_string();
    let consent = |_: &Value| -> Result<Value, String> {
        Ok(json!({"approved": true, "reason_code": "USER_APPROVED"}))
    };
    let executor = |request: &Value, approved: bool| -> Result<Value, String> {
        assert!(approved);
        if request["action"] == "write_file" {
            std::fs::write(
                request["path"].as_str().unwrap(),
                request["content"].as_str().unwrap().as_bytes(),
            )
            .unwrap();
        }
        Ok(json!({"executed": true, "reason_code": "EXECUTED"}))
    };
    let mut session = LocalAgentSession::open(&db, 60).unwrap();
    let opts = ProcessOptions {
        consent: Some(&consent),
        executor: Some(&executor),
        ..Default::default()
    };

    // write_file: the default probe checks the real file content after execution.
    let result = session
        .process_with(
            &json!({"task_id": "w1", "action": "write_file", "path": note_str, "content": "hello\n"}),
            &opts,
        )
        .unwrap();
    assert_eq!(result["state"], "COMPLETED");
    assert_eq!(result["reason_code"], "VERIFIED_FILE_WRITTEN");
    let broker = DurableBroker::new(&db, None, 60).unwrap();
    assert_eq!(
        broker.history("w1"),
        vec!["SUBMITTED", "RECORDED", "EXECUTED", "VERIFIED_FILE_WRITTEN"]
    );

    // The file already has the approved content before the action. That is not
    // an "already running" case: the result after execution is what counts.
    let result = session
        .process_with(
            &json!({"task_id": "w2", "action": "write_file", "path": note_str, "content": "hello\n"}),
            &opts,
        )
        .unwrap();
    assert_eq!(result["state"], "COMPLETED");
    assert_eq!(result["reason_code"], "VERIFIED_FILE_WRITTEN");

    // read_file and list_directory: the file and directory exist, so probes pass.
    let result = session
        .process_with(&json!({"task_id": "r1", "action": "read_file", "path": note_str}), &opts)
        .unwrap();
    assert_eq!(result["state"], "COMPLETED");
    assert_eq!(result["reason_code"], "VERIFIED_FILE_READABLE");
    let result = session
        .process_with(&json!({"task_id": "l1", "action": "list_directory", "path": root_str}), &opts)
        .unwrap();
    assert_eq!(result["state"], "COMPLETED");
    assert_eq!(result["reason_code"], "VERIFIED_DIRECTORY_LISTABLE");

    // Executor claims success but does not write. The probe must fail the task.
    let fake_exec = |_: &Value, _: bool| -> Result<Value, String> {
        Ok(json!({"executed": true, "reason_code": "EXECUTED"}))
    };
    let opts_fake = ProcessOptions {
        consent: Some(&consent),
        executor: Some(&fake_exec),
        ..Default::default()
    };
    let missing = root.join("never.txt").to_string_lossy().to_string();
    let result = session
        .process_with(
            &json!({"task_id": "w3", "action": "write_file", "path": missing, "content": "hello"}),
            &opts_fake,
        )
        .unwrap();
    assert_eq!(result["ok"], false);
    assert_eq!(result["state"], "FAILED");
    assert_eq!(result["reason_code"], "VERIFICATION_FAILED_FILE_NOT_WRITTEN");
    assert_eq!(
        broker.history("w3"),
        vec!["SUBMITTED", "RECORDED", "EXECUTED", "VERIFICATION_FAILED_FILE_NOT_WRITTEN"]
    );

    // run_command has no read-only probe, so it stays unverified.
    let result = session
        .process_with(&json!({"task_id": "c1", "action": "run_command", "argv": ["pwd"]}), &opts)
        .unwrap();
    assert_eq!(result["state"], "VERIFYING");
    assert_eq!(result["reason_code"], "VERIFICATION_UNAVAILABLE");
    assert_eq!(
        broker.history("c1"),
        vec!["SUBMITTED", "RECORDED", "EXECUTED", "VERIFICATION_UNAVAILABLE"]
    );

    // open_url still has no local probe.
    let result = session
        .process_with(&json!({"task_id": "u1", "action": "open_url", "url": "https://example.org"}), &opts)
        .unwrap();
    assert_eq!(result["state"], "VERIFYING");
    assert_eq!(result["reason_code"], "VERIFICATION_UNAVAILABLE");

    // A probe error after execution fails closed with VERIFICATION_ERROR.
    let calls = Rc::new(Cell::new(0));
    let calls_clone = calls.clone();
    let error_probe = move |_: &Value| -> Result<Option<bool>, String> {
        let n = calls_clone.get() + 1;
        calls_clone.set(n);
        if n == 1 { Ok(None) } else { Err("probe failed".to_string()) }
    };
    let opts_err = ProcessOptions {
        consent: Some(&consent),
        executor: Some(&fake_exec),
        probe: Some(&error_probe),
        ..Default::default()
    };
    let result = session
        .process_with(
            &json!({"task_id": "w4", "action": "write_file", "path": note_str, "content": "new"}),
            &opts_err,
        )
        .unwrap();
    assert_eq!(result["state"], "FAILED");
    assert_eq!(result["reason_code"], "VERIFICATION_ERROR");
    assert_eq!(
        broker.history("w4"),
        vec!["SUBMITTED", "RECORDED", "EXECUTED", "VERIFICATION_ERROR"]
    );

    // write_file outside the file roots is rejected before any prompt.
    let outside = dir.join("outside.txt").to_string_lossy().to_string();
    let no_consent = |_: &Value| -> Result<Value, String> { Err("consent must not run".to_string()) };
    let opts_out = ProcessOptions {
        consent: Some(&no_consent),
        ..Default::default()
    };
    let result = session
        .process_with(
            &json!({"task_id": "w5", "action": "write_file", "path": outside, "content": "x"}),
            &opts_out,
        )
        .unwrap();
    assert_eq!(result["ok"], false);
    assert_eq!(result["reason_code"], "PATH_NOT_ALLOWED");
    assert!(session.journal.as_ref().unwrap().state("w5").is_none());

    drop(broker);
    session.close();
    let _ = std::fs::remove_dir_all(&root);
    common::cleanup(&dir);
}
