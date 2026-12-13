//! TuiIO, splash_tui, _tui_main and curses.wrapper, drawn with the system
//! ncurses (the same library Python's curses module drives), call for call.

use std::sync::atomic::{AtomicBool, Ordering};

use ncurses as nc;

use crate::pyrt::{self, PyResult, clen};
use crate::setup::{self, Io, LOGO, LOGO_RAMP};

/// True while curses owns the terminal (the Ctrl-C handler restores it).
pub static ACTIVE: AtomicBool = AtomicBool::new(false);

pub struct TuiIO {
    pub s: nc::WINDOW,
    pub row: i32,
    pub color: bool,
    pub grad: Vec<nc::attr_t>,
    pub logo_pos: Option<(i32, i32)>,
    tick: usize,
    grad_cycle: Option<Vec<nc::attr_t>>,
    begin_row: i32,
}

/// `curses.init_pair`: Python rejects a color number past COLORS-1 with
/// ValueError before ncurses sees it (on a terminal with fewer than 100 colors
/// TuiIO() raises it, as the original does).
fn init_pair(pair: i16, fg: i16, bg: i16) -> PyResult<i32> {
    let colors = nc::COLORS();
    for c in [fg, bg] {
        if i32::from(c) > colors - 1 {
            return Err(pyrt::PyExc::value_error(format!(
                "Color number is greater than COLORS-1 ({}).",
                colors - 1
            )));
        }
    }
    Ok(nc::init_pair(pair, fg, bg))
}

fn maxyx(w: nc::WINDOW) -> (i32, i32) {
    let (mut y, mut x) = (0, 0);
    nc::getmaxyx(w, &mut y, &mut x);
    (y, x)
}

/// What `get_wch()` returns: a character or a key code.
enum Wch {
    Char(char),
    Key(i32),
}

impl TuiIO {
    pub fn new(stdscr: nc::WINDOW) -> PyResult<Self> {
        nc::scrollok(stdscr, true);
        let mut io = TuiIO {
            s: stdscr,
            row: 0,
            color: false,
            grad: Vec::new(),
            logo_pos: None,
            tick: 0,
            grad_cycle: None,
            begin_row: 0,
        };
        if nc::has_colors() {
            nc::start_color();
            nc::use_default_colors();
            let brand: [i16; 4] = [45, 80, nc::COLOR_RED, nc::COLOR_YELLOW];
            for (i, fg) in brand.iter().enumerate() {
                init_pair(i as i16 + 1, *fg, -1)?;
            }
            if init_pair(5, nc::COLOR_WHITE, 99)? == nc::ERR {
                nc::init_pair(5, nc::COLOR_WHITE, nc::COLOR_MAGENTA);
            }
            io.color = true;
            if nc::COLORS() >= 256 {
                let mut seen: Vec<i16> = Vec::new();
                for fg in LOGO_RAMP {
                    if !seen.contains(&fg) {
                        init_pair(20 + seen.len() as i16, fg, -1)?;
                        seen.push(fg);
                    }
                }
                io.grad = LOGO_RAMP
                    .iter()
                    .map(|fg| {
                        nc::COLOR_PAIR(20 + seen.iter().position(|s| s == fg).unwrap_or(0) as i16)
                    })
                    .collect();
            } else {
                let n = clen(LOGO[0]);
                let basic: Vec<i16> = std::iter::repeat_n(nc::COLOR_MAGENTA, n / 2)
                    .chain(std::iter::repeat_n(nc::COLOR_CYAN, n - n / 2))
                    .collect();
                init_pair(20, nc::COLOR_MAGENTA, -1)?;
                init_pair(21, nc::COLOR_CYAN, -1)?;
                io.grad = basic
                    .iter()
                    .map(|fg| nc::COLOR_PAIR(if *fg == nc::COLOR_MAGENTA { 20 } else { 21 }))
                    .collect();
            }
        }
        Ok(io)
    }

