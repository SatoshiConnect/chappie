mod common;

use chappie::local_control::{classify, classify_with_roots, execute_with};
use chappie::mac_approval::{
    approval_message, approval_prompt_with, consent_verdict, request_consent, request_fingerprint,
};
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

#[test]
fn app_allowlist_and_unknown_action() {
    assert_eq!(classify(&json!({"action": "open_app", "app": "Safari"})), "APPROVAL_REQUIRED");
    assert_eq!(classify(&json!({"action": "open_app", "app": "TextEdit"})), "APPROVAL_REQUIRED");
    assert_eq!(classify(&json!({"action": "open_app", "app": "Finder"})), "APPROVAL_REQUIRED");
    assert_eq!(classify(&json!({"action": "open_app", "app": "Terminal"})), "APP_NOT_ALLOWED");
    assert_eq!(classify(&json!({"action": "shell", "command": "rm -rf /"})), "ACTION_NOT_ALLOWED");
    assert_eq!(classify(&json!([])), "INVALID_REQUEST");
    assert_eq!(classify(&json!({})), "ACTION_NOT_ALLOWED");
}

#[test]
fn url_safety_rules() {
    for url in [
        "file:///etc/passwd",
        "http://example.org",
        "javascript:alert(1)",
        "https://user:pass@example.org",
        "https://example.org/a b",
        "https://example.org/\n",
        "https://",
        "",
    ] {
        assert_eq!(classify(&json!({"action": "open_url", "url": url})), "INVALID_URL", "{}", url);
    }
    assert_eq!(classify(&json!({"action": "open_url", "url": null})), "INVALID_URL");
    let long = "x".repeat(2049);
    assert_eq!(classify(&json!({"action": "open_url", "url": long})), "INVALID_URL");
    assert_eq!(classify(&json!({"action": "open_url", "url": "https://example.org/a?b=1"})), "APPROVAL_REQUIRED");
    assert_eq!(classify(&json!({"action": "open_url", "url": "https://example.org\r\nX: y"})), "INVALID_URL");
}

#[test]
fn open_url_exact_fields_enforced() {
    assert_eq!(classify(&json!({"action": "open_url"})), "INVALID_FIELDS");
    assert_eq!(
        classify(&json!({"action": "open_url", "url": "https://example.org", "path": "/tmp/x"})),
        "INVALID_FIELDS"
    );
    assert_eq!(
        classify(&json!({"task_id": "x", "action": "open_url", "url": "https://example.org", "approved": true})),
        "INVALID_FIELDS"
    );
}

#[test]
fn execute_requires_approval_and_macos_and_uses_no_shell() {
    assert_eq!(execute_with(&json!({"action": "open_app", "app": "Safari"}), false, None, None)["reason_code"], "APPROVAL_REQUIRED");
    assert_eq!(execute_with(&json!({"action": "open_app", "app": "Safari"}), true, Some("Linux"), None)["reason_code"], "APP_NOT_AVAILABLE");
    assert_eq!(execute_with(&json!({"action": "open_app", "app": "Safari"}), true, Some("Plan9"), None)["reason_code"], "UNSUPPORTED_PLATFORM");
    let seen: RefCell<Vec<Vec<String>>> = RefCell::new(Vec::new());
    let runner = |args: &[String]| -> Result<i32, String> {
        seen.borrow_mut().push(args.to_vec());
        Ok(0)
    };
    let result = execute_with(&json!({"action": "open_url", "url": "https://example.org"}), true, Some("Darwin"), Some(&runner));
    assert_eq!(result["executed"], true);
    assert_eq!(seen.borrow().as_slice(), &[vec!["open".to_string(), "https://example.org".to_string()]]);

    // Mission 2 actions must fail closed and never call the runner.
    let calls = Rc::new(Cell::new(0));
    let calls_clone = calls.clone();
    let runner2 = move |_args: &[String]| -> Result<i32, String> {
        calls_clone.set(calls_clone.get() + 1);
        Ok(0)
    };
    let result = execute_with(&json!({"action": "run_command", "argv": ["pwd"]}), true, Some("Darwin"), Some(&runner2));
    assert_eq!(result["executed"], false);
    assert_eq!(result["reason_code"], "EXECUTION_NOT_IMPLEMENTED");
    assert_eq!(calls.get(), 0);
}

