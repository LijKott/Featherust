//! The frames of lane.py's uncaught exceptions (see `pycompat::traceback`): lane.py's own
//! frames by line and expression, and the standard library frames (json, shlex,
//! subprocess, posixpath, os, codecs) the exceptions pass through, as CPython 3.14 shows
//! them.

use pycompat::traceback::{self as tb, Kind, Site};

pub use pycompat::traceback::Kind as K;

/// `weightless/scripts/lane.py` as its frames name it.
pub fn lane_py() -> String {
    pycompat::root()
        .join("scripts")
        .join("lane.py")
        .to_string_lossy()
        .into_owned()
}

/// The frame of lane.py's `func`, at `line`, failing at the expression `seg`.
pub fn at(line: usize, func: &str, seg: &str, kind: Kind) -> impl FnOnce(String) -> String + use<> {
    tb::frame(&lane_py(), func, Site::find(line, seg, kind))
}

/// The frame of lane.py's `func` for a multi-line instruction.
pub fn at_span(
    line: usize,
    col: usize,
    end_line: usize,
    end_col: usize,
    func: &str,
) -> impl FnOnce(String) -> String + use<> {
    tb::frame(
        &lane_py(),
        func,
        Site::span(line, col, end_line, end_col, Kind::Call),
    )
}

fn std(module: &str) -> String {
    format!("{}/{module}", tb::STDLIB)
}

fn stdf(e: String, module: &str, func: &str, site: Site) -> String {
    tb::at(e, &std(module), func, site)
}

/// A frame of a frozen module (no source is shown).
pub fn frozen(e: String, module: &str, func: &str, line: usize) -> String {
    tb::at(
        e,
        &format!("<frozen {module}>"),
        func,
        Site::line_only(line),
    )
}

/// The frames inside `json.load(fp)` for an error of `json.loads` (`"Class: msg"`).
pub fn json_loads_frames(e: String) -> String {
    let msg = tb::message(&e).to_string();
    let body = msg.split_once(": ").map_or("", |(_, b)| b);
    let mut e = e;
    if msg.starts_with("json.decoder.JSONDecodeError: Unexpected UTF-8 BOM") {
        e = stdf(
            e,
            "json/__init__.py",
            "loads",
            Site::span(341, 12, 342, 39, Kind::Plain),
        );
    } else {
        if msg.starts_with("json.decoder.JSONDecodeError: Extra data") {
            e = stdf(
                e,
                "json/decoder.py",
                "decode",
                Site::find(
                    348,
                    "raise JSONDecodeError(\"Extra data\", s, end)",
                    Kind::Plain,
                ),
            );
        } else {
            e = if body.starts_with("Expecting value") && msg.starts_with("json.decoder") {
                stdf(
                    e,
                    "json/decoder.py",
                    "raw_decode",
                    Site::find(
                        363,
                        "raise JSONDecodeError(\"Expecting value\", s, err.value) from None",
                        Kind::Plain,
                    ),
                )
            } else {
                stdf(
                    e,
                    "json/decoder.py",
                    "raw_decode",
                    Site::find(361, "self.scan_once(s, idx)", Kind::Call),
                )
            };
            e = stdf(
                e,
                "json/decoder.py",
                "decode",
                Site::find(345, "self.raw_decode(s, idx=_w(s, 0).end())", Kind::Call),
            );
        }
        e = stdf(
            e,
            "json/__init__.py",
            "loads",
            Site::find(352, "_default_decoder.decode(s)", Kind::Call),
        );
    }
    stdf(
        e,
        "json/__init__.py",
        "load",
        Site::span(298, 11, 301, 81, Kind::Call),
    )
}

/// The frames of `fp.read()` inside `json.load` failing to decode the file.
pub fn json_read_frames(e: String) -> String {
    let e = frozen(e, "codecs", "decode", 325);
    stdf(
        e,
        "json/__init__.py",
        "load",
        Site::find(298, "fp.read()", Kind::Call),
    )
}

/// `shlex.join` over a non-iterable.
pub fn shlex_not_iterable(e: String) -> String {
    stdf(
        e,
        "shlex.py",
        "join",
        Site::find(317, "split_command", Kind::Plain),
    )
}

