//! `weightless dash`: the whole of dash.py's `main` — argument parsing, `Lane` and its
//! windows, the live view (`Screen`), `--once`, `--json`, `--bench` and baselines.

use std::collections::VecDeque;
use std::io::{IsTerminal, Read, Write};
use std::sync::Mutex;
use std::time::Instant;

use pycompat::argparse::{Arg, ArgumentParser, Type, TypeError, Value as AV};

use super::dash::*;
use super::obj::{P, R, py_div, py_eq};
use super::{http, obj};

// ---------------------------------------------------------------- windows ---

/// Sliding-window rate over a monotonic counter.
pub struct RateWindow {
    pub span: f64,
    pub samples: VecDeque<(f64, f64)>,
}

impl RateWindow {
    pub fn new(span: f64) -> Self {
        RateWindow {
            span,
            samples: VecDeque::new(),
        }
    }

    pub fn add(&mut self, t: f64, value: f64) {
        if let Some(&(_, last)) = self.samples.back()
            && value < last
        {
            self.samples.clear();
        }
        self.samples.push_back((t, value));
        self.prune(t);
    }

    fn prune(&mut self, t: f64) {
        while self.samples.len() > 2 && self.samples[0].0 < t - self.span {
            self.samples.pop_front();
        }
    }

    pub fn set_span(&mut self, span: f64) {
        self.span = span;
        if let Some(&(t, _)) = self.samples.back() {
            self.prune(t);
        }
    }

    pub fn delta(&self) -> f64 {
        if self.samples.len() < 2 {
            return 0.0;
        }
        let (first, last) = (self.samples[0].1, self.samples[self.samples.len() - 1].1);
        f64::max(0.0, last - first)
    }

    pub fn rate(&self) -> f64 {
        if self.samples.len() < 2 {
            return 0.0;
        }
        let (t0, v0) = self.samples[0];
        let (t1, v1) = self.samples[self.samples.len() - 1];
        if t1 <= t0 {
            return 0.0;
        }
        py_max0((v1 - v0) / (t1 - t0))
    }
}

/// Python `max(0.0, x)`: NaN loses to the first argument.
fn py_max0(x: f64) -> f64 {
    if x > 0.0 { x } else { 0.0 }
}

/// Windowed quantiles from cumulative histogram buckets.
pub struct HistWindow {
    pub span: f64,
    pub samples: VecDeque<(f64, Vec<(f64, f64)>)>,
}

fn bget(b: &[(f64, f64)], k: f64) -> f64 {
    b.iter().find(|(e, _)| *e == k).map_or(0.0, |(_, v)| *v)
}

impl HistWindow {
    pub fn new(span: f64) -> Self {
        HistWindow {
            span,
            samples: VecDeque::new(),
        }
    }

    pub fn add(&mut self, t: f64, bkts: Vec<(f64, f64)>) {
        let total = bget(&bkts, f64::INFINITY);
        if let Some((_, last)) = self.samples.back()
            && total < bget(last, f64::INFINITY)
        {
            self.samples.clear();
        }
        self.samples.push_back((t, bkts));
        while self.samples.len() > 2 && self.samples[0].0 < t - self.span {
            self.samples.pop_front();
        }
    }

    pub fn quantile(&self, q: f64) -> Option<f64> {
        if self.samples.len() < 2 {
            return None;
        }
        let b0 = &self.samples[0].1;
        let b1 = &self.samples[self.samples.len() - 1].1;
        let total = bget(b1, f64::INFINITY) - bget(b0, f64::INFINITY);
        if total.is_nan() || total <= 0.0 {
            return None;
        }
        let target = q * total;
        let (mut prev_le, mut prev_c) = (0.0, 0.0);
        let mut edges: Vec<(f64, f64)> = b1.clone();
        edges.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        for (le, v) in edges {
            let c = v - bget(b0, le);
            if c >= target {
                if le.is_infinite() {
                    return Some(prev_le);
                }
                let frac = if c > prev_c {
                    (target - prev_c) / (c - prev_c)
                } else {
                    0.0
                };
                return Some(prev_le + (le - prev_le) * frac);
            }
            prev_le = le;
            prev_c = c;
        }
        None
    }
}

// ------------------------------------------------------------------ state ---

pub struct Lane {
    pub span: f64,
    pub wins: Vec<(String, RateWindow)>,
    pub ttft: HistWindow,
    pub hist_pre: VecDeque<f64>,
    pub hist_dec: VecDeque<f64>,
    pub run_hist: VecDeque<(f64, f64)>,
    pub m: P,
    pub prev: Option<P>,
    pub prev_t: f64,
    pub first: Option<P>,
    pub first_t: f64,
    pub t0: Option<f64>,
    pub now: f64,
}

fn push_hist(q: &mut VecDeque<f64>, v: f64) {
    if q.len() == HIST as usize {
        q.pop_front();
    }
    q.push_back(v);
}

impl Lane {
    pub fn new(span: f64, long_span: f64) -> Self {
        let mut wins: Vec<(String, RateWindow)> = short_names()
            .into_iter()
            .map(|n| (n, RateWindow::new(span)))
            .collect();
        wins.extend(
            long_names()
                .into_iter()
                .map(|n| (n, RateWindow::new(long_span))),
        );
        Lane {
            span,
            wins,
            ttft: HistWindow::new(long_span),
            hist_pre: VecDeque::new(),
            hist_dec: VecDeque::new(),
            run_hist: VecDeque::new(),
            m: P::Dict(vec![]),
            prev: None,
            prev_t: 0.0,
            first: None,
            first_t: 0.0,
            t0: None,
            now: 0.0,
        }
    }

    fn win(&self, name: &str) -> &RateWindow {
        // INFALLIBLE: every name asked for is one of SHORT/LONG, created in `new`.
        let i = self.wins.iter().position(|(n, _)| n == name).unwrap_or(0);
        &self.wins[i].1
    }

