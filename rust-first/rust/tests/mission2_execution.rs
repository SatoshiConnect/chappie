mod common;

use chappie::durable_broker::DurableBroker;
use chappie::emergency_stop::{EmergencyStop, EMERGENCY_STOP_ACTIVE};
use chappie::local_agent::{LocalAgentSession, ProcessOptions};
use chappie::local_control::{
    default_file_roots, execute_mission2_with, MAX_READ_BYTES,
};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

fn test_root(tag: &str) -> PathBuf {
    let root = default_file_roots()[0].join(format!("chappie-m2-{}-{}", tag, chappie::util::uuid_v4()));
    std::fs::create_dir_all(&root).unwrap();
    root
}

#[test]
fn mission2_file_executor_reads_lists_writes_and_rejects_bad_paths() {
    let dir = common::temp_dir("m2-files");
    let root = dir.join("allowed");
    let outside = dir.join("outside");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    let roots = vec![root.clone()];
    let note = root.join("note.txt");
    let note_str = note.to_string_lossy().to_string();
    let root_str = root.to_string_lossy().to_string();
    let outside_file = outside.join("secret.txt");
    let outside_str = outside_file.to_string_lossy().to_string();
    std::fs::write(&outside_file, b"secret").unwrap();

    let exec = |request: Value, approved: bool| -> Value {
        execute_mission2_with(&request, approved, Some(&roots), None)
    };

    // Approval is required before any file side effect.
    let result = exec(json!({"action": "write_file", "path": note_str, "content": "hello\n"}), false);
    assert_eq!(result["executed"], false);
    assert_eq!(result["reason_code"], "APPROVAL_REQUIRED");
    assert!(!note.exists());
    let result = exec(json!({"action": "read_file", "path": note_str}), false);
    assert_eq!(result["reason_code"], "APPROVAL_REQUIRED");

    // Paths outside the allowed roots never execute.
    let result = exec(json!({"action": "write_file", "path": outside_str, "content": "x"}), true);
    assert_eq!(result["executed"], false);
    assert_eq!(result["reason_code"], "PATH_NOT_ALLOWED");
    assert_eq!(std::fs::read(&outside_file).unwrap(), b"secret");
    let result = exec(json!({"action": "read_file", "path": outside_str}), true);
    assert_eq!(result["reason_code"], "PATH_NOT_ALLOWED");
    let result = exec(json!({"action": "list_directory", "path": "/"}), true);
    assert_eq!(result["reason_code"], "PATH_NOT_ALLOWED");

    // write_file writes the approved bytes.
    let result = exec(json!({"action": "write_file", "path": note_str, "content": "hello\n"}), true);
    assert_eq!(result["executed"], true);
    assert_eq!(result["reason_code"], "EXECUTED");
    assert_eq!(result["output"]["bytes"], 6);
    assert_eq!(result["output"]["path"], note_str);
    assert_eq!(std::fs::read_to_string(&note).unwrap(), "hello\n");

    // read_file returns UTF-8 content.
    let result = exec(json!({"action": "read_file", "path": note_str}), true);
    assert_eq!(result["executed"], true);
    assert_eq!(result["reason_code"], "EXECUTED");
    assert_eq!(result["output"], "hello\n");

    // list_directory returns sorted names and a count.
    std::fs::write(root.join("alpha.txt"), b"a").unwrap();
    std::fs::create_dir_all(root.join("sub")).unwrap();
    let result = exec(json!({"action": "list_directory", "path": root_str}), true);
    assert_eq!(result["executed"], true);
    assert_eq!(result["reason_code"], "EXECUTED");
    assert_eq!(result["output"]["entries"], json!(["alpha.txt", "note.txt", "sub"]));
    assert_eq!(result["output"]["count"], 3);
    assert_eq!(result["output"]["truncated"], false);

    // Missing, non-UTF8 and wrong-kind targets fail execution.
    let missing = root.join("missing.txt").to_string_lossy().to_string();
    let result = exec(json!({"action": "read_file", "path": missing}), true);
    assert_eq!(result["executed"], false);
    assert_eq!(result["reason_code"], "EXECUTION_FAILED");
    let binary = root.join("bad.bin");
    std::fs::write(&binary, [0xff, 0xfe]).unwrap();
    let result = exec(json!({"action": "read_file", "path": binary.to_string_lossy()}), true);
    assert_eq!(result["reason_code"], "EXECUTION_FAILED");
    let result = exec(json!({"action": "read_file", "path": root_str}), true);
    assert_eq!(result["reason_code"], "EXECUTION_FAILED");
    let result = exec(json!({"action": "write_file", "path": root_str, "content": "x"}), true);
    assert_eq!(result["reason_code"], "EXECUTION_FAILED");
    let result = exec(json!({"action": "list_directory", "path": note_str}), true);
    assert_eq!(result["reason_code"], "EXECUTION_FAILED");
    let result = exec(json!({"action": "write_file", "path": root.join("no-dir/a.txt").to_string_lossy(), "content": "x"}), true);
    assert_eq!(result["reason_code"], "EXECUTION_FAILED");

    // Large files are refused before reading.
    let big = root.join("big.txt");
    std::fs::write(&big, vec![b'a'; MAX_READ_BYTES + 1]).unwrap();
    let result = exec(json!({"action": "read_file", "path": big.to_string_lossy()}), true);
    assert_eq!(result["executed"], false);
    assert_eq!(result["reason_code"], "FILE_TOO_LARGE");

    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&outside, root.join("link")).unwrap();
        let linked_read = root.join("link/secret.txt").to_string_lossy().to_string();
        let result = exec(json!({"action": "read_file", "path": linked_read}), true);
        assert_eq!(result["reason_code"], "PATH_NOT_ALLOWED");
        let linked_write = root.join("link/new.txt").to_string_lossy().to_string();
        let result = exec(json!({"action": "write_file", "path": linked_write, "content": "x"}), true);
        assert_eq!(result["reason_code"], "PATH_NOT_ALLOWED");
        assert!(!outside.join("new.txt").exists());
    }
    common::cleanup(&dir);
}

