//! Test binary: `weightless dash ...` forwarded to the port's command entry.

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) != Some("dash") {
        eprintln!("this test binary only runs `weightless dash`");
        std::process::exit(2);
    }
    std::process::exit(dash_rs::port::cli::main(&args));
}
