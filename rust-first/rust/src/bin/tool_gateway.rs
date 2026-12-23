use chappie::tool_gateway::normalize_proposal;
use serde_json::{json, Value};
use std::io::BufRead;

fn main() {
    let stdin = std::io::stdin();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        let value = match serde_json::from_str::<Value>(&line) {
            Ok(value) => normalize_proposal(&value),
            Err(_) => json!({"accepted": false, "reason_code": "INVALID_JSON"}),
        };
        println!("{}", value);
    }
}
