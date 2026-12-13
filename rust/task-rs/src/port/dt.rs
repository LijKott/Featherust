//! The parts of CPython's `datetime` that task.py reaches: `datetime.fromisoformat` (the C
//! parser of Modules/_datetimemodule.c, 3.14), `isoformat`, `str()`, subtraction and
//! `str(timedelta)`.

/// A `datetime`: naive when `offset` is `None`, else aware with that UTC offset in
/// microseconds (strictly inside one day, as `timezone` requires).
#[derive(Debug, Clone, Copy)]
pub struct DateTime {
    pub year: i64,
    pub month: i64,
    pub day: i64,
    pub hour: i64,
    pub minute: i64,
    pub second: i64,
    pub micro: i64,
    pub offset: Option<i64>,
}

const MINYEAR: i64 = 1;
const MAXYEAR: i64 = 9999;

fn is_leap(year: i64) -> bool {
    year % 4 == 0 && (year % 100 != 0 || year % 400 == 0)
}

fn days_in_month(year: i64, month: i64) -> i64 {
    const DIM: [i64; 13] = [0, 31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    if month == 2 && is_leap(year) {
        29
    } else {
        DIM[month as usize]
    }
}

fn days_before_year(year: i64) -> i64 {
    let y = year - 1;
    y * 365 + y / 4 - y / 100 + y / 400
}

fn days_before_month(year: i64, month: i64) -> i64 {
    (1..month).map(|m| days_in_month(year, m)).sum()
}

/// Proleptic Gregorian ordinal, 0001-01-01 is day 1.
fn ymd_to_ord(year: i64, month: i64, day: i64) -> i64 {
    days_before_year(year) + days_before_month(year, month) + day
}

fn ord_to_ymd(ordinal: i64) -> (i64, i64, i64) {
    // Same arithmetic as CPython's ord_to_ymd.
    let mut n = ordinal - 1;
    let n400 = n / 146_097;
    n %= 146_097;
    let mut year = n400 * 400 + 1;
    let n100 = n / 36_524;
    n %= 36_524;
    let n4 = n / 1461;
    n %= 1461;
    let n1 = n / 365;
    n %= 365;
    year += n100 * 100 + n4 * 4 + n1;
    if n1 == 4 || n100 == 4 {
        return (year - 1, 12, 31);
    }
    let mut month = 1;
    while n >= days_in_month(year, month) {
        n -= days_in_month(year, month);
        month += 1;
    }
    (year, month, n + 1)
}

/// Monday 0 .. Sunday 6.
fn weekday(year: i64, month: i64, day: i64) -> i64 {
    (ymd_to_ord(year, month, day) + 6) % 7
}

fn iso_week1_monday(year: i64) -> i64 {
    let first_day = ymd_to_ord(year, 1, 1);
    let first_weekday = (first_day + 6) % 7;
    let mut week1_monday = first_day - first_weekday;
    if first_weekday > 3 {
        week1_monday += 7;
    }
    week1_monday
}

fn iso_to_ymd(iso_year: i64, iso_week: i64, iso_day: i64) -> Result<(i64, i64, i64), i32> {
    if !(MINYEAR..=MAXYEAR).contains(&iso_year) {
        return Err(-4);
    }
    if iso_week <= 0 || iso_week >= 53 {
        let mut out_of_range = true;
        if iso_week == 53 {
            let first_weekday = weekday(iso_year, 1, 1);
            if first_weekday == 3 || (first_weekday == 2 && is_leap(iso_year)) {
                out_of_range = false;
            }
        }
        if out_of_range {
            return Err(-2);
        }
    }
    if iso_day <= 0 || iso_day >= 8 {
        return Err(-3);
    }
    let day_1 = iso_week1_monday(iso_year);
    let day_offset = (iso_week - 1) * 7 + iso_day - 1;
    Ok(ord_to_ymd(day_1 + day_offset))
}

/// A NUL-terminated byte string, read the way the C parser reads it: past the end is `\0`.
struct CStr<'a>(&'a [u8]);

