use std::path::PathBuf;

pub fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("chappie-rust-{}-{}", tag, chappie::util::uuid_v4()));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

pub fn cleanup(dir: &PathBuf) {
    let _ = std::fs::remove_dir_all(dir);
}
