use chappie::local_control::jsonl_decide;
use std::io::BufRead;

fn main() {
    let stdin = std::io::stdin();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        println!("{}", jsonl_decide(&line));
    }
}