#[test]
fn file_actions_validate_paths_and_roots() {
    let dir = common::temp_dir("file-actions");
    let root = dir.join("allowed");
    let outside = dir.join("outside");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    let roots = vec![root.clone()];
    let note = root.join("note.txt").to_string_lossy().to_string();
    let root_str = root.to_string_lossy().to_string();
    let outside_str = outside.to_string_lossy().to_string();

    assert_eq!(classify_with_roots(&json!({"action": "read_file", "path": note}), Some(&roots)), "APPROVAL_REQUIRED");
    assert_eq!(classify_with_roots(&json!({"action": "list_directory", "path": root_str}), Some(&roots)), "APPROVAL_REQUIRED");
    assert_eq!(classify_with_roots(&json!({"action": "write_file", "path": note, "content": "hello"}), Some(&roots)), "APPROVAL_REQUIRED");

    for bad in [
        json!("note.txt"),
        json!("./note.txt"),
        json!("~/note.txt"),
        json!(""),
        json!(null),
        json!(5),
        json!(format!("{}/bad\u{0}name", root_str)),
        json!(format!("/{}", "x".repeat(1025))),
        json!(format!("{}/bad\nname", root_str)),
    ] {
        assert_eq!(
            classify_with_roots(&json!({"action": "read_file", "path": bad}), Some(&roots)),
            "INVALID_PATH",
            "{}",
            bad
        );
    }
    assert_eq!(
        classify_with_roots(&json!({"action": "read_file", "path": format!("{}/../outside/a.txt", root_str)}), Some(&roots)),
        "PATH_NOT_ALLOWED"
    );
    assert_eq!(
        classify_with_roots(&json!({"action": "read_file", "path": format!("{}/a.txt", outside_str)}), Some(&roots)),
        "PATH_NOT_ALLOWED"
    );
    assert_eq!(
        classify_with_roots(&json!({"action": "write_file", "path": format!("{}/a.txt", outside_str), "content": "x"}), Some(&roots)),
        "PATH_NOT_ALLOWED"
    );
    #[cfg(unix)]
    {
        assert_eq!(classify_with_roots(&json!({"action": "list_directory", "path": "/etc"}), Some(&roots)), "PATH_NOT_ALLOWED");

        let link = root.join("link");
        std::os::unix::fs::symlink(&outside, &link).unwrap();
        let linked = link.join("secret.txt").to_string_lossy().to_string();
        assert_eq!(
            classify_with_roots(&json!({"action": "read_file", "path": linked}), Some(&roots)),
            "PATH_NOT_ALLOWED"
        );
        let linked_new = link.join("new.txt").to_string_lossy().to_string();
        assert_eq!(
            classify_with_roots(&json!({"action": "write_file", "path": linked_new, "content": "x"}), Some(&roots)),
            "PATH_NOT_ALLOWED"
        );
    }
    common::cleanup(&dir);
}

