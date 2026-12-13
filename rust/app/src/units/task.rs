//! Glue from the front door to the ported units. The root command is weightless.py's
//! dispatcher (`task_rs::port::front`); it runs every other command in process.

use std::ffi::OsString;
use std::process::ExitCode;

use clap::ArgMatches;

fn command(cmd: &str, rest: &[String]) -> Option<i32> {
    let mut argv = vec![cmd.to_string()];
    argv.extend_from_slice(rest);
    Some(match cmd {
        "setup" | "serve" => setup_rs::main(&argv),
        "dash" => dash_rs::port::cli::main(&argv),
        "task" => task_rs::port::cli::main(&argv),
        "lane" => lane_rs::port::cli::main(&argv),
        "validate" | "inspect" | "export" | "audit" | "bake" => {
            captain_vector_rs::port::cli::main(&argv)
        }
        _ => return None,
    })
}

pub fn run(_command: &str, matches: &ArgMatches) -> ExitCode {
    let args: Vec<String> = matches
        .get_many::<OsString>("args")
        .into_iter()
        .flatten()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let code = task_rs::port::front::main(&args, &command);
    ExitCode::from(u8::try_from(code & 0xff).unwrap_or(1))
}
