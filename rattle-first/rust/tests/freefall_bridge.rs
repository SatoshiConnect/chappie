use std::process::Command;

fn bridge() -> Command {
    Command::new(env!("CARGO_BIN_EXE_freefall_bridge"))
}

#[test]
fn rejects_bad_arguments_without_spawning_freefall() {
    let no_args = bridge().env("CHAPPIE_FREEFALL_BIN", "/nonexistent/freefall").output().unwrap();
    assert_eq!(no_args.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&no_args.stderr).contains("Usage:"));

    for args in [
        vec!["one", "two"],
        vec!["   "],
        vec!["--live"],
        vec!["-x"],
    ] {
        let out = bridge()
            .args(&args)
            .env("CHAPPIE_FREEFALL_BIN", "/nonexistent/freefall")
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(2), "{:?}", args);
    }

    let control = bridge()
        .arg("bad\u{0007}task")
        .env("CHAPPIE_FREEFALL_BIN", "/nonexistent/freefall")
        .output()
        .unwrap();
    assert_eq!(control.status.code(), Some(2));

    let too_long = bridge()
        .arg("x".repeat(4097))
        .env("CHAPPIE_FREEFALL_BIN", "/nonexistent/freefall")
        .output()
        .unwrap();
    assert_eq!(too_long.status.code(), Some(2));
}

#[test]
fn missing_freefall_binary_exits_127() {
    let out = bridge()
        .arg("open notes")
        .env("CHAPPIE_FREEFALL_BIN", "/nonexistent/chappie-freefall-binary")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(127));
    assert!(String::from_utf8_lossy(&out.stderr).contains("Freefall unavailable"));
}

#[cfg(unix)]
#[test]
fn forwards_only_dry_run_flags_to_freefall() {
    use std::os::unix::fs::PermissionsExt;

    let dir = std::env::temp_dir().join(format!("chappie-freefall-{}", chappie::util::uuid_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let capture = dir.join("args.txt");
    let fake = dir.join("freefall");
    std::fs::write(
        &fake,
        format!(
            "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"{}\"\nexit 0\n",
            capture.to_string_lossy()
        ),
    )
    .unwrap();
    let mut perms = std::fs::metadata(&fake).unwrap().permissions();
    perms.set_mode(0o755);
    std::fs::set_permissions(&fake, perms).unwrap();

    let out = bridge()
        .arg("open notes and type hello")
        .env("CHAPPIE_FREEFALL_BIN", &fake)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    let captured = std::fs::read_to_string(&capture).unwrap();
    let lines: Vec<&str> = captured.lines().collect();
    assert_eq!(lines, vec!["run", "--dry-run", "--text", "open notes and type hello"]);

    let _ = std::fs::remove_dir_all(&dir);
}