    fn attr(&self, kind: &str) -> nc::attr_t {
        if !self.color {
            return if kind == "head" {
                nc::A_BOLD()
            } else {
                nc::A_NORMAL()
            };
        }
        match kind {
            "head" => nc::COLOR_PAIR(1) | nc::A_BOLD(),
            "ok" => nc::COLOR_PAIR(2),
            "err" => nc::COLOR_PAIR(3),
            "warn" => nc::COLOR_PAIR(4),
            "sel" => nc::COLOR_PAIR(5),
            "dim" => nc::A_DIM(),
            _ => nc::A_NORMAL(),
        }
    }

    fn next(&mut self, n: i32) -> i32 {
        let max_y = maxyx(self.s).0;
        if self.row + n > max_y - 1 {
            let k = self.row + n - (max_y - 1);
            nc::wscrl(self.s, k);
            self.row -= k;
            self.logo_pos = None;
        }
        self.row += n;
        self.row - n
    }

    /// Bounds-safe write: clamp to the window, never fail.
    fn w(&self, row: i32, col: i32, s: &str, attr: nc::attr_t) {
        let (max_y, max_x) = maxyx(self.s);
        if row < 0 || row >= max_y || col < 0 || col >= max_x {
            return;
        }
        let s = pyrt::cprefix(s, (max_x - col) as usize);
        if s.is_empty() {
            return;
        }
        nc::wattrset(self.s, attr);
        nc::mvwaddstr(self.s, row, col, s);
        nc::wattrset(self.s, nc::A_NORMAL());
    }

    pub fn put(&self, row: i32, col: i32, msg: &str, kind: Option<&str>) {
        self.w(
            row,
            col,
            msg,
            kind.map(|k| self.attr(k)).unwrap_or(nc::A_NORMAL()),
        );
        nc::wrefresh(self.s);
    }

    pub fn repaint(&self) {
        nc::clearok(self.s, true);
        nc::wrefresh(self.s);
    }

    fn get_wch(&self) -> Wch {
        loop {
            match nc::wget_wch(self.s) {
                Some(nc::WchResult::Char(c)) => {
                    if let Some(ch) = char::from_u32(c) {
                        return Wch::Char(ch);
                    }
                }
                Some(nc::WchResult::KeyCode(k)) => return Wch::Key(k),
                None => continue,
            }
        }
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "mirrors TuiIO._draw_box(row, col, width, title, lines, border, title_kind)"
    )]
    fn draw_box(
        &self,
        row: i32,
        col: i32,
        width: i32,
        title: &str,
        lines: &[String],
        border: &str,
        title_kind: &str,
    ) {
        let battr = self.attr(border);
        let inner = "─".repeat((width - 2).max(0) as usize);
        self.w(row, col, &format!("╭{inner}╮"), battr);
        for i in 1..=lines.len() as i32 {
            self.w(row + i, col, "│", battr);
            self.w(row + i, col + width - 1, "│", battr);
        }
        self.w(
            row + lines.len() as i32 + 1,
            col,
            &format!("╰{inner}╯"),
            battr,
        );
        self.w(row, col + 2, &format!(" {title} "), self.attr(title_kind));
        for (i, l) in lines.iter().enumerate() {
            self.w(
                row + 1 + i as i32,
                col + 2,
                pyrt::cprefix(l, (width - 4).max(0) as usize),
                nc::A_NORMAL(),
            );
        }
        nc::wrefresh(self.s);
    }

    pub fn tui_box(&mut self, title: &str, lines: &[String], border: &str, title_kind: &str) {
        let max_x = maxyx(self.s).1;
        let widest = lines
            .iter()
            .map(|l| clen(l))
            .max()
            .unwrap_or(0)
            .max(clen(title) + 2) as i32;
        let width = (widest + 4).min(max_x - 4);
        let row = self.next(lines.len() as i32 + 2);
        self.draw_box(row, 2, width, title, lines, border, title_kind);
    }

    pub fn animate_logo(&mut self) {
        let Some((row0, col0)) = self.logo_pos else {
            return;
        };
        if self.grad.is_empty() {
            return;
        }
        self.tick += 1;
        let pal = self.grad_cycle.get_or_insert_with(|| {
            let mut c = self.grad.clone();
            let n = self.grad.len();
            c.extend(self.grad[1..n - 1].iter().rev());
            c
        });
        let pal = pal.clone();
        let m = pal.len();
        for (i, art) in LOGO.iter().enumerate() {
            for (j, ch) in art.chars().enumerate() {
                if ch != ' ' {
                    self.w(
                        row0 + i as i32,
                        col0 + j as i32,
                        &ch.to_string(),
                        pal[(j + self.tick) % m],
                    );
                }
            }
        }
        nc::wrefresh(self.s);
    }

    pub fn endwin(&mut self) {
        nc::endwin();
        ACTIVE.store(false, Ordering::SeqCst);
    }
}

