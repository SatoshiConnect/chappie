fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::process::exit(chappie::broker_session::main_cli(&args));
}