#[test]
fn mission2_run_command_executes_allowlist_without_shell() {
    let dir = common::temp_dir("m2-run");
    let root = dir.join("allowed");
    let outside = dir.join("outside");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    let roots = vec![root.clone()];
    let note = root.join("note.txt");
    let note_str = note.to_string_lossy().to_string();
    std::fs::write(&note, b"data").unwrap();
    let outside_file = outside.join("secret.txt");
    let outside_str = outside_file.to_string_lossy().to_string();

    let calls: Rc<RefCell<Vec<Vec<String>>>> = Rc::new(RefCell::new(Vec::new()));
    let response = Rc::new(RefCell::new(Ok((0, "ok\n".to_string()))));
    let calls_clone = calls.clone();
    let response_clone = response.clone();
    let runner = move |argv: &[String]| -> Result<(i32, String), String> {
        calls_clone.borrow_mut().push(argv.to_vec());
        response_clone.borrow().clone()
    };
    let exec = |request: Value, approved: bool| -> Value {
        execute_mission2_with(&request, approved, Some(&roots), Some(&runner))
    };

    let result = exec(json!({"action": "run_command", "argv": ["pwd"]}), true);
    assert_eq!(result["executed"], true);
    assert_eq!(result["reason_code"], "EXECUTED");
    assert_eq!(result["output"], json!({"exit_code": 0, "stdout": "ok\n", "truncated": false}));
    assert_eq!(calls.borrow().len(), 1);
    assert_eq!(calls.borrow()[0], vec!["pwd".to_string()]);

    // Nonzero exit and runner errors are execution failures.
    *response.borrow_mut() = Ok((2, "bad\n".to_string()));
    let result = exec(json!({"action": "run_command", "argv": ["pwd"]}), true);
    assert_eq!(result["executed"], false);
    assert_eq!(result["reason_code"], "EXECUTION_FAILED");
    *response.borrow_mut() = Err("spawn failed".to_string());
    let result = exec(json!({"action": "run_command", "argv": ["pwd"]}), true);
    assert_eq!(result["reason_code"], "EXECUTION_FAILED");
    assert_eq!(calls.borrow().len(), 3);

    // Denied and invalid commands never reach the runner.
    let result = exec(json!({"action": "run_command", "argv": ["pwd"]}), false);
    assert_eq!(result["reason_code"], "APPROVAL_REQUIRED");
    for (request, code) in [
        (json!({"action": "run_command", "argv": "ls -la"}), "SHELL_NOT_ALLOWED"),
        (json!({"action": "run_command", "argv": ["ls", format!("{}; rm -rf /", dir.to_string_lossy())]}), "SHELL_NOT_ALLOWED"),
        (json!({"action": "run_command", "argv": ["rm", "-rf", "/"]}), "COMMAND_NOT_ALLOWED"),
        (json!({"action": "run_command", "argv": ["cat", outside_str]}), "PATH_NOT_ALLOWED"),
        (json!({"action": "run_command", "argv": ["ls"]}), "INVALID_ARGV"),
    ] {
        let result = exec(request, true);
        assert_eq!(result["executed"], false);
        assert_eq!(result["reason_code"], code);
    }
    assert_eq!(calls.borrow().len(), 3);

    // Allowed path command reaches the runner with an argv array.
    *response.borrow_mut() = Ok((0, "data".to_string()));
    let result = exec(json!({"action": "run_command", "argv": ["cat", note_str]}), true);
    assert_eq!(result["executed"], true);
    assert_eq!(calls.borrow().len(), 4);
    assert_eq!(calls.borrow()[3], vec!["cat".to_string(), note_str.clone()]);

    // Real process execution without a shell: whoami exists on all three OSes.
    let result = execute_mission2_with(
        &json!({"action": "run_command", "argv": ["whoami"]}),
        true,
        Some(&roots),
        None,
    );
    assert_eq!(result["executed"], true);
    assert_eq!(result["reason_code"], "EXECUTED");
    assert_eq!(result["output"]["exit_code"], 0);
    assert!(!result["output"]["stdout"].as_str().unwrap().trim().is_empty());
    common::cleanup(&dir);
}