    pub fn set_span(&mut self, span: f64) {
        self.span = span;
        let short = short_names();
        for (name, w) in &mut self.wins {
            if short.contains(name) {
                w.set_span(span);
            }
        }
    }

    pub fn reset_session(&mut self) {
        self.first = Some(self.m.clone());
        self.first_t = self.now;
        self.hist_pre.clear();
        self.hist_dec.clear();
    }

    pub fn observe(&mut self, m: P, now: f64) -> R<()> {
        if self.t0.is_none() {
            self.t0 = Some(now);
        }
        self.m = m.clone();
        self.now = now;
        let restart = match &self.first {
            None => true,
            Some(f) => {
                gf(&m, PROMPT_TOK)? + gf(&m, GEN_TOK)? < gf(f, PROMPT_TOK)? + gf(f, GEN_TOK)?
            }
        };
        if restart {
            self.reset_session();
        }
        for i in 0..self.wins.len() {
            let v = gf(&m, &self.wins[i].0)?;
            self.wins[i].1.add(now, v);
        }
        self.ttft.add(now, buckets_p(&m, TTFT)?);
        if let Some(prev) = &self.prev
            && now > self.prev_t
        {
            let dt = now - self.prev_t;
            let pre = py_max0((computed(&m)? - computed(prev)?) / dt);
            let dec = py_max0((gf(&m, GEN_TOK)? - gf(prev, GEN_TOK)?) / dt);
            push_hist(&mut self.hist_pre, pre);
            push_hist(&mut self.hist_dec, dec);
        }
        self.run_hist.push_back((now, gf(&m, RUNNING)?));
        while self.run_hist.len() > 2 && self.run_hist[0].0 < now - self.span {
            self.run_hist.pop_front();
        }
        self.prev = Some(m);
        self.prev_t = now;
        Ok(())
    }

    fn phase(&self, name: &str) -> Option<f64> {
        let sr = self.win(&format!("{name}_sum")).rate();
        let cr = self.win(&format!("{name}_count")).rate();
        if cr > 0.0 { Some(sr / cr) } else { None }
    }

    fn busy(&self) -> Option<f64> {
        if self.run_hist.len() < 2 {
            return None;
        }
        let items: Vec<(f64, f64)> = self.run_hist.iter().copied().collect();
        let tot = items[items.len() - 1].0 - items[0].0;
        // sum() over floats, compensated like CPython's
        let parts: Vec<P> = items
            .windows(2)
            .filter(|p| p[0].1 > 0.0)
            .map(|p| P::Float(p[1].0 - p[0].0))
            .collect();
        let on = match obj::py_sum(&parts) {
            Ok(v) => num_f(&v).unwrap_or(0.0),
            Err(_) => 0.0,
        };
        if tot > 0.0 { Some(on / tot) } else { None }
    }

