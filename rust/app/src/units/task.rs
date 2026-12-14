//! Glue from the front door to the ported units. The root command is weightless.py's
//! dispatcher (`task_rs::port::front`); it runs every other command in process.
//!
//! Arguments travel as Python strs (`pycompat::pystr`: an undecodable byte is the
//! surrogate U+DC80..U+DCFF), so no byte of a non-UTF-8 argument is lost.

use std::ffi::OsString;
use std::process::ExitCode;

use clap::ArgMatches;

fn os(s: &str) -> OsString {
    pycompat::pystr::to_os(s).unwrap_or_else(|_| s.into())
}

/// The arguments as the units that take UTF-8 text have always seen them.
fn lossy(argv: &[String]) -> Vec<String> {
    argv.iter()
        .map(|a| os(a).to_string_lossy().into_owned())
        .collect()
}

fn command(cmd: &str, rest: &[String]) -> Option<i32> {
    let mut argv = vec![cmd.to_string()];
    argv.extend_from_slice(rest);
    Some(match cmd {
        "setup" | "serve" => setup_rs::main(&lossy(&argv)),
        "dash" => dash_rs::port::cli::main(&lossy(&argv)),
        "task" => task_rs::port::cli::main_os(&argv.iter().map(|a| os(a)).collect::<Vec<_>>()),
        "lane" => lane_rs::port::cli::main(&lossy(&argv)),
        "validate" | "inspect" | "export" | "audit" | "bake" => {
            captain_vector_rs::port::cli::main(&lossy(&argv))
        }
        _ => return None,
    })
}

pub fn run(_command: &str, matches: &ArgMatches) -> ExitCode {
    let args: Vec<String> = matches
        .get_many::<OsString>("args")
        .into_iter()
        .flatten()
        .map(|a| pycompat::pystr::from_os(a))
        .collect();
    let code = task_rs::port::front::main(&args, &command);
    ExitCode::from(u8::try_from(code & 0xff).unwrap_or(1))
}
