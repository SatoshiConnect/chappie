use chappie::mac_approval::approval_prompt;
use chappie::util::current_system;
use serde_json::{json, Value};
use std::io::BufRead;

fn main() {
    if current_system() != "Darwin" {
        println!("{}", json!({"executed": false, "reason_code": "MACOS_REQUIRED"}));
        std::process::exit(2);
    }
    let mut line = String::new();
    let _ = std::io::stdin().lock().read_line(&mut line);
    let result = match serde_json::from_str::<Value>(line.trim()) {
        Ok(request) => approval_prompt(&request, None, None),
        Err(_) => {
            println!("{}", json!({"executed": false, "reason_code": "INVALID_JSON"}));
            std::process::exit(2);
        }
    };
    let executed = result.get("executed") == Some(&Value::Bool(true));
    println!("{}", result);
    std::process::exit(if executed { 0 } else { 1 });
}
