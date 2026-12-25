use std::path::PathBuf;
use std::process::Command;

fn has_headers(dir: &PathBuf) -> bool {
    dir.join("include/mujoco/mujoco.h").is_file()
}

fn python_mujoco_home() -> Option<PathBuf> {
    let pythons = [
        std::env::var("CHAPPIE_PYTHON").ok(),
        Some("python3".to_string()),
        Some("python".to_string()),
    ];
    for python in pythons.into_iter().flatten() {
        let output = Command::new(&python)
            .args(["-c", "import mujoco, os; print(os.path.dirname(mujoco.__file__))"])
            .output();
        if let Ok(output) = output {
            if output.status.success() {
                let dir = PathBuf::from(String::from_utf8_lossy(&output.stdout).trim());
                if has_headers(&dir) {
                    return Some(dir);
                }
            }
        }
    }
    None
}

fn find_mujoco_home() -> Option<PathBuf> {
    if let Ok(home) = std::env::var("MUJOCO_HOME") {
        let dir = PathBuf::from(home);
        if has_headers(&dir) {
            return Some(dir);
        }
    }
    if let Some(dir) = python_mujoco_home() {
        return Some(dir);
    }
    None
}

fn find_lib(home: &PathBuf) -> Option<PathBuf> {
    let mut libs: Vec<PathBuf> = std::fs::read_dir(home)
        .ok()?
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .map(|name| {
                    name.starts_with("libmujoco")
                        && (name.ends_with(".dylib") || name.contains(".so"))
                })
                .unwrap_or(false)
        })
        .collect();
    // prefer an unversioned libmujoco.so over libmujoco.so.3.x.y
    libs.sort_by_key(|path| {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
        (name.contains(".so."), name)
    });
    libs.into_iter().next()
}

fn main() {
    println!("cargo:rerun-if-changed=csrc/chappie_ctrl.c");
    println!("cargo:rerun-if-env-changed=MUJOCO_HOME");
    println!("cargo:rerun-if-env-changed=CHAPPIE_PYTHON");
    let home = find_mujoco_home().expect(
        "MuJoCo headers not found. Install the MuJoCo Python package (python3 -m pip install mujoco) or set MUJOCO_HOME.",
    );
    let lib = find_lib(&home).unwrap_or_else(|| {
        panic!(
            "libmujoco shared library not found in {} (needed: libmujoco*.dylib or libmujoco*.so)",
            home.display()
        )
    });
    let quoted = format!("\"{}\"", lib.display());
    cc::Build::new()
        .file("csrc/chappie_ctrl.c")
        .include(home.join("include"))
        .define("CHAPPIE_DEFAULT_MUJOCO_LIB", Some(quoted.as_str()))
        .warnings(false)
        .opt_level(2)
        .compile("chappie_ctrl");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        println!("cargo:rustc-link-lib=dl");
    }
}
