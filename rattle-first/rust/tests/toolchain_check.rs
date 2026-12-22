use serde_json::Value;
use std::process::Command;

fn pin_path() -> String {
    format!("{}/../toolchain/upstream.json", env!("CARGO_MANIFEST_DIR"))
}

#[test]
fn toolchain_check_reads_pin_fields_and_reports_fail_closed() {
    let out = Command::new(env!("CARGO_BIN_EXE_toolchain_check"))
        .args([pin_path().as_str(), "--field", "pinned_commit"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&out.stdout).trim(),
        "3237c1496bb7566637d2bacf51c67d8c984d4e56"
    );

    let out = Command::new(env!("CARGO_BIN_EXE_toolchain_check"))
        .args([pin_path().as_str()])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["upstream_pin_loaded"], true);
    assert_eq!(
        report["upstream_repository"],
        "https://github.com/anthropics/rattle"
    );
    assert_eq!(report["upstream_license"], "Apache-2.0");
    assert_eq!(report["formal_proofs_verified"], false);
    assert!(report["note"].as_str().unwrap().contains("No compiler execution"));

    let missing = std::env::temp_dir().join(format!(
        "chappie-missing-pin-{}.json",
        chappie::util::uuid_v4()
    ));
    let out = Command::new(env!("CARGO_BIN_EXE_toolchain_check"))
        .args([missing.to_string_lossy().as_ref()])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["upstream_pin_loaded"], false);
    assert_eq!(report["upstream_repository"], Value::Null);
    assert_eq!(report["ready_for_official_compiler_test"], false);
    assert_eq!(report["ready_for_bootstrap"], false);

    let out = Command::new(env!("CARGO_BIN_EXE_toolchain_check"))
        .args([missing.to_string_lossy().as_ref(), "--field", "repository"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));

    let bad_field = Command::new(env!("CARGO_BIN_EXE_toolchain_check"))
        .args([pin_path().as_str(), "--field", "unknown"])
        .output()
        .unwrap();
    assert_eq!(bad_field.status.code(), Some(1));
}