    /// `snapshot()` as Python values, in the original's key order.
    pub fn snapshot(&self) -> R<P> {
        let m = &self.m;
        let w = |n: &str| self.win(n);
        let warm = w(GEN_TOK).samples.len() >= 2;
        let pre_total = w(PROMPT_TOK).rate();
        let (q_rate, h_rate) = (w(CACHE_Q).rate(), w(CACHE_H).rate());
        let cache = has_p(m, CACHE_Q)?;
        let pre = if cache {
            py_max0(q_rate - h_rate)
        } else {
            pre_total
        };
        let dec = w(GEN_TOK).rate();
        let itl_names: Vec<String> = ITL_NAMES.iter().map(|n| format!("{n}_sum")).collect();
        let itl_refs: Vec<&str> = itl_names.iter().map(String::as_str).collect();
        let itl_rate = w(pick(m, &itl_refs)?).rate();
        let (running, waiting) = (gf(m, RUNNING)?, gf(m, WAITING)?);
        let kv_name = pick(m, &KV_NAMES)?;
        let steps = w(ITER_CNT).rate();
        let (drafts_tok, acc_tok) = (w(DRAFT_TOK).rate(), w(ACC_TOK).rate());
        let drafts = w(DRAFTS).rate();
        let (d_tot, a_tot, n_tot) = (gf(m, DRAFT_TOK)?, gf(m, ACC_TOK)?, gf(m, DRAFTS)?);
        let mut by_pos: Vec<(i128, f64)> = Vec::new();
        for (labels, v) in series_p(m, PER_POS)? {
            let Some(pos) = label_s(&labels, "position") else {
                continue;
            };
            if pos.is_empty() || !pos.chars().all(|c| c.is_ascii_digit()) {
                continue;
            }
            let p = obj::parse_int(&pos).unwrap_or(0);
            let v = num_f(&v)?;
            match by_pos.iter_mut().find(|(k, _)| *k == p) {
                Some(slot) => slot.1 += v,
                None => by_pos.push((p, 0.0 + v)),
            }
        }
        by_pos.sort_by_key(|(k, _)| *k);
        let norm = if n_tot > 0.0 {
            n_tot
        } else {
            by_pos.first().map_or(0.0, |(_, v)| *v)
        };
        let mut done: Vec<(String, i128)> = Vec::new();
        for (labels, v) in series_p(m, SUCCESS)? {
            let Some(reason) = label_s(&labels, "finished_reason") else {
                continue;
            };
            if reason.is_empty() {
                continue;
            }
            let n = obj::float_to_int(num_f(&v)?)?;
            match done.iter_mut().find(|(k, _)| *k == reason) {
                Some(slot) => slot.1 += n,
                None => done.push((reason, n)),
            }
        }
        let mut kv_cap = P::None;
        if let Some((labels, _)) = series_p(m, CACHE_CFG)?.into_iter().next() {
            let part = |k: &str| -> Option<i128> {
                let text = label_s(&labels, k).filter(|s| !s.is_empty());
                let f = match text {
                    Some(t) => obj::parse_float(&t)?,
                    None => 0.0,
                };
                obj::float_to_int(f).ok()
            };
            kv_cap = match (part("num_gpu_blocks"), part("block_size")) {
                (Some(a), Some(b)) => {
                    let prod = a.saturating_mul(b);
                    if prod != 0 { P::Int(prod) } else { P::None }
                }
                _ => P::None,
            };
        }
        let elapsed = if self.first.is_some() {
            self.now - self.first_t
        } else {
            0.0
        };
        let first = self.first.clone().unwrap_or(P::Dict(vec![]));
        let (ttft_c, ttft_s) = (
            gf(m, &format!("{TTFT}_count"))?,
            gf(m, &format!("{TTFT}_sum"))?,
        );
        let preempt_life = gf(m, PREEMPT)?;
        let f = P::Float;
        let of = |x: Option<f64>| x.map_or(P::None, P::Float);
        let max_of = |q: &VecDeque<f64>| -> P {
            let mut it = q.iter();
            match it.next() {
                None => P::None,
                Some(&first) => P::Float(it.fold(first, |m, &x| if x > m { x } else { m })),
            }
        };
        let has_first = self.first.is_some();
        let cache_q_tot = gf(m, CACHE_Q)?;
        let dec_sum_rate = w(&format!("{DEC_T}_sum")).rate();
        let per_pos_pct: Vec<P> = if norm > 0.0 {
            by_pos
                .iter()
                .map(|(_, v)| P::Float(v / norm * 100.0))
                .collect()
        } else {
            vec![]
        };
        let watching = self.now - self.t0.filter(|t| *t != 0.0).unwrap_or(self.now);
        Ok(P::dict([
            ("watching_s", f(watching)),
            ("window_s", f(self.span)),
            ("warm", P::Bool(warm)),
            ("prefill", f(pre)),
            (
                "prefill_admitted",
                if cache { f(pre_total) } else { P::None },
            ),
            ("prefill_now", of(self.hist_pre.back().copied())),
            ("prefill_peak", max_of(&self.hist_pre)),
            (
                "cached_pct",
                if q_rate > 0.0 {
                    f(h_rate / q_rate * 100.0)
                } else {
                    P::None
                },
            ),
            (
                "cache_hit_life_pct",
                if cache_q_tot > 0.0 {
                    f(gf(m, CACHE_H)? / cache_q_tot * 100.0)
                } else {
                    P::None
                },
            ),
            ("decode", f(dec)),
            ("decode_now", of(self.hist_dec.back().copied())),
            ("decode_peak", max_of(&self.hist_dec)),
            (
                "stream_per_req",
                if itl_rate > 0.0 {
                    f(dec / itl_rate)
                } else {
                    P::None
                },
            ),
            (
                "decode_per_req",
                if running > 0.0 {
                    f(dec / running)
                } else {
                    P::None
                },
            ),
            (
                "avg_prefill",
                if elapsed > 1.0 {
                    f(py_max0(computed(m)? - computed(&first)?) / elapsed)
                } else {
                    P::None
                },
            ),
            (
                "avg_decode",
                if elapsed > 1.0 {
                    f(py_max0(gf(m, GEN_TOK)? - gf(&first, GEN_TOK)?) / elapsed)
                } else {
                    P::None
                },
            ),
            (
                "session_prompt",
                f(if has_first {
                    py_max0(gf(m, PROMPT_TOK)? - gf(&first, PROMPT_TOK)?)
                } else {
                    0.0
                }),
            ),
            (
                "session_gen",
                f(if has_first {
                    py_max0(gf(m, GEN_TOK)? - gf(&first, GEN_TOK)?)
                } else {
                    0.0
                }),
            ),
            ("running", P::Int(obj::float_to_int(running)?)),
            ("waiting", P::Int(obj::float_to_int(waiting)?)),
            (
                "kv_pct",
                if has_p(m, kv_name)? {
                    f(num_f(&gmean_p(m, kv_name, f(0.0))?)? * 100.0)
                } else {
                    P::None
                },
            ),
            ("kv_capacity_tok", kv_cap),
            ("busy", of(self.busy())),
            (
                "steps_per_s",
                if has_p(m, ITER_CNT)? {
                    f(steps)
                } else {
                    P::None
                },
            ),
            (
                "tok_per_step",
                if steps > 0.0 {
                    f(w(ITER_SUM).rate() / steps)
                } else {
                    P::None
                },
            ),
            (
                "preempt_total",
                if has_p(m, PREEMPT)? {
                    P::Int(obj::float_to_int(preempt_life)?)
                } else {
                    P::None
                },
            ),
            (
                "preempt_rate",
                if has_p(m, PREEMPT)? {
                    f(w(PREEMPT).rate())
                } else {
                    P::None
                },
            ),
            ("ttft_p50", of(self.ttft.quantile(0.5))),
            ("ttft_p90", of(self.ttft.quantile(0.9))),
            ("ttft_mean", of(self.phase(TTFT))),
            (
                "ttft_life",
                if ttft_c > 0.0 {
                    f(ttft_s / ttft_c)
                } else {
                    P::None
                },
            ),
            ("queue_s", of(self.phase(QUEUE_T))),
            ("prefill_s", of(self.phase(PREF_T))),
            ("decode_s", of(self.phase(DEC_T))),
            ("e2e_s", of(self.phase(E2E))),
            ("req_prompt_tok", of(self.phase(REQ_PROMPT))),
            ("req_gen_tok", of(self.phase(REQ_GEN))),
            ("spec", P::Bool(d_tot > 0.0)),
            (
                "accept_pct",
                if drafts_tok > 0.0 {
                    f(acc_tok / drafts_tok * 100.0)
                } else if d_tot > 0.0 {
                    f(a_tot / d_tot * 100.0)
                } else {
                    P::None
                },
            ),
            (
                "accept_len",
                if drafts > 0.0 {
                    f(1.0 + acc_tok / drafts)
                } else if n_tot > 0.0 {
                    f(1.0 + a_tot / n_tot)
                } else {
                    P::None
                },
            ),
            (
                "ms_per_step",
                if drafts > 0.0 && dec_sum_rate > 0.0 {
                    f(1000.0 * dec_sum_rate / drafts)
                } else {
                    P::None
                },
            ),
            ("draft_rate", f(drafts_tok)),
            ("accepted_rate", f(acc_tok)),
            ("per_pos_pct", P::List(per_pos_pct)),
            (
                "done",
                P::dict(done.into_iter().map(|(k, v)| (k, P::Int(v)))),
            ),
            ("prompt_total", f(gf(m, PROMPT_TOK)?)),
            ("gen_total", f(gf(m, GEN_TOK)?)),
        ]))
    }
}