impl CStr<'_> {
    fn at(&self, i: usize) -> u8 {
        self.0.get(i).copied().unwrap_or(0)
    }
}

fn is_digit(c: u8) -> bool {
    c.is_ascii_digit()
}

fn parse_digits(s: &CStr, mut p: usize, var: &mut i64, n: usize) -> Option<usize> {
    for _ in 0..n {
        let c = s.at(p);
        p += 1;
        if !is_digit(c) {
            return None;
        }
        *var = *var * 10 + i64::from(c - b'0');
    }
    Some(p)
}

fn parse_isoformat_date(s: &CStr, len: usize) -> Result<(i64, i64, i64), i32> {
    let (mut year, mut month, mut day) = (0, 0, 0);
    let mut p = parse_digits(s, 0, &mut year, 4).ok_or(-1)?;
    let uses_separator = s.at(p) == b'-';
    if uses_separator {
        p += 1;
    }
    if s.at(p) == b'W' {
        p += 1;
        let (mut iso_week, mut iso_day) = (0, 0);
        p = parse_digits(s, p, &mut iso_week, 2).ok_or(-3)?;
        if p < len {
            if uses_separator {
                let c = s.at(p);
                p += 1;
                if c != b'-' {
                    return Err(-2);
                }
            }
            p = parse_digits(s, p, &mut iso_day, 1).ok_or(-4)?;
        } else {
            iso_day = 1;
        }
        if p != len {
            return Err(-1);
        }
        return iso_to_ymd(year, iso_week, iso_day).map_err(|rv| -3 + rv);
    }
    p = parse_digits(s, p, &mut month, 2).ok_or(-1)?;
    if uses_separator {
        let c = s.at(p);
        p += 1;
        if c != b'-' {
            return Err(-2);
        }
    }
    p = parse_digits(s, p, &mut day, 2).ok_or(-1)?;
    if p != len {
        return Err(-1);
    }
    Ok((year, month, day))
}

/// Returns (rv, [hour, minute, second, microsecond]); rv < 0 is an error.
fn parse_hh_mm_ss_ff(s: &CStr, start: usize, end: usize) -> (i32, [i64; 4]) {
    let mut vals = [0i64; 4];
    let mut p = start;
    let mut has_separator = true;
    for i in 0..3 {
        let mut v = 0;
        match parse_digits(s, p, &mut v, 2) {
            Some(np) => p = np,
            None => return (-3, vals),
        }
        vals[i] = v;
        let c = s.at(p);
        p += 1;
        if i == 0 {
            has_separator = c == b':';
        }
        if c == b'.' || c == b',' {
            if i < 2 || p >= end {
                return (-3, vals);
            }
            break;
        } else if p >= end {
            return (i32::from(c != 0), vals);
        } else if has_separator && c == b':' {
            if i == 2 {
                return (-4, vals);
            }
        } else if !has_separator {
            p -= 1;
        } else {
            return (-4, vals);
        }
    }
    let len_remains = end.saturating_sub(p);
    let to_parse = len_remains.min(6);
    let mut micro = 0;
    match parse_digits(s, p, &mut micro, to_parse) {
        Some(np) => p = np,
        None => return (-3, vals),
    }
    const CORRECTION: [i64; 5] = [100_000, 10_000, 1000, 100, 10];
    if to_parse < 6 {
        // INFALLIBLE: to_parse >= 1 here; C indexes correction[to_parse-1] the same way.
        micro *= CORRECTION
            .get(to_parse.wrapping_sub(1))
            .copied()
            .unwrap_or(1);
    }
    vals[3] = micro;
    while is_digit(s.at(p)) {
        p += 1;
    }
    (i32::from(s.at(p) != 0), vals)
}

struct TimeParts {
    rv: i32,
    hms: [i64; 4],
    tzoffset: i64,
    tzusec: i64,
}