impl Io for TuiIO {
    fn info(&mut self, msg: &str) {
        let r = self.next(1);
        self.put(r, 0, msg, None);
    }
    fn header(&mut self, msg: &str) {
        let r = self.next(1);
        self.put(r, 0, msg, Some("head"));
    }
    fn ok(&mut self, msg: &str) {
        let r = self.next(1);
        self.put(r, 0, msg, Some("ok"));
    }
    fn warn(&mut self, msg: &str) {
        let r = self.next(1);
        self.put(r, 0, msg, Some("warn"));
    }
    fn err(&mut self, msg: &str) {
        let r = self.next(1);
        self.put(r, 0, msg, Some("err"));
    }
    fn begin(&mut self, msg: &str) {
        self.begin_row = self.next(1);
        self.w(self.begin_row, 0, &format!("  {msg}"), nc::A_NORMAL());
        nc::wrefresh(self.s);
    }
    fn end(&mut self, msg: &str, kind: &str) {
        let max_x = maxyx(self.s).1;
        self.w(
            self.begin_row,
            0,
            &" ".repeat((max_x - 1).max(0) as usize),
            nc::A_NORMAL(),
        );
        self.w(self.begin_row, 0, &format!("  {msg}"), self.attr(kind));
        nc::wrefresh(self.s);
    }
    fn text(&mut self, prompt: &str, default: &str) -> PyResult<String> {
        let r = self.next(1);
        let mut buf = default.to_string();
        let mut fresh = true;
        loop {
            let max_x = maxyx(self.s).1;
            self.w(
                r,
                0,
                &" ".repeat((max_x - 1).max(0) as usize),
                nc::A_NORMAL(),
            );
            self.w(r, 0, prompt, self.attr("head"));
            let room = max_x - clen(prompt) as i32 - 2;
            let shown = if room > 0 {
                pyrt::csuffix(&buf, room as usize).to_string()
            } else {
                String::new()
            };
            self.w(r, clen(prompt) as i32, &shown, nc::A_NORMAL());
            nc::wrefresh(self.s);
            match self.get_wch() {
                Wch::Char('\n' | '\r') => {
                    let s = pyrt::strip(&buf);
                    return Ok(if s.is_empty() {
                        default.to_string()
                    } else {
                        s.to_string()
                    });
                }
                Wch::Char('\x1b') => return Ok(default.to_string()),
                Wch::Char('\x7f' | '\x08') | Wch::Key(nc::KEY_BACKSPACE) => {
                    if fresh {
                        buf.clear();
                    } else {
                        buf.pop();
                    }
                    fresh = false;
                }
                Wch::Char(c) if pycompat::is_printable(c) => {
                    if fresh {
                        buf.clear();
                    }
                    buf.push(c);
                    fresh = false;
                }
                _ => {}
            }
        }
    }
    fn confirm(&mut self, prompt: &str, default: bool) -> PyResult<bool> {
        let r = self.next(1);
        let hint = if default { "Y/n" } else { "y/N" };
        let enter = if default { "Enter = yes" } else { "Enter = no" };
        self.w(r, 0, &format!("{prompt} "), self.attr("head"));
        self.w(
            r,
            clen(prompt) as i32 + 1,
            &format!("[{hint} — {enter}] "),
            self.attr("dim"),
        );
        nc::wrefresh(self.s);
        Ok(match self.get_wch() {
            Wch::Char(c) if !pyrt::strip(&c.to_string()).is_empty() => {
                c.to_lowercase().next() == Some('y')
            }
            _ => default,
        })
    }
    fn menu(
        &mut self,
        title: &str,
        items: &[String],
        idle: bool,
        preselect: usize,
    ) -> PyResult<usize> {
        let r = self.next(items.len() as i32 + 1);
        self.w(r, 0, title, self.attr("head"));
        let mut sel = preselect;
        if idle {
            nc::wtimeout(self.s, 150);
        }
        let result = loop {
            for (i, label) in items.iter().enumerate() {
                let attr = if i == sel {
                    self.attr("sel")
                } else {
                    nc::A_NORMAL()
                };
                self.w(
                    r + 1 + i as i32,
                    2,
                    &format!("{}{label}", if i == sel { "› " } else { "  " }),
                    attr,
                );
            }
            nc::wrefresh(self.s);
            let mut ch = nc::wgetch(self.s);
            if ch == -1 {
                if idle {
                    self.animate_logo();
                }
                continue;
            }
            if ch == 27 {
                nc::nodelay(self.s, true);
                let c2 = nc::wgetch(self.s);
                let c3 = if c2 != -1 { nc::wgetch(self.s) } else { -1 };
                nc::nodelay(self.s, false);
                if c2 == '[' as i32 && (c3 == 'A' as i32 || c3 == 'B' as i32) {
                    ch = if c3 == 'A' as i32 {
                        nc::KEY_UP
                    } else {
                        nc::KEY_DOWN
                    };
                } else {
                    continue;
                }
            }
            let n = items.len();
            if ch == nc::KEY_UP || ch == 'k' as i32 {
                sel = (sel + n - 1) % n;
            } else if ch == nc::KEY_DOWN || ch == 'j' as i32 {
                sel = (sel + 1) % n;
            } else if ch == 10 || ch == 13 {
                break sel;
            }
        };
        if idle {
            nc::wtimeout(self.s, -1);
        }
        Ok(result)
    }
    fn color(&self) -> bool {
        self.color
    }
    fn c(&self, _kind: &str, msg: &str) -> String {
        msg.to_string()
    }
    fn as_tui(&mut self) -> Option<&mut TuiIO> {
        Some(self)
    }
}