/// `Lane._computed(m)`.
fn computed(m: &P) -> R<f64> {
    if has_p(m, CACHE_Q)? {
        Ok(py_max0(gf(m, CACHE_Q)? - gf(m, CACHE_H)?))
    } else {
        gf(m, PROMPT_TOK)
    }
}

// --------------------------------------------------------------- terminal ---

/// The terminal mode saved when the live view entered cbreak mode (restored on exit/^C).
static SAVED: Mutex<Option<rustix::termios::Termios>> = Mutex::new(None);
static IN_SCREEN: Mutex<bool> = Mutex::new(false);

fn out_write(text: &str) -> bool {
    let mut o = std::io::stdout().lock();
    o.write_all(text.as_bytes()).is_ok() && o.flush().is_ok()
}

fn restore_terminal() {
    if let Ok(mut saved) = SAVED.lock()
        && let Some(mode) = saved.take()
    {
        let _ = rustix::termios::tcsetattr(
            std::io::stdin(),
            rustix::termios::OptionalActions::Drain,
            &mode,
        );
    }
    if let Ok(mut on) = IN_SCREEN.lock()
        && *on
    {
        *on = false;
        out_write("\x1b[?1049l\x1b[?25h");
    }
}

struct Screen {
    enabled: bool,
    keys: bool,
}

impl Screen {
    fn enter(enabled: bool) -> Screen {
        let mut s = Screen {
            enabled,
            keys: false,
        };
        if !enabled {
            return s;
        }
        if let Ok(mut on) = IN_SCREEN.lock() {
            *on = true;
        }
        out_write("\x1b[?1049h\x1b[?25l\x1b[H\x1b[2J");
        let stdin = std::io::stdin();
        if stdin.is_terminal()
            && let Ok(mode) = rustix::termios::tcgetattr(&stdin)
        {
            let mut cb = mode.clone();
            cb.local_modes
                .remove(rustix::termios::LocalModes::ECHO | rustix::termios::LocalModes::ICANON);
            cb.special_codes[rustix::termios::SpecialCodeIndex::VMIN] = 1;
            cb.special_codes[rustix::termios::SpecialCodeIndex::VTIME] = 0;
            if rustix::termios::tcsetattr(&stdin, rustix::termios::OptionalActions::Flush, &cb)
                .is_ok()
            {
                if let Ok(mut saved) = SAVED.lock() {
                    *saved = Some(mode);
                }
                s.keys = true;
            }
        }
        s
    }

    fn draw(&self, text: &str) -> bool {
        if self.enabled {
            let body: Vec<String> = text.split('\n').map(|l| format!("{l}\x1b[K")).collect();
            out_write(&format!("\x1b[H{}\x1b[J", body.join("\n")))
        } else {
            out_write(&format!("{text}\n\n"))
        }
    }

    fn wait(&self, seconds: f64) -> R<Option<char>> {
        if !self.keys {
            sleep_s(seconds.max(0.0))?;
            return Ok(None);
        }
        let deadline = std::time::Duration::try_from_secs_f64(seconds.max(0.0))
            .ok()
            .and_then(|d| Instant::now().checked_add(d))
            .ok_or_else(|| "OverflowError: timeout is too large".to_string())?;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(None);
            }
            let stdin = std::io::stdin();
            let mut fds = [rustix::event::PollFd::new(
                &stdin,
                rustix::event::PollFlags::IN,
            )];
            let ts = rustix::time::Timespec {
                tv_sec: left.as_secs() as i64,
                tv_nsec: i64::from(left.subsec_nanos()),
            };
            match rustix::event::poll(&mut fds, Some(&ts)) {
                Ok(n) if n > 0 => {
                    let mut buf = [0u8; 1];
                    return Ok(match std::io::stdin().lock().read(&mut buf) {
                        Ok(1) => Some(buf[0] as char),
                        _ => Some('\0'),
                    });
                }
                Ok(_) => {}
                Err(_) => return Ok(None),
            }
        }
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        if self.enabled {
            restore_terminal();
        }
    }
}

/// `time.sleep(seconds)`: `OverflowError` past what CPython's nanosecond clock can hold.
fn sleep_s(seconds: f64) -> R<()> {
    if (seconds * 1e9).ceil() >= i64::MAX as f64 {
        return Err("OverflowError: timestamp out of range for C PyTime_t".into());
    }
    if seconds > 0.0 {
        std::thread::sleep(std::time::Duration::from_secs_f64(seconds));
    }
    Ok(())
}

