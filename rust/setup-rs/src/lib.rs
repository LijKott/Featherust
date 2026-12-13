//! Rust port of weightless/setup.py: the setup wizard (`setup`) and the
//! non-interactive lane switch (`serve`).

pub mod cli;
pub mod pyrt;
pub mod setup;
pub mod tui;
pub mod urllib;

/// `weightless setup ...` / `weightless serve ...`: argv starts with the command
/// word ("setup" runs setup.py with the rest, "serve" runs `setup.py serve ...`).
/// Returns the process exit code.
pub fn main(argv: &[String]) -> i32 {
    let args: Vec<String> = match argv.first().map(String::as_str) {
        Some("setup") => argv[1..].to_vec(),
        Some("serve") => argv.to_vec(),
        _ => argv.to_vec(),
    };
    // KeyboardInterrupt: restore the terminal, "Cancelled.", exit 130.
    let _ = ctrlc::set_handler(|| {
        if tui::ACTIVE.load(std::sync::atomic::Ordering::SeqCst) {
            tui::restore_terminal();
        }
        pyrt::flush_out();
        pyrt::eprint("\nCancelled.");
        std::process::exit(130);
    });
    let r = setup::main(&args);
    let code = match r {
        Ok(rc) => setup::exit_code(rc),
        Err(pyrt::PyExc::Exit(c)) => c,
        Err(e) => {
            pyrt::flush_out();
            let tb = e.traceback();
            let tb = if tb.starts_with("Traceback (most recent call last):\n  File") {
                // the module frame of `sys.exit(main())`
                tb.replacen(
                    "Traceback (most recent call last):\n",
                    &format!(
                        "Traceback (most recent call last):\n  File \"{}\", line 2803, in <module>\n    sys.exit(main())\n             ~~~~^^\n",
                        pyrt::join(&setup::g().here, "setup.py")
                    ),
                    1,
                )
            } else {
                tb
            };
            use std::io::Write;
            let _ = std::io::stderr().write_all(tb.as_bytes());
            1
        }
    };
    pyrt::flush_out();
    code
}
