use chappie::chappie_core::decide;
use serde_json::{json, Value};
use std::io::BufRead;

fn main() {
    let stdin = std::io::stdin();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        let value = match serde_json::from_str::<Value>(&line) {
            Ok(value) => decide(&value),
            Err(_) => json!({"allowed": false, "reason_code": "INVALID_JSON"}),
        };
        println!("{}", value);
    }
}