/// The traceback Python prints when the live view's `time.sleep` overflows.
fn sleep_overflow_traceback() -> String {
    let path = pycompat::root().join("scripts").join("dash.py");
    let p = path.to_string_lossy();
    format!(
        "Traceback (most recent call last):\n  File \"{p}\", line 1222, in <module>\n    sys.exit(main())\n             ~~~~^^\n  File \"{p}\", line 1208, in main\n    key = screen.wait(args.interval - (time.monotonic() - now))\n  File \"{p}\", line 1049, in wait\n    time.sleep(max(0.0, seconds))\n    ~~~~~~~~~~^^^^^^^^^^^^^^^^^^^\nOverflowError: timestamp out of range for C PyTime_t"
    )
}

// ------------------------------------------------------------------- main ---

/// `str(e)` of an error string `"Class: message"`.
pub fn exc_str(e: &str) -> &str {
    e.split_once(": ").map_or(e, |(_, m)| m)
}

/// `repr(e)` of an error string `"Class: message"`.
pub fn exc_repr(e: &str) -> String {
    let (class, msg) = e.split_once(": ").unwrap_or((e, ""));
    let short = class.rsplit('.').next().unwrap_or(class);
    match short {
        "KeyError" => format!("KeyError({msg})"),
        "HTTPError" => {
            let rest = msg.strip_prefix("HTTP Error ").unwrap_or(msg);
            let (code, reason) = rest.split_once(": ").unwrap_or((rest, ""));
            format!("<HTTPError {code}: {}>", pycompat::str_repr(reason))
        }
        "URLError" => {
            let reason = msg
                .strip_prefix("<urlopen error ")
                .and_then(|r| r.strip_suffix('>'))
                .unwrap_or(msg);
            let inner = if let Some(rest) = reason.strip_prefix("[Errno ") {
                let (code, text) = rest.split_once("] ").unwrap_or((rest, ""));
                let cls = match code.parse::<i32>() {
                    _ if pycompat::oserr::gai_code(text).is_some() => "gaierror",
                    Ok(n) => pycompat::oserr::exception_class(n),
                    Err(_) => "OSError",
                };
                format!("{cls}({code}, {})", pycompat::str_repr(text))
            } else if reason == "timed out" {
                "TimeoutError('timed out')".to_string()
            } else if reason.starts_with("Tunnel connection failed") {
                format!("OSError({})", pycompat::str_repr(reason))
            } else {
                pycompat::str_repr(reason)
            };
            format!("URLError({inner})")
        }
        _ => format!("{short}({})", pycompat::str_repr(msg)),
    }
}

fn seconds_type() -> Type {
    Type::custom("positive_seconds", |s| {
        positive_seconds_p(&P::s(s)).map(AV::Float).map_err(|_| {
            TypeError::ArgumentType("must be a positive, finite number of seconds".into())
        })
    })
}

fn parser() -> ArgumentParser {
    let mut ap = ArgumentParser::new("dash.py")
        .description("Live terminal view of a vLLM lane.")
        .allow_abbrev(false);
    ap.add(
        Arg::positional("url")
            .nargs(pycompat::argparse::Nargs::Optional)
            .typ(Type::custom("metrics_base", |s| {
                metrics_base_s(s)
                    .map(AV::Str)
                    .map_err(|e| TypeError::ArgumentType(exc_str(&e).to_string()))
            }))
            .default_str("http://spark-4687.local:8888")
            .help("lane base URL (default: %(default)s — the rig's serving lane)"),
    );
    ap.add(
        Arg::option(&["--once"])
            .store_true()
            .help("print one snapshot and exit (two samples --interval apart, so rates are real)"),
    );
    ap.add(
        Arg::option(&["--json"])
            .store_true()
            .help("with --once: print the snapshot as JSON"),
    );
    ap.add(
        Arg::option(&["--interval"])
            .typ(seconds_type())
            .default_float(5.0)
            .help("refresh seconds (default: %(default)s)"),
    );
    ap.add(
        Arg::option(&["--window"])
            .typ(seconds_type())
            .default_float(WINDOW)
            .help("seconds behind every headline rate (default: %(default)s)"),
    );
    ap.add(
        Arg::option(&["--timeout"])
            .typ(seconds_type())
            .default_float(5.0)
            .help("request timeout seconds (default: %(default)s)"),
    );
    ap.add(
        Arg::option(&["--no-color"])
            .store_true()
            .help("plain output (auto when piped or NO_COLOR is set)"),
    );
    ap.add(Arg::option(&["--bench"]).store_true().help(
        "active benchmark: warmup + 4 serial cases + a concurrency wave, every trial isolated by request counters (lane must be idle)",
    ));
    ap.add(
        Arg::option(&["--wave"])
            .typ(Type::Int)
            .default_int(6)
            .metavar("N")
            .help("concurrent requests in the bench wave (default: %(default)s)"),
    );
    ap.add(
        Arg::option(&["--temperature"])
            .typ(Type::Float)
            .default_float(0.0)
            .help("bench sampling temperature (default: %(default)s — reproducible)"),
    );
    ap.add(
        Arg::option(&["--out"])
            .metavar("FILE")
            .help("bench report JSON (refuses to overwrite — preserve previous evidence)"),
    );
    ap.add(Arg::option(&["--save-baseline"]).store_true().help(
        "bless current rates (with --once) or bench results (with --bench) as this lane's baseline; later runs show base N.NNx ratios",
    ));
    ap.add(
        Arg::option(&["--idle-timeout"])
            .typ(seconds_type())
            .default_float(30.0)
            .help("seconds --bench waits for an idle lane before failing (default: %(default)s)"),
    );
    ap.add(
        Arg::option(&["--request-timeout"])
            .typ(seconds_type())
            .default_float(600.0)
            .help("per-request timeout for --bench (default: %(default)s)"),
    );
    ap
}

struct Args {
    url: String,
    once: bool,
    json: bool,
    interval: f64,
    window: f64,
    timeout: f64,
    no_color: bool,
    bench: bool,
    wave: i64,
    temperature: f64,
    out: Option<String>,
    save_baseline: bool,
    idle_timeout: f64,
    request_timeout: f64,
}