#[test]
fn write_content_rules() {
    let dir = common::temp_dir("content");
    let root = dir.join("allowed");
    std::fs::create_dir_all(&root).unwrap();
    let roots = vec![root.clone()];
    let note = root.join("note.txt").to_string_lossy().to_string();
    for bad in [
        json!(null),
        json!(5),
        json!("a".repeat(1025)),
        json!("bad\u{0}value"),
        json!("bad\u{07}value"),
    ] {
        assert_eq!(
            classify_with_roots(&json!({"action": "write_file", "path": note, "content": bad}), Some(&roots)),
            "INVALID_CONTENT",
            "{}",
            bad
        );
    }
    assert_eq!(
        classify_with_roots(&json!({"action": "write_file", "path": note, "content": "line1\nline2\tok"}), Some(&roots)),
        "APPROVAL_REQUIRED"
    );
    assert_eq!(classify_with_roots(&json!({"action": "read_file"}), Some(&roots)), "INVALID_FIELDS");
    assert_eq!(
        classify_with_roots(&json!({"action": "read_file", "path": note, "content": "x"}), Some(&roots)),
        "INVALID_FIELDS"
    );
    assert_eq!(
        classify_with_roots(&json!({"action": "write_file", "path": note}), Some(&roots)),
        "INVALID_FIELDS"
    );
    assert_eq!(
        classify_with_roots(&json!({"action": "open_app", "app": "Safari", "path": note}), Some(&roots)),
        "INVALID_FIELDS"
    );
    common::cleanup(&dir);
}

#[test]
fn terminal_commands_shell_text_flags_and_roots() {
    let dir = common::temp_dir("terminal");
    let root = dir.join("allowed");
    let outside = dir.join("outside");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    let roots = vec![root.clone()];
    let root_str = root.to_string_lossy().to_string();
    let outside_str = outside.to_string_lossy().to_string();
    let target = root.join("note.txt").to_string_lossy().to_string();

    for argv in [
        json!(["pwd"]),
        json!(["date"]),
        json!(["whoami"]),
        json!(["ls", root_str]),
        json!(["ls", "-la", root_str]),
        json!(["cat", target]),
        json!(["wc", "-l", target]),
    ] {
        assert_eq!(
            classify_with_roots(&json!({"action": "run_command", "argv": argv}), Some(&roots)),
            "APPROVAL_REQUIRED",
            "{}",
            argv
        );
    }
    for argv in [
        json!("ls -la"),
        json!("rm -rf /"),
        json!("cat /etc/passwd; whoami"),
        json!(["ls", format!("{}; rm -rf /", root_str)]),
        json!(["ls", "$(whoami)"]),
        json!(["ls", "`id`"]),
        json!(["ls", "a|b"]),
        json!(["ls", "a && b"]),
        json!(["ls", "*.txt"]),
        json!(["ls", "~/x"]),
        json!(["cat", format!("{}/a\nb", root_str)]),
    ] {
        assert_eq!(
            classify_with_roots(&json!({"action": "run_command", "argv": argv}), Some(&roots)),
            "SHELL_NOT_ALLOWED",
            "{}",
            argv
        );
    }
    for name in ["rm", "sudo", "curl", "python3", "bash", "sh", "open", "mv", "cp", "chmod"] {
        assert_eq!(
            classify_with_roots(&json!({"action": "run_command", "argv": [name, "/tmp/x"]}), Some(&roots)),
            "COMMAND_NOT_ALLOWED",
            "{}",
            name
        );
    }
    assert_eq!(classify_with_roots(&json!({"action": "run_command", "argv": []}), Some(&roots)), "INVALID_ARGV");
    assert_eq!(classify_with_roots(&json!({"action": "run_command", "argv": ["pwd", "x"]}), Some(&roots)), "INVALID_ARGV");
    assert_eq!(classify_with_roots(&json!({"action": "run_command", "argv": ["pwd", 1]}), Some(&roots)), "INVALID_ARGV");
    let nine = json!(["pwd", "pwd", "pwd", "pwd", "pwd", "pwd", "pwd", "pwd", "pwd"]);
    assert_eq!(classify_with_roots(&json!({"action": "run_command", "argv": nine}), Some(&roots)), "INVALID_ARGV");
    assert_eq!(classify_with_roots(&json!({"action": "run_command", "argv": ["ls"]}), Some(&roots)), "INVALID_ARGV");
    assert_eq!(
        classify_with_roots(&json!({"action": "run_command", "argv": ["ls", "-R", root_str]}), Some(&roots)),
        "ARG_NOT_ALLOWED"
    );
    assert_eq!(
        classify_with_roots(&json!({"action": "run_command", "argv": ["cat", root_str, root_str]}), Some(&roots)),
        "INVALID_ARGV"
    );
    assert_eq!(
        classify_with_roots(&json!({"action": "run_command", "argv": ["cat", format!("{}/secret.txt", outside_str)]}), Some(&roots)),
        "PATH_NOT_ALLOWED"
    );
    #[cfg(unix)]
    assert_eq!(
        classify_with_roots(&json!({"action": "run_command", "argv": ["cat", "/etc/passwd"]}), Some(&roots)),
        "PATH_NOT_ALLOWED"
    );
    assert_eq!(
        classify_with_roots(&json!({"action": "run_command", "argv": ["cat", format!("{}/../outside/a.txt", root_str)]}), Some(&roots)),
        "PATH_NOT_ALLOWED"
    );
    assert_eq!(
        classify_with_roots(&json!({"action": "run_command", "argv": ["ls", "relative"]}), Some(&roots)),
        "INVALID_PATH"
    );
    assert_eq!(classify_with_roots(&json!({"action": "run_command"}), Some(&roots)), "INVALID_FIELDS");
    assert_eq!(
        classify_with_roots(&json!({"action": "run_command", "argv": ["pwd"], "path": "/tmp/x"}), Some(&roots)),
        "INVALID_FIELDS"
    );
    common::cleanup(&dir);
}