pub fn splash_tui(io: &mut TuiIO) -> PyResult<()> {
    let (_rows, cols) = maxyx(io.s);
    let lines = setup::detect_state()?;
    let content_w = lines
        .iter()
        .map(|l| clen(l))
        .max()
        .unwrap_or(0)
        .max("local setup".len() + 2) as i32;
    let logo_col = 4;
    let mut bcol = logo_col + clen(LOGO[0]) as i32 + 4;
    let side_by_side = cols >= bcol + (content_w + 2).min(56) + 2;
    let bh = lines.len() as i32 + 2;
    let brow = if side_by_side {
        io.row + 0.max((LOGO.len() as i32 - bh).div_euclid(2))
    } else {
        bcol = 0;
        io.row + LOGO.len() as i32 + 1
    };
    let bw = (content_w + 2).min(cols - bcol);
    io.draw_box(brow, bcol, bw, "local setup", &lines, "dim", "head");
    io.logo_pos = Some((io.row, logo_col));
    for (i, art) in LOGO.iter().enumerate() {
        for (j, ch) in art.chars().enumerate() {
            if ch == ' ' {
                continue;
            }
            let attr = if io.grad.is_empty() {
                nc::A_NORMAL()
            } else {
                io.grad[j]
            };
            nc::wattrset(io.s, attr);
            nc::mvwaddstr(
                io.s,
                io.row + i as i32,
                logo_col + j as i32,
                &ch.to_string(),
            );
            nc::wattrset(io.s, nc::A_NORMAL());
        }
    }
    nc::wrefresh(io.s);
    io.row = (io.row + LOGO.len() as i32).max(brow + bh) + 1;
    Ok(())
}