fn err_print(text: &str) {
    let mut e = std::io::stderr().lock();
    let _ = e.write_all(format!("{text}\n").as_bytes());
    let _ = e.flush();
}

/// `print(text)` to stdout; `false` when the pipe is gone.
fn print(text: &str) -> bool {
    out_write(&format!("{text}\n"))
}

fn json_line(v: &P, indent: Option<usize>) -> R<String> {
    Ok(pycompat::json::dumps_py(&to_pyjson(v)?, indent))
}

fn monotonic(origin: Instant) -> f64 {
    origin.elapsed().as_secs_f64() + 1.0
}

/// Entry point: `argv` starts with `"dash"`. Returns the exit code.
pub fn main(argv: &[String]) -> i32 {
    let _ = ctrlc::set_handler(|| {
        restore_terminal();
        err_print("");
        std::process::exit(130);
    });
    match run(argv.get(1..).unwrap_or(&[])) {
        Ok(code) => code,
        Err(e) => {
            // An exception the original does not catch: Python prints a traceback, exit 1.
            err_print(&format!("Traceback (most recent call last):\n{e}"));
            1
        }
    }
}

fn run(argv: &[String]) -> R<i32> {
    let ap = parser();
    let ns = match ap.parse_args(argv) {
        Ok(ns) => ns,
        Err(exit) => return Ok(exit.emit()),
    };
    let mut args = Args {
        url: ns.get_str("url").unwrap_or_default(),
        once: ns.get_bool("once"),
        json: ns.get_bool("json"),
        interval: ns.get_float("interval").unwrap_or(5.0),
        window: ns.get_float("window").unwrap_or(WINDOW),
        timeout: ns.get_float("timeout").unwrap_or(5.0),
        no_color: ns.get_bool("no_color"),
        bench: ns.get_bool("bench"),
        wave: ns.get_int("wave").unwrap_or(6),
        temperature: ns.get_float("temperature").unwrap_or(0.0),
        out: ns.get_str("out"),
        save_baseline: ns.get_bool("save_baseline"),
        idle_timeout: ns.get_float("idle_timeout").unwrap_or(30.0),
        request_timeout: ns.get_float("request_timeout").unwrap_or(600.0),
    };
    if args.json {
        args.once = true;
    }
    if args.wave < 1 {
        return Ok(ap.error("--wave must be at least 1").emit());
    }
    if args.out.as_deref().is_some_and(|o| !o.is_empty()) && !args.bench {
        return Ok(ap.error("--out only makes sense with --bench").emit());
    }
    if args.save_baseline && !(args.once || args.bench) {
        return Ok(ap
            .error("--save-baseline needs --once (bless current rates) or --bench (bless results)")
            .emit());
    }
    if args.temperature < 0.0 {
        return Ok(ap.error("--temperature must be non-negative").emit());
    }

    let terminal = std::io::stdout().is_terminal();
    let color = terminal && std::env::var_os("NO_COLOR").is_none() && !args.no_color;
    let c = palette_p(color);
    let err_c = palette_p(color && std::io::stderr().is_terminal());
    let red = err_c.at("red")?.str();
    let reset = err_c.at("r")?.str();
    if args.bench {
        return bench(&args, &red, &reset);
    }
    let origin = Instant::now();
    let mut lane = Lane::new(args.window, LONG_WINDOW);
    let with_hist = |lane: &Lane| -> R<P> {
        let mut s = lane.snapshot()?;
        if let P::Dict(items) = &mut s {
            items.push((
                P::s("_hist_pre"),
                P::List(lane.hist_pre.iter().map(|&x| P::Float(x)).collect()),
            ));
            items.push((
                P::s("_hist_dec"),
                P::List(lane.hist_dec.iter().map(|&x| P::Float(x)).collect()),
            ));
        }
        Ok(s)
    };

    if args.once {
        let sampled = (|| -> R<()> {
            let m = sample_p(&args.url, args.timeout)?;
            lane.observe(m, monotonic(origin))?;
            sleep_s(args.interval)?;
            let m = sample_p(&args.url, args.timeout)?;
            lane.observe(m, monotonic(origin))
        })();
        if let Err(e) = sampled {
            err_print(&format!(
                "{red}cannot read {}/metrics: {}{reset}",
                args.url,
                exc_str(&e)
            ));
            return Ok(1);
        }
        let info = lane_info_p(&args.url, args.timeout);
        let s = with_hist(&lane)?;
        let baseline = load_baseline_p(&info)?;
        if args.save_baseline {
            let or_none = |x: P| if x.truthy() { x } else { P::None };
            let fields = P::dict([
                ("source", P::s("dash --once")),
                ("prefill_tps", or_none(s.at("prefill")?)),
                ("decode_tps", or_none(s.at("decode")?)),
                ("stream_per_req", s.at("stream_per_req")?),
                ("accept_pct", s.at("accept_pct")?),
                ("ms_per_step", s.at("ms_per_step")?),
            ]);
            match save_baseline_p(&info, &fields) {
                Ok(path) => err_print(&format!("baseline saved → {path}")),
                Err(e) => {
                    err_print(&format!(
                        "{red}could not save baseline: {}{reset}",
                        exc_str(&e)
                    ));
                    return Ok(1);
                }
            }
        }
        let ok = if args.json {
            let mut out: Vec<(P, P)> = s
                .items()?
                .into_iter()
                .filter(|(k, _)| !k.as_str().is_some_and(|k| k.starts_with('_')))
                .collect();
            out.push((P::s("target"), P::Str(args.url.clone())));
            out.push((P::s("info"), info.clone()));
            out.push((P::s("time"), P::Float(now_secs())));
            if baseline.truthy() {
                out.push((P::s("baseline"), baseline));
            }
            print(&json_line(&P::Dict(out), None)?)
        } else {
            let width = terminal.then(|| pycompat::terminal_columns() as i64);
            print(&render_p(
                &args.url, &s, &c, &info, width, None, false, &baseline,
            )?)
        };
        let _ = ok;
        return Ok(0);
    }

    let mut info = P::Dict(vec![]);
    let mut info_t = f64::NEG_INFINITY;
    let mut error: Option<String> = None;
    let mut paused = false;
    let mut baseline = P::None;
    let screen = Screen::enter(terminal);
    loop {
        let now = monotonic(origin);
        if !paused {
            match sample_p(&args.url, args.timeout).and_then(|m| lane.observe(m, monotonic(origin)))
            {
                Ok(()) => error = None,
                Err(e) => {
                    let text = format!("cannot read {}/metrics: {}", args.url, exc_str(&e));
                    if !terminal {
                        err_print(&format!("{red}{text}{reset}"));
                    }
                    error = Some(text);
                }
            }
            if now - info_t > 300.0 && error.is_none() {
                info = lane_info_p(&args.url, args.timeout);
                info_t = now;
                let loaded = load_baseline_p(&info)?;
                if loaded.truthy() {
                    baseline = loaded;
                }
            }
        }
        let alive = if lane.first.is_some() {
            let width = terminal.then(|| pycompat::terminal_columns() as i64);
            screen.draw(&render_p(
                &args.url,
                &with_hist(&lane)?,
                &c,
                &info,
                width,
                error.as_deref(),
                paused,
                &baseline,
            )?)
        } else if terminal && let Some(err) = &error {
            screen.draw(&format!(
                "{}{err}{}  {}retrying every {}s · q quits{}",
                c.at("red")?.str(),
                c.at("r")?.str(),
                c.at("d")?.str(),
                P::Float(args.interval).format("g")?,
                c.at("r")?.str()
            ))
        } else {
            true
        };
        if !alive {
            // BrokenPipeError: stdout is gone, exit quietly.
            return Ok(0);
        }
        let key = match screen.wait(args.interval - (monotonic(origin) - now)) {
            Ok(key) => key,
            Err(_) => {
                drop(screen);
                err_print(&sleep_overflow_traceback());
                return Ok(1);
            }
        };
        match key {
            Some('q' | 'Q' | '\x03') => return Ok(0),
            Some('p' | 'P' | ' ') => paused = !paused,
            Some('r' | 'R') if lane.first.is_some() => lane.reset_session(),
            Some('w' | 'W') => {
                let next = WINDOWS
                    .iter()
                    .copied()
                    .find(|w| *w > lane.span)
                    .unwrap_or(WINDOWS[0]);
                lane.set_span(next);
            }
            _ => {}
        }
    }
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let n = v.len();
    if n % 2 == 1 {
        v[n / 2]
    } else {
        (v[n / 2 - 1] + v[n / 2]) / 2.0
    }
}

