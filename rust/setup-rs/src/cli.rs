//! setup.py's argparse parser (`main()`), built with pycompat::argparse.

use pycompat::argparse::{Arg, ArgumentParser, Nargs};

use crate::pyrt::{PyExc, PyResult};

pub struct Parsed {
    pub plain: bool,
    pub command: Option<String>,
    pub lane: Vec<String>,
    pub skip_assets: bool,
    pub skip_wait: bool,
}

fn parser() -> ArgumentParser {
    let mut parser = ArgumentParser::new("setup.py")
        .description("Interactive weightless setup and lane deployment.")
        .allow_abbrev(false);
    parser.add(
        Arg::option(&["--plain"])
            .store_true()
            .help("use text prompts instead of the TUI"),
    );
    let commands = parser.add_subparsers("command");
    let serve = commands.add_parser("serve", Some("switch to a saved lane"));
    serve.set_allow_abbrev(false);
    serve.add(
        Arg::positional("lane")
            .nargs(Nargs::ZeroOrMore)
            .help("lane index or name substring; omit to list lanes"),
    );
    serve.add(
        Arg::option(&["--skip-assets"])
            .store_true()
            .help("skip downloading deployment assets"),
    );
    serve.add(
        Arg::option(&["--skip-wait"])
            .store_true()
            .help("return without waiting for readiness"),
    );
    parser
}

/// `parser.parse_args(argv)`; help and usage errors are printed here and come
/// back as SystemExit.
pub fn parse(argv: &[String]) -> PyResult<Parsed> {
    match parser().parse_args(argv) {
        Ok(ns) => Ok(Parsed {
            plain: ns.get_bool("plain"),
            command: ns.get_str("command"),
            lane: ns.get_list("lane"),
            skip_assets: ns.get_bool("skip_assets"),
            skip_wait: ns.get_bool("skip_wait"),
        }),
        Err(exit) => Err(PyExc::Exit(exit.emit())),
    }
}

/// `parser.error(msg)`
pub fn error(msg: &str) -> PyExc {
    PyExc::Exit(parser().error(msg).emit())
}
