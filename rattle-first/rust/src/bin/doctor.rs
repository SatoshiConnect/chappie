fn main() {
    let report = chappie::doctor::diagnose(None, None, None);
    println!("{}", serde_json::to_string_pretty(&report).unwrap_or_default());
}