#[test]
fn fingerprint_covers_all_action_fields() {
    let a = json!({"task_id": "t1", "action": "run_command", "argv": ["pwd"]});
    let b = json!({"task_id": "t1", "action": "run_command", "argv": ["whoami"]});
    assert_ne!(request_fingerprint(&a).unwrap(), request_fingerprint(&b).unwrap());
    let c = json!({"task_id": "t2", "action": "write_file", "path": "/Users/x/Documents/a.txt", "content": "hello"});
    let d = json!({"task_id": "t2", "action": "write_file", "path": "/Users/x/Documents/a.txt", "content": "other"});
    assert_ne!(request_fingerprint(&c).unwrap(), request_fingerprint(&d).unwrap());
}

#[test]
fn approval_dialog_message_and_consent_flow() {
    let seen: Rc<RefCell<Vec<(Vec<String>, String)>>> = Rc::new(RefCell::new(Vec::new()));
    let seen_clone = seen.clone();
    let dialog = move |args: &[String], script: &str| -> Result<(i32, String), String> {
        seen_clone.borrow_mut().push((args.to_vec(), script.to_string()));
        Ok((0, "APPROVED\n".to_string()))
    };
    let request = json!({"task_id": "task-1", "action": "open_app", "app": "Safari"});
    let result = request_consent(&request, Some("Darwin"), Some(&dialog));
    assert_eq!(result["approved"], true);
    assert_eq!(result["reason_code"], "USER_APPROVED");
    let seen = seen.borrow();
    let message = &seen[0].0[2];
    assert_eq!(seen[0].0[0], "osascript");
    assert_eq!(seen[0].0[1], "-");
    assert_eq!(seen[0].1, chappie::mac_approval::SCRIPT);
    assert!(message.contains("Task: task-1"));
    assert!(message.contains("Action: open_app"));
    assert!(message.contains("Target: Safari"));
    assert!(message.contains(&format!("Request code: {}", request_fingerprint(&request).unwrap())));
    assert!(message.contains("single-use"));
    assert!(chappie::mac_approval::SCRIPT.contains("default button \"Deny\""));
    assert!(chappie::mac_approval::SCRIPT.contains("Allow Once"));

    // Every approved dialog is still bound to the request code.
    assert_eq!(
        consent_verdict(&request_fingerprint(&request).unwrap(), &json!({"task_id": "task-1", "action": "open_app", "app": "Finder"})),
        "REQUEST_CHANGED"
    );

    let msg = approval_message(&json!({"task_id": "t1", "action": "run_command", "argv": ["pwd"]}), "abc");
    assert!(msg.contains("Target: pwd"));
    let msg = approval_message(&json!({"task_id": "t1", "action": "write_file", "path": "/Users/x/a", "content": "hello"}), "abc");
    assert!(msg.contains("Content bytes: 5"));

    // Deny response never approves.
    let deny = |_args: &[String], _script: &str| -> Result<(i32, String), String> { Ok((0, "DENIED\n".to_string())) };
    let result = request_consent(&json!({"action": "open_app", "app": "Safari"}), Some("Darwin"), Some(&deny));
    assert_eq!(result["reason_code"], "USER_DENIED");

    // Unsupported actions and unknown platforms never invoke the dialog.
    let calls = Rc::new(Cell::new(0));
    let calls_clone = calls.clone();
    let counting = move |_args: &[String], _script: &str| -> Result<(i32, String), String> {
        calls_clone.set(calls_clone.get() + 1);
        Ok((0, "APPROVED".to_string()))
    };
    let result = request_consent(&json!({"action": "shell", "command": "whoami"}), Some("Darwin"), Some(&counting));
    assert_eq!(result["reason_code"], "ACTION_NOT_ALLOWED");
    let result = request_consent(&json!({"action": "open_app", "app": "Safari"}), Some("Plan9"), Some(&counting));
    assert_eq!(result["reason_code"], "UNSUPPORTED_PLATFORM");
    assert_eq!(calls.get(), 0);
}