/// `shlex.quote` of a truthy non-str.
pub fn shlex_quote_frames(e: String) -> String {
    let e = stdf(
        e,
        "shlex.py",
        "quote",
        Site::find(
            326,
            "raise TypeError(f\"expected string object, got {type(s).__name__!r}\")",
            Kind::Plain,
        ),
    );
    let e = stdf(
        e,
        "shlex.py",
        "<genexpr>",
        Site::find(317, "quote(arg)", Kind::Call),
    );
    stdf(
        e,
        "shlex.py",
        "join",
        Site::find(
            317,
            "' '.join(quote(arg) for arg in split_command)",
            Kind::Call,
        ),
    )
}

/// `os.path.join` with a non-str argument.
pub fn join_frames(e: String) -> String {
    let e = frozen(e, "genericpath", "_check_arg_types", 188);
    frozen(e, "posixpath", "join", 90)
}

/// `os.path.expanduser` of a non-path.
pub fn expanduser_frames(e: String) -> String {
    frozen(e, "posixpath", "expanduser", 232)
}

/// Where in `subprocess.Popen._execute_child` an error is raised.
pub enum ChildSite {
    /// `os.path.dirname(executable)` with a non-str `args[0]`.
    Dirname,
    /// `os.fsencode(k)` of an environment key.
    EnvKey,
    /// `raise ValueError("illegal environment variable name")`.
    EnvEquals,
    /// `os.fsencode(v)` of an environment value.
    EnvValue,
    /// `_fork_exec(...)` refusing an argument.
    ForkExec,
    /// The exec failure reported by the child.
    Child,
}

/// The frames of `subprocess.run(...)` failing in `Popen()`.
pub fn popen_frames(e: String, site: ChildSite) -> String {
    let e = match site {
        ChildSite::Dirname => {
            let e = frozen(e, "posixpath", "dirname", 178);
            stdf(
                e,
                "subprocess.py",
                "_execute_child",
                Site::find(1861, "os.path.dirname(executable)", Kind::Call),
            )
        }
        ChildSite::EnvKey => {
            let e = frozen(e, "os", "fsencode", 857);
            stdf(
                e,
                "subprocess.py",
                "_execute_child",
                Site::find(1904, "os.fsencode(k)", Kind::Call),
            )
        }
        ChildSite::EnvEquals => stdf(
            e,
            "subprocess.py",
            "_execute_child",
            Site::find(
                1906,
                "raise ValueError(\"illegal environment variable name\")",
                Kind::Plain,
            ),
        ),
        ChildSite::EnvValue => {
            let e = frozen(e, "os", "fsencode", 857);
            stdf(
                e,
                "subprocess.py",
                "_execute_child",
                Site::find(1907, "os.fsencode(v)", Kind::Call),
            )
        }
        ChildSite::ForkExec => stdf(
            e,
            "subprocess.py",
            "_execute_child",
            Site::span(1920, 31, 1929, 39, Kind::Call),
        ),
        ChildSite::Child => stdf(
            e,
            "subprocess.py",
            "_execute_child",
            Site::find(
                1990,
                "raise child_exception_type(errno_num, err_msg, err_filename)",
                Kind::Plain,
            ),
        ),
    };
    let e = stdf(
        e,
        "subprocess.py",
        "__init__",
        Site::span(1039, 12, 1047, 65, Kind::Call),
    );
    stdf(
        e,
        "subprocess.py",
        "run",
        Site::find(555, "Popen(*popenargs, **kwargs)", Kind::Call),
    )
}

/// The frames of `subprocess.run(..., text=True)` failing to decode the child's stdout
/// (or stderr).
pub fn decode_frames(e: String, stderr: bool) -> String {
    let e = stdf(
        e,
        "subprocess.py",
        "_translate_newlines",
        Site::find(1099, "data.decode(encoding, errors)", Kind::Call),
    );
    let line = if stderr { 2198 } else { 2194 };
    let e = stdf(
        e,
        "subprocess.py",
        "_communicate",
        Site::span(line, 29, line + 2, 73, Kind::Call),
    );
    let e = stdf(
        e,
        "subprocess.py",
        "communicate",
        Site::find(
            1221,
            "self._communicate(input, endtime, timeout)",
            Kind::Call,
        ),
    );
    stdf(
        e,
        "subprocess.py",
        "run",
        Site::find(
            557,
            "process.communicate(input, timeout=timeout)",
            Kind::Call,
        ),
    )
}

/// Whether the error carries frames already (raised below the caller's own expression).
pub fn has_frames(e: &str) -> bool {
    !tb::frames(e).is_empty()
}
