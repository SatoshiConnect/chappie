//! Safe, non-executing startup for a single local broker session.
use crate::durable_broker::DurableBroker;
use crate::instance_lock::{InstanceLock, LockError};
use crate::local_agent::{expand_tilde, home_default, make_private_dir};
use crate::session_recovery::invalidate_pending;
use serde_json::{json, Value};
use std::path::Path;

pub fn start_session(path: &Path) -> Result<Value, LockError> {
    let _lock = InstanceLock::acquire(&{
        let mut name = path.as_os_str().to_os_string();
        name.push(".lock");
        std::path::PathBuf::from(name)
    })?;
    let broker = DurableBroker::new(path, None, 60).map_err(LockError::Io)?;
    let recovery = invalidate_pending(&broker);
    let pending = broker.pending();
    broker.close();
    Ok(json!({
        "ready": true,
        "recovery": recovery,
        "pending": pending,
        "execution_enabled": false
    }))
}

pub fn main_cli(args: &[String]) -> i32 {
    let mut db = home_default(".chappie/broker.sqlite");
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if arg == "--db" {
            if let Some(value) = iter.next() {
                db = expand_tilde(value);
            }
        }
    }
    if let Some(parent) = db.parent() {
        let _ = std::fs::create_dir_all(parent);
        make_private_dir(parent);
    }
    match start_session(&db) {
        Ok(result) => {
            println!("{}", result);
            0
        }
        Err(LockError::AlreadyRunning) => {
            println!("{}", json!({"ready": false, "reason_code": "BROKER_ALREADY_RUNNING"}));
            3
        }
        Err(err) => {
            println!("{}", json!({"ready": false, "reason_code": "STORAGE_ERROR", "detail": err.to_string()}));
            2
        }
    }
}