fn parse_isoformat_time(s: &CStr, start: usize, len: usize) -> TimeParts {
    let p_end = start + len;
    let mut tz_pos = start;
    loop {
        let c = s.at(tz_pos);
        if c == b'Z' || c == b'+' || c == b'-' {
            break;
        }
        tz_pos += 1;
        if tz_pos >= p_end {
            break;
        }
    }
    let (rv, hms) = parse_hh_mm_ss_ff(s, start, tz_pos);
    let mut out = TimeParts {
        rv,
        hms,
        tzoffset: 0,
        tzusec: 0,
    };
    if rv < 0 {
        return out;
    }
    if tz_pos == p_end {
        out.rv = if rv == 1 { -5 } else { 0 };
        return out;
    }
    if s.at(tz_pos) == b'Z' {
        out.rv = if s.at(tz_pos + 1) != 0 { -5 } else { 1 };
        return out;
    }
    let tzsign = if s.at(tz_pos) == b'-' { -1 } else { 1 };
    let (rv2, tz) = parse_hh_mm_ss_ff(s, tz_pos + 1, p_end);
    out.tzoffset = tzsign * (tz[0] * 3600 + tz[1] * 60 + tz[2]);
    out.tzusec = tz[3] * tzsign;
    out.rv = if rv2 != 0 { -5 } else { 1 };
    out
}

fn find_separator(s: &CStr, len: usize) -> usize {
    if len == 7 {
        return 7;
    }
    if s.at(4) == b'-' {
        if s.at(5) == b'W' {
            if len < 8 {
                return usize::MAX;
            }
            if len > 8 && s.at(8) == b'-' {
                if len == 9 {
                    return usize::MAX;
                }
                if len > 10 && is_digit(s.at(10)) {
                    return 8;
                }
                return 10;
            }
            return 8;
        }
        return 10;
    }
    if s.at(4) == b'W' {
        let mut idx = 7;
        while idx < len {
            if !is_digit(s.at(idx)) {
                break;
            }
            idx += 1;
        }
        if idx < 9 {
            return idx;
        }
        return if idx % 2 == 0 { 7 } else { 8 };
    }
    8
}

/// The error text of a failed `datetime.fromisoformat` (always a `ValueError`).
pub type ParseError = String;

/// `datetime.fromisoformat(value)`.
pub fn fromisoformat(value: &str) -> Result<DateTime, ParseError> {
    let invalid = || format!("Invalid isoformat string: {}", pyrepr_str(value));
    if value.chars().count() < 7 {
        return Err(invalid());
    }
    let bytes = value.as_bytes();
    let s = CStr(bytes);
    let len = bytes.len();
    let sep = find_separator(&s, len);
    // C passes the separator location as a signed size; -1 makes every length check fail.
    let date_len = if sep == usize::MAX { usize::MAX } else { sep };
    let mut rv;
    let (mut year, mut month, mut day) = (0, 0, 0);
    let mut hms = [0i64; 4];
    let (mut tzoffset, mut tzusec) = (0, 0);
    match parse_isoformat_date(&s, date_len) {
        Ok((y, m, d)) => {
            (year, month, day) = (y, m, d);
            rv = 0;
        }
        Err(e) => rv = e,
    }
    if rv == 0 && sep != usize::MAX && len > sep {
        let lead = s.at(sep);
        let skip = if lead & 0x80 == 0 {
            1
        } else {
            match lead & 0xf0 {
                0xe0 => 3,
                0xf0 => 4,
                _ => 2,
            }
        };
        let start = sep + skip;
        let tlen = len as isize - start as isize;
        if tlen < 0 {
            return Err(invalid());
        }
        let t = parse_isoformat_time(&s, start, tlen as usize);
        rv = t.rv;
        hms = t.hms;
        tzoffset = t.tzoffset;
        tzusec = t.tzusec;
    }
    if rv < 0 {
        return Err(invalid());
    }
    let offset = if rv == 1 {
        let total = tzoffset * 1_000_000 + tzusec;
        if total.abs() >= 86_400 * 1_000_000 {
            return Err(format!(
                "offset must be a timedelta strictly between -timedelta(hours=24) and timedelta(hours=24), not {}",
                timedelta_repr(total)
            ));
        }
        Some(total)
    } else {
        None
    };
    let [mut hour, minute, second, micro] = hms;
    if hour == 24 && (1..=12).contains(&month) {
        let dim = days_in_month(year, month);
        if day >= 1 && day <= dim {
            if minute == 0 && second == 0 && micro == 0 {
                hour = 0;
                day += 1;
                if day > dim {
                    day = 1;
                    month += 1;
                    if month > 12 {
                        month = 1;
                        year += 1;
                    }
                }
            } else {
                return Err("minute, second, and microsecond must be 0 when hour is 24".into());
            }
        }
    }
    if !(MINYEAR..=MAXYEAR).contains(&year) {
        return Err(format!("year {year} is out of range"));
    }
    if !(1..=12).contains(&month) {
        return Err("month must be in 1..12".into());
    }
    if day < 1 || day > days_in_month(year, month) {
        return Err("day is out of range for month".into());
    }
    if !(0..=23).contains(&hour) {
        return Err("hour must be in 0..23".into());
    }
    if !(0..=59).contains(&minute) {
        return Err("minute must be in 0..59".into());
    }
    if !(0..=59).contains(&second) {
        return Err("second must be in 0..59".into());
    }
    if !(0..=999_999).contains(&micro) {
        return Err("microsecond must be in 0..999999".into());
    }
    Ok(DateTime {
        year,
        month,
        day,
        hour,
        minute,
        second,
        micro,
        offset,
    })
}

