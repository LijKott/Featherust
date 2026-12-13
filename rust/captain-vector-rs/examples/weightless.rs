//! Test binary for the app cases: `weightless <validate|inspect|export|audit|bake> ...`.
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::process::exit(captain_vector_rs::port::cli::main(&args));
}