#[test]
fn agent_real_mission2_execution_uses_broker_and_probes() {
    let dir = common::temp_dir("m2-agent");
    let db = dir.join("local.sqlite");
    let root = test_root("agent");
    let note = root.join("note.txt");
    let note_str = note.to_string_lossy().to_string();
    let root_str = root.to_string_lossy().to_string();
    let missing = root.join("missing.txt").to_string_lossy().to_string();
    let stopped_path = root.join("stopped.txt");
    let stopped_str = stopped_path.to_string_lossy().to_string();

    let consent = |_: &Value| -> Result<Value, String> {
        Ok(json!({"approved": true, "reason_code": "USER_APPROVED"}))
    };
    let opts = ProcessOptions {
        consent: Some(&consent),
        ..Default::default()
    };
    let mut session = LocalAgentSession::open(&db, 60).unwrap();

    // write_file: real write, then the default probe checks the real content.
    let result = session
        .process_with(
            &json!({"task_id": "m2-w1", "action": "write_file", "path": note_str, "content": "from agent\n"}),
            &opts,
        )
        .unwrap();
    assert_eq!(result["ok"], true);
    assert_eq!(result["state"], "COMPLETED");
    assert_eq!(result["reason_code"], "VERIFIED_FILE_WRITTEN");
    assert_eq!(result["output"]["bytes"], 11);
    assert_eq!(std::fs::read_to_string(&note).unwrap(), "from agent\n");

    // read_file: real read, output is returned, probe verifies readability.
    let result = session
        .process_with(&json!({"task_id": "m2-r1", "action": "read_file", "path": note_str}), &opts)
        .unwrap();
    assert_eq!(result["ok"], true);
    assert_eq!(result["state"], "COMPLETED");
    assert_eq!(result["reason_code"], "VERIFIED_FILE_READABLE");
    assert_eq!(result["output"], "from agent\n");

    // list_directory: real listing, probe verifies the directory is listable.
    let result = session
        .process_with(&json!({"task_id": "m2-l1", "action": "list_directory", "path": root_str}), &opts)
        .unwrap();
    assert_eq!(result["ok"], true);
    assert_eq!(result["state"], "COMPLETED");
    assert_eq!(result["reason_code"], "VERIFIED_DIRECTORY_LISTABLE");
    let entries = result["output"]["entries"].as_array().unwrap();
    assert!(entries.iter().any(|value| value == "note.txt"));
    assert_eq!(result["output"]["count"], entries.len());

    // run_command: real command runs; no read-only probe exists, so VERIFYING.
    let result = session
        .process_with(&json!({"task_id": "m2-c1", "action": "run_command", "argv": ["whoami"]}), &opts)
        .unwrap();
    assert_eq!(result["ok"], true);
    assert_eq!(result["state"], "VERIFYING");
    assert_eq!(result["reason_code"], "VERIFICATION_UNAVAILABLE");
    assert_eq!(result["output"]["exit_code"], 0);
    assert!(!result["output"]["stdout"].as_str().unwrap().trim().is_empty());

    // A real execution failure is recorded and creates no file.
    let result = session
        .process_with(&json!({"task_id": "m2-r2", "action": "read_file", "path": missing}), &opts)
        .unwrap();
    assert_eq!(result["ok"], false);
    assert_eq!(result["state"], "FAILED");
    assert_eq!(result["reason_code"], "EXECUTION_FAILED");

    // Denied consent never executes the real write.
    let deny_consent = |_: &Value| -> Result<Value, String> {
        Ok(json!({"approved": false, "reason_code": "USER_DENIED"}))
    };
    let deny_opts = ProcessOptions {
        consent: Some(&deny_consent),
        ..Default::default()
    };
    let denied_path = root.join("denied.txt");
    let result = session
        .process_with(
            &json!({"task_id": "m2-w2", "action": "write_file", "path": denied_path.to_string_lossy(), "content": "no"}),
            &deny_opts,
        )
        .unwrap();
    assert_eq!(result["state"], "FAILED");
    assert_eq!(result["reason_code"], "USER_DENIED");
    assert!(!denied_path.exists());

    // Emergency Stop engaged during consent blocks the real execution.
    let stop = EmergencyStop::open(&db).unwrap();
    let stop_for_consent = std::rc::Rc::new(stop);
    let stop_in_consent = stop_for_consent.clone();
    let stopping_consent = move |_: &Value| -> Result<Value, String> {
        stop_in_consent.engage(Some("test"));
        Ok(json!({"approved": true, "reason_code": "USER_APPROVED"}))
    };
    let stop_opts = ProcessOptions {
        consent: Some(&stopping_consent),
        ..Default::default()
    };
    let result = session
        .process_with(
            &json!({"task_id": "m2-w3", "action": "write_file", "path": stopped_str, "content": "no"}),
            &stop_opts,
        )
        .unwrap();
    assert_eq!(result["state"], "FAILED");
    assert_eq!(result["reason_code"], EMERGENCY_STOP_ACTIVE);
    assert!(!stopped_path.exists());
    stop_for_consent.release(None);

    let broker = DurableBroker::new(&db, None, 60).unwrap();
    assert_eq!(
        broker.history("m2-w1"),
        vec!["SUBMITTED", "RECORDED", "EXECUTED", "VERIFIED_FILE_WRITTEN"]
    );
    assert_eq!(
        broker.history("m2-r1"),
        vec!["SUBMITTED", "RECORDED", "EXECUTED", "VERIFIED_FILE_READABLE"]
    );
    assert_eq!(
        broker.history("m2-l1"),
        vec!["SUBMITTED", "RECORDED", "EXECUTED", "VERIFIED_DIRECTORY_LISTABLE"]
    );
    assert_eq!(
        broker.history("m2-c1"),
        vec!["SUBMITTED", "RECORDED", "EXECUTED", "VERIFICATION_UNAVAILABLE"]
    );
    assert_eq!(
        broker.history("m2-r2"),
        vec!["SUBMITTED", "RECORDED", "EXECUTION_FAILED"]
    );
    assert_eq!(
        broker.history("m2-w2"),
        vec!["SUBMITTED", "DENIED", "USER_DENIED"]
    );
    assert_eq!(
        broker.history("m2-w3"),
        vec!["SUBMITTED", "CANCELLED", EMERGENCY_STOP_ACTIVE]
    );
    assert!(broker.pending().is_empty());

    drop(broker);
    session.close();
    let _ = std::fs::remove_dir_all(&root);
    common::cleanup(&dir);
}