/// `repr(str)` for the error text: single quotes unless the text holds one and no double.
fn pyrepr_str(s: &str) -> String {
    let quote = if s.contains('\'') && !s.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut out = String::with_capacity(s.len() + 2);
    out.push(quote);
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            c if (c as u32) < 0x20 || c as u32 == 0x7f => {
                out.push_str(&format!("\\x{:02x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}

/// `repr(timedelta(microseconds=total))`.
pub fn timedelta_repr(total: i64) -> String {
    let (d, s, us) = split_delta(total);
    let mut parts = Vec::new();
    if d != 0 {
        parts.push(format!("days={d}"));
    }
    if s != 0 {
        parts.push(format!("seconds={s}"));
    }
    if us != 0 {
        parts.push(format!("microseconds={us}"));
    }
    if parts.is_empty() {
        parts.push("0".into());
    }
    format!("datetime.timedelta({})", parts.join(", "))
}

/// (days, seconds, microseconds) normalized as `timedelta` keeps them.
fn split_delta(total: i64) -> (i64, i64, i64) {
    let us = total.rem_euclid(1_000_000);
    let secs = total.div_euclid(1_000_000);
    (secs.div_euclid(86_400), secs.rem_euclid(86_400), us)
}

fn fmt_offset(total: i64, out: &mut String) {
    let sign = if total < 0 { '-' } else { '+' };
    let t = total.abs();
    let (hh, rest) = (t / 3_600_000_000, t % 3_600_000_000);
    let (mm, rest) = (rest / 60_000_000, rest % 60_000_000);
    let (ss, us) = (rest / 1_000_000, rest % 1_000_000);
    out.push_str(&format!("{sign}{hh:02}:{mm:02}"));
    if ss != 0 || us != 0 {
        out.push_str(&format!(":{ss:02}"));
        if us != 0 {
            out.push_str(&format!(".{us:06}"));
        }
    }
}

impl DateTime {
    /// `repr(self)`.
    pub fn repr(&self) -> String {
        let mut parts = vec![
            self.year.to_string(),
            self.month.to_string(),
            self.day.to_string(),
            self.hour.to_string(),
            self.minute.to_string(),
        ];
        if self.second != 0 || self.micro != 0 {
            parts.push(self.second.to_string());
        }
        if self.micro != 0 {
            parts.push(self.micro.to_string());
        }
        let mut out = format!("datetime.datetime({}", parts.join(", "));
        match self.offset {
            None => {}
            Some(0) => out.push_str(", tzinfo=datetime.timezone.utc"),
            Some(off) => out.push_str(&format!(
                ", tzinfo=datetime.timezone({})",
                timedelta_repr(off)
            )),
        }
        out.push(')');
        out
    }

    /// `isoformat(sep)`.
    pub fn isoformat(&self, sep: char) -> String {
        let mut out = format!(
            "{:04}-{:02}-{:02}{sep}{:02}:{:02}:{:02}",
            self.year, self.month, self.day, self.hour, self.minute, self.second
        );
        if self.micro != 0 {
            out.push_str(&format!(".{:06}", self.micro));
        }
        if let Some(off) = self.offset {
            fmt_offset(off, &mut out);
        }
        out
    }

    /// Microseconds since 0001-01-01T00:00 in local (wall) time.
    fn wall_micros(&self) -> i64 {
        let days = ymd_to_ord(self.year, self.month, self.day);
        ((days * 86_400 + self.hour * 3600 + self.minute * 60 + self.second) * 1_000_000)
            + self.micro
    }

    /// `self - other`: a timedelta in microseconds, or Python's TypeError text.
    pub fn sub(&self, other: &DateTime) -> Result<i64, String> {
        match (self.offset, other.offset) {
            (None, None) => Ok(self.wall_micros() - other.wall_micros()),
            (Some(a), Some(b)) => Ok((self.wall_micros() - a) - (other.wall_micros() - b)),
            _ => Err("can't subtract offset-naive and offset-aware datetimes".into()),
        }
    }
}

/// `str(timedelta(microseconds=total))`.
pub fn timedelta_str(total: i64) -> String {
    let (d, s, us) = split_delta(total);
    let mut out = String::new();
    if d != 0 {
        let plural = if d.abs() != 1 { "s" } else { "" };
        out.push_str(&format!("{d} day{plural}, "));
    }
    out.push_str(&format!("{}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60));
    if us != 0 {
        out.push_str(&format!(".{us:06}"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn iso(s: &str) -> String {
        match fromisoformat(s) {
            Ok(d) => d.isoformat('T'),
            Err(e) => format!("E:{e}"),
        }
    }

    #[test]
    fn parses_like_cpython() {
        assert_eq!(iso("2026-10-08T16:00:00Z"), "2026-10-08T16:00:00+00:00");
        assert_eq!(iso("2026-10-08é16:00:00"), "2026-10-08T16:00:00");
        assert_eq!(iso("2026-W41-3T16"), "2026-10-07T16:00:00");
        assert_eq!(iso("20261008T1600"), "2026-10-08T16:00:00");
        assert_eq!(iso("2026-10-08T24:00:00"), "2026-10-09T00:00:00");
        assert_eq!(
            iso("2026-10-08 16:00:00.123456789Z"),
            "2026-10-08T16:00:00.123456+00:00"
        );
        assert_eq!(
            iso("2026-10-08T16:00:00-00:00"),
            "2026-10-08T16:00:00+00:00"
        );
        assert_eq!(iso("2026-W53"), "2026-12-28T00:00:00");
        assert_eq!(iso("2026W417"), "2026-10-11T00:00:00");
        assert!(iso("2026-10-08T").starts_with("E:"));
        assert!(iso("2026-10-08T1").starts_with("E:"));
        assert!(iso("2026-10-08T16:00:00+24:00").starts_with("E:offset"));
        assert_eq!(
            iso("2026-10-08T16:00:00+01:00:30.5"),
            "2026-10-08T16:00:00+01:00:30.500000"
        );
    }

    #[test]
    fn timedelta_text() {
        assert_eq!(timedelta_str(-90_750_000), "-1 day, 23:58:29.250000");
        assert_eq!(timedelta_str(0), "0:00:00");
        assert_eq!(
            timedelta_str(2 * 86_400_000_000 + 1),
            "2 days, 0:00:00.000001"
        );
    }
}