fn _tui_main(stdscr: nc::WINDOW) -> PyResult<Option<i32>> {
    let mut io = TuiIO::new(stdscr)?;
    io.header("  weightless setup");
    io.put(1, 0, "  lean abliteration steering, served", Some("dim"));
    io.put(2, 0, "  by Matt Suiche (@msuiche)", Some("dim"));
    io.row = 4;
    splash_tui(&mut io)?;
    let rc = setup::run(&mut io)?;
    if !nc::isendwin() {
        setup::completion(&mut io, rc);
        io.info("");
        io.info("press q or Esc to exit");
        io.repaint();
        loop {
            let ch = nc::wgetch(stdscr);
            if ch == 'q' as i32 || ch == 'Q' as i32 || ch == 27 {
                break;
            }
        }
    }
    Ok(rc)
}

pub enum TuiFail {
    Py(pyrt::PyExc),
    Curses(String),
}

/// Is there a terminfo entry for $TERM (what setupterm checks before initscr)?
fn terminal_known() -> bool {
    let Some(term) = pyrt::env("TERM").filter(|t| !t.is_empty() && !t.contains('/')) else {
        return false;
    };
    let first = term.chars().next().unwrap_or('x');
    let hex = format!("{:02x}", first as u32);
    let mut dirs: Vec<String> = Vec::new();
    if let Some(t) = pyrt::env("TERMINFO") {
        dirs.push(t);
    }
    dirs.push(pyrt::expanduser("~/.terminfo"));
    if let Some(list) = pyrt::env("TERMINFO_DIRS") {
        dirs.extend(list.split(':').map(|d| {
            if d.is_empty() {
                "/usr/share/terminfo".to_string()
            } else {
                d.to_string()
            }
        }));
    }
    dirs.extend(
        [
            "/etc/terminfo",
            "/lib/terminfo",
            "/usr/share/terminfo",
            "/usr/lib/terminfo",
        ]
        .map(String::from),
    );
    dirs.iter().any(|d| {
        pyrt::exists(&format!("{d}/{first}/{term}")) || pyrt::exists(&format!("{d}/{hex}/{term}"))
    })
}

/// What curses.wrapper's `finally` does.
pub fn restore_terminal() {
    nc::echo();
    nc::nocbreak();
    nc::endwin();
    ACTIVE.store(false, Ordering::SeqCst);
}

/// `curses.wrapper(start)`
pub fn wrapper(started: &mut bool) -> Result<Option<i32>, TuiFail> {
    if !terminal_known() {
        return Err(TuiFail::Curses("setupterm: could not find terminal".into()));
    }
    pyrt::flush_out();
    nc::setlocale(nc::LcCategory::ctype, "");
    let stdscr = nc::initscr();
    ACTIVE.store(true, Ordering::SeqCst);
    nc::noecho();
    nc::cbreak();
    nc::keypad(stdscr, true);
    *started = true;
    let r = _tui_main(stdscr);
    if ACTIVE.load(Ordering::SeqCst) || !nc::isendwin() {
        nc::keypad(stdscr, false);
        nc::echo();
        nc::nocbreak();
        nc::endwin();
        ACTIVE.store(false, Ordering::SeqCst);
    }
    r.map_err(TuiFail::Py)
}
