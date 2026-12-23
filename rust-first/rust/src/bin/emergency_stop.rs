fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::process::exit(chappie::emergency_stop::main_cli(&args));
}