#[test]
fn approval_prompt_approves_then_executes_once() {
    let dialog = |_args: &[String], _script: &str| -> Result<(i32, String), String> { Ok((0, "APPROVED\n".to_string())) };
    let calls: Rc<RefCell<Vec<Vec<String>>>> = Rc::new(RefCell::new(Vec::new()));
    let calls_clone = calls.clone();
    let executor = move |args: &[String]| -> Result<i32, String> {
        calls_clone.borrow_mut().push(args.to_vec());
        Ok(0)
    };
    let request = json!({"task_id": "task-1", "action": "open_app", "app": "Safari"});
    let result = approval_prompt_with(&request, Some("Darwin"), Some(&dialog), Some(&executor));
    assert_eq!(result["executed"], true);
    assert_eq!(calls.borrow().len(), 1);
    assert_eq!(calls.borrow()[0], vec!["open".to_string(), "-a".to_string(), "Safari".to_string()]);

    // Denied prompt must not call the executor.
    let deny = |_args: &[String], _script: &str| -> Result<(i32, String), String> { Ok((0, "DENIED".to_string())) };
    let no_exec = |_args: &[String]| -> Result<i32, String> { Err("executor must not run".to_string()) };
    let result = approval_prompt_with(&request, Some("Darwin"), Some(&deny), Some(&no_exec));
    assert_eq!(result["executed"], false);
    assert_eq!(result["reason_code"], "USER_DENIED");
    assert_eq!(Value::Null, result.get("approved").cloned().unwrap_or(Value::Null));
}