fn set_key(report: &mut Vec<(P, P)>, key: &str, v: P) {
    match report.iter_mut().find(|(k, _)| k.as_str() == Some(key)) {
        Some(slot) => slot.1 = v,
        None => report.push((P::s(key), v)),
    }
}

fn get_key(report: &[(P, P)], key: &str) -> P {
    report
        .iter()
        .find(|(k, _)| k.as_str() == Some(key))
        .map_or(P::None, |(_, v)| v.clone())
}

fn bench(args: &Args, red: &str, reset: &str) -> R<i32> {
    let info = lane_info_p(&args.url, args.timeout);
    let model = info.get_str("model")?;
    if !model.truthy() {
        err_print(&format!(
            "{red}bench needs the served model id, but {}/v1/models did not answer{reset}",
            args.url
        ));
        return Ok(2);
    }
    let model = model.str();
    let out = args.out.clone().filter(|o| !o.is_empty());
    if let Some(o) = &out
        && std::path::Path::new(o).exists()
    {
        err_print(&format!(
            "{red}refusing to overwrite {o} — preserve previous evidence; pick a new --out path{reset}"
        ));
        return Ok(2);
    }
    let nonce = format!("{:x}", now_secs() as i64);
    let mut report: Vec<(P, P)> = vec![
        (P::s("status"), P::s("running")),
        (P::s("target"), P::Str(args.url.clone())),
        (P::s("lane"), info.clone()),
        (P::s("started_at"), P::Float(now_secs())),
        (
            P::s("script_sha256"),
            script_sha256_s().map_or(P::None, P::Str),
        ),
        (
            P::s("settings"),
            P::dict([
                ("temperature", P::Float(args.temperature)),
                ("top_p", P::Float(1.0)),
                ("wave", P::Int(i128::from(args.wave))),
                ("nonce", P::Str(nonce.clone())),
            ]),
        ),
        (P::s("cases"), P::List(vec![])),
    ];
    let save = |report: &Vec<(P, P)>| -> R<()> {
        if let Some(o) = &out {
            let text = json_line(&P::Dict(report.clone()), Some(2))?;
            std::fs::write(o, format!("{text}\n")).map_err(|e| http::os_error(&e, o))?;
        }
        Ok(())
    };
    let bargs = BenchArgs {
        url: args.url.clone(),
        timeout: args.timeout,
        idle_timeout: args.idle_timeout,
        request_timeout: args.request_timeout,
        temperature: args.temperature,
        wave: args.wave,
    };
    let result = (|| -> R<()> {
        require_isolation_metrics(&sample_p(&args.url, args.timeout)?)?;
        let warm = run_trial_p(
            &bargs,
            &model,
            "excluded_warmup",
            &format!(
                "[bench {nonce}] List everyday objects and explain their uses in full sentences."
            ),
            64,
        )?;
        set_key(&mut report, "warmup", warm);
        save(&report)?;
        let mut cases: Vec<P> = Vec::new();
        for (label, prompt, max_tokens) in bench_cases_v() {
            let row = run_trial_p(
                &bargs,
                &model,
                label,
                &format!("[bench {nonce}] {prompt}"),
                max_tokens,
            )?;
            cases.push(row.clone());
            set_key(&mut report, "cases", P::List(cases.clone()));
            save(&report)?;
            let picked = P::dict(
                ["label", "decode_tps", "prompt_tps", "ttft_s", "accept_pct"]
                    .iter()
                    .map(|k| Ok((*k, row.at(k)?)))
                    .collect::<R<Vec<_>>>()?,
            );
            print(&json_line(&picked, None)?);
        }
        let wave = run_wave_p(&bargs, &model, &nonce)?;
        set_key(&mut report, "wave", wave.clone());
        let fl = |r: &P, k: &str| -> R<P> { r.at(k) };
        let mut serial = Vec::new();
        let mut steps = Vec::new();
        let mut accepts = Vec::new();
        let mut prefill_row = None;
        for r in &cases {
            let d = fl(r, "decode_tps")?;
            if d.truthy() {
                serial.push(num_f(&d)?);
            }
            if prefill_row.is_none()
                && py_eq(&fl(r, "label")?, &P::s("prefill"))
                && fl(r, "prompt_tps")?.truthy()
            {
                prefill_row = Some(r.clone());
            }
            let st = fl(r, "ms_per_step")?;
            if st.truthy() {
                steps.push(num_f(&st)?);
            }
            let a = fl(r, "accept_pct")?;
            if !matches!(a, P::None) {
                accepts.push(num_f(&a)?);
            }
        }
        let summary = P::dict([
            (
                "decode_tps",
                if serial.is_empty() {
                    P::None
                } else {
                    P::Float(median(serial))
                },
            ),
            (
                "prefill_tps",
                match &prefill_row {
                    Some(r) => r.at("prompt_tps")?,
                    None => P::None,
                },
            ),
            ("wave_tps", wave.at("aggregate_tps")?),
            (
                "accept_pct",
                if accepts.is_empty() {
                    P::None
                } else {
                    P::Float(median(accepts))
                },
            ),
            (
                "ms_per_step",
                if steps.is_empty() {
                    P::None
                } else {
                    P::Float(median(steps))
                },
            ),
        ]);
        set_key(&mut report, "summary", summary.clone());
        let base = load_baseline_p(&info)?;
        if base.truthy() {
            let kept: Vec<(P, P)> = base
                .items()?
                .into_iter()
                .filter(|(k, _)| k.as_str() != Some("key"))
                .collect();
            set_key(&mut report, "baseline", P::Dict(kept));
            let mut vs = Vec::new();
            for (k, cur) in summary.items()? {
                let b = base.get(&k, P::None)?;
                if cur.truthy() && b.truthy() {
                    let ratio = num_f(&py_div(&cur, &b)?)?;
                    vs.push((k, P::Float(pycompat::fmt::round_half_even(ratio, 4))));
                }
            }
            set_key(&mut report, "vs_baseline", P::Dict(vs));
        }
        if args.save_baseline {
            let mut fields = vec![(P::s("source"), P::s("bench"))];
            fields.extend(summary.items()?);
            let path = save_baseline_p(&info, &P::Dict(fields))?;
            set_key(&mut report, "saved_baseline", P::Str(path));
        }
        set_key(&mut report, "status", P::s("complete"));
        Ok(())
    })();
    if let Err(e) = result {
        set_key(&mut report, "status", P::s("failed"));
        set_key(&mut report, "error", P::Str(exc_repr(&e)));
        save(&report)?;
        err_print(&format!("{red}bench failed: {}{reset}", exc_str(&e)));
        return Ok(2);
    }
    save(&report)?;
    let mut summary = match get_key(&report, "summary") {
        P::Dict(items) => items,
        _ => Vec::new(),
    };
    let vs = get_key(&report, "vs_baseline");
    if vs.truthy() {
        summary.push((P::s("vs_baseline"), vs));
    }
    let line = P::dict([
        ("status", P::s("complete")),
        ("summary", P::Dict(summary)),
        ("out", out.clone().map_or(P::None, P::Str)),
    ]);
    print(&json_line(&line, None)?);
    if out.is_none() {
        print(&json_line(&P::Dict(report), Some(2))?);
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rate_window_follows_the_original() {
        let mut w = RateWindow::new(30.0);
        w.add(0.0, 0.0);
        assert_eq!(w.rate(), 0.0);
        w.add(10.0, 100.0);
        w.add(20.0, 300.0);
        assert_eq!(w.rate(), 15.0);
        w.add(25.0, 10.0);
        assert_eq!(w.samples.len(), 1);
        assert_eq!(w.delta(), 0.0);
    }

    #[test]
    fn hist_window_interpolates() {
        let mut h = HistWindow::new(300.0);
        h.add(0.0, vec![(0.1, 0.0), (0.5, 0.0), (f64::INFINITY, 0.0)]);
        h.add(10.0, vec![(0.1, 10.0), (0.5, 20.0), (f64::INFINITY, 20.0)]);
        assert_eq!(h.quantile(0.5), Some(0.1));
        assert_eq!(h.quantile(0.75), Some(0.30000000000000004));
    }

    #[test]
    #[cfg(target_os = "linux")] // errno 111 is ECONNREFUSED on Linux only
    fn exception_reprs() {
        assert_eq!(exc_repr("RuntimeError: boom"), "RuntimeError('boom')");
        assert_eq!(
            exc_repr("urllib.error.URLError: <urlopen error [Errno 111] Connection refused>"),
            "URLError(ConnectionRefusedError(111, 'Connection refused'))"
        );
    }
}
