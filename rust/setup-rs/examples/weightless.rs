//! Test binary for app replay: `weightless setup ...` / `weightless serve ...`.
fn main() {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    std::process::exit(setup_rs::main(&argv));
}