#[test]
fn cross_platform_approval_dialogs() {
    let request = json!({"task_id": "task-1", "action": "open_app", "app": "Firefox"});
    let seen: Rc<RefCell<Vec<(Vec<String>, String)>>> = Rc::new(RefCell::new(Vec::new()));
    let seen_clone = seen.clone();
    let ok = move |args: &[String], input: &str| -> Result<(i32, String), String> {
        seen_clone.borrow_mut().push((args.to_vec(), input.to_string()));
        Ok((0, String::new()))
    };
    let result = request_consent(&request, Some("Linux"), Some(&ok));
    assert_eq!(result["approved"], true);
    assert_eq!(result["reason_code"], "USER_APPROVED");
    assert_eq!(seen.borrow()[0].0[0], "zenity");
    assert!(seen.borrow()[0].0.contains(&"--default-cancel".to_string()));
    assert!(seen.borrow()[0].0.iter().any(|a| a.contains("Request code:")));

    let deny = |_args: &[String], _input: &str| -> Result<(i32, String), String> { Ok((1, String::new())) };
    assert_eq!(request_consent(&request, Some("Linux"), Some(&deny))["reason_code"], "USER_DENIED");

    let win_seen: Rc<RefCell<Vec<(Vec<String>, String)>>> = Rc::new(RefCell::new(Vec::new()));
    let win_seen_clone = win_seen.clone();
    let win_ok = move |args: &[String], input: &str| -> Result<(i32, String), String> {
        win_seen_clone.borrow_mut().push((args.to_vec(), input.to_string()));
        Ok((0, "APPROVED\r\n".to_string()))
    };
    let result = request_consent(&request, Some("Windows"), Some(&win_ok));
    assert_eq!(result["approved"], true);
    assert_eq!(win_seen.borrow()[0].0[0], "powershell.exe");
    assert!(win_seen.borrow()[0].1.contains("Request code:"));
    assert!(win_seen.borrow()[0].0.iter().any(|a| a.contains("MessageBox")));

    let win_deny = |_args: &[String], _input: &str| -> Result<(i32, String), String> { Ok((0, "DENIED\r\n".to_string())) };
    assert_eq!(request_consent(&request, Some("Windows"), Some(&win_deny))["reason_code"], "USER_DENIED");

    let plan9 = |_args: &[String], _input: &str| -> Result<(i32, String), String> { Err("dialog must not run".to_string()) };
    assert_eq!(request_consent(&request, Some("Plan9"), Some(&plan9))["reason_code"], "UNSUPPORTED_PLATFORM");
}

#[test]
fn cross_platform_launch_commands() {
    let seen: RefCell<Vec<Vec<String>>> = RefCell::new(Vec::new());
    let runner = |args: &[String]| -> Result<i32, String> {
        seen.borrow_mut().push(args.to_vec());
        Ok(0)
    };
    let url = json!({"action": "open_url", "url": "https://example.org"});
    assert_eq!(execute_with(&url, true, Some("Linux"), Some(&runner))["executed"], true);
    assert_eq!(seen.borrow().last().unwrap(), &vec!["xdg-open".to_string(), "https://example.org".to_string()]);
    assert_eq!(execute_with(&url, true, Some("Windows"), Some(&runner))["executed"], true);
    assert_eq!(
        seen.borrow().last().unwrap(),
        &vec!["rundll32".to_string(), "url.dll,FileProtocolHandler".to_string(), "https://example.org".to_string()]
    );

    let firefox = json!({"action": "open_app", "app": "Firefox"});
    assert_eq!(execute_with(&firefox, true, Some("Linux"), Some(&runner))["executed"], true);
    assert_eq!(seen.borrow().last().unwrap(), &vec!["firefox".to_string()]);
    assert_eq!(execute_with(&firefox, true, Some("Windows"), Some(&runner))["executed"], true);
    assert_eq!(seen.borrow().last().unwrap(), &vec!["firefox.exe".to_string()]);

    let notepad = json!({"action": "open_app", "app": "Notepad"});
    assert_eq!(execute_with(&notepad, true, Some("Windows"), Some(&runner))["executed"], true);
    assert_eq!(seen.borrow().last().unwrap(), &vec!["notepad.exe".to_string()]);

    let safari = json!({"action": "open_app", "app": "Safari"});
    assert_eq!(execute_with(&safari, true, Some("Windows"), Some(&runner))["reason_code"], "APP_NOT_AVAILABLE");
    assert_eq!(execute_with(&safari, true, Some("Linux"), Some(&runner))["reason_code"], "APP_NOT_AVAILABLE");
    assert_eq!(execute_with(&safari, true, Some("Plan9"), Some(&runner))["reason_code"], "UNSUPPORTED_PLATFORM");
}
