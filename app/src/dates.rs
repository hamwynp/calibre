//! Local dates and times, and the form / go-to parsers. All times are `Dt` (an instant in the
//! local time zone); all-day dates are local midnight.

use chrono::{DateTime, Datelike, Duration, Local, NaiveDate, TimeZone, Timelike};
use std::sync::atomic::{AtomicBool, Ordering};

pub type Dt = DateTime<Local>;

pub const DAY_MS: i64 = 86_400_000;
pub const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
pub const WEEKDAYS_LONG: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

/// Local wall-clock time; a time skipped by a DST change moves to the next valid one.
pub fn local(y: i32, m: u32, d: u32, h: u32, mi: u32) -> Dt {
    let date = NaiveDate::from_ymd_opt(y, m, d).unwrap_or_else(|| NaiveDate::from_ymd_opt(1970, 1, 1).unwrap());
    local_naive(date, h, mi)
}

fn local_naive(date: NaiveDate, h: u32, mi: u32) -> Dt {
    let naive = date.and_hms_opt(h.min(23), mi.min(59), 0).unwrap();
    match Local.from_local_datetime(&naive) {
        chrono::LocalResult::Single(t) => t,
        chrono::LocalResult::Ambiguous(a, _) => a,
        chrono::LocalResult::None => Local.from_local_datetime(&(naive + Duration::hours(1))).earliest().unwrap_or_else(|| Local.from_utc_datetime(&naive)),
    }
}

/// JS-style month arithmetic: month index may be out of range (13 = next year's January), day 0 = last day of the previous month.
pub fn local_js(y: i32, month0: i32, day: i32) -> Dt {
    let total = y * 12 + month0;
    let (yy, mm) = (total.div_euclid(12), total.rem_euclid(12) as u32 + 1);
    let first = NaiveDate::from_ymd_opt(yy, mm, 1).unwrap();
    local_naive(first + Duration::days(day as i64 - 1), 0, 0)
}

pub fn now() -> Dt {
    Local::now()
}
pub fn start_of_day(d: Dt) -> Dt {
    local_naive(d.date_naive(), 0, 0)
}
/// The same wall-clock time `n` days away.
pub fn add_days(d: Dt, n: i64) -> Dt {
    local_naive(d.date_naive() + Duration::days(n), d.hour(), d.minute())
}
pub fn ms(d: Dt) -> i64 {
    d.timestamp_millis()
}
pub fn from_ms(t: i64) -> Dt {
    Local.timestamp_millis_opt(t).single().unwrap_or_else(now)
}
/// 0 = Sunday.
pub fn weekday(d: Dt) -> u32 {
    d.weekday().num_days_from_sunday()
}
pub fn month0(d: Dt) -> u32 {
    d.month0()
}

/// The first day of the week: Saturday (6), Sunday (0) or Monday (1).
pub type WeekStart = u32;

pub fn week_start_of(d: Dt, first: WeekStart) -> Dt {
    add_days(start_of_day(d), -(((weekday(d) + 7 - first) % 7) as i64))
}
pub fn monday_of(d: Dt) -> Dt {
    week_start_of(d, 1)
}
pub fn week_day_names(first: WeekStart) -> Vec<&'static str> {
    (0..7).map(|i| DAYS[((first + i) % 7) as usize]).collect()
}
pub fn pad2(n: u32) -> String {
    format!("{n:02}")
}
pub fn fmt_key(d: Dt) -> String {
    format!("{}-{:02}-{:02}", d.year(), d.month(), d.day())
}
pub fn hours_of(d: Dt) -> f64 {
    d.hour() as f64 + d.minute() as f64 / 60.0
}
pub fn same_day(a: Dt, b: Dt) -> bool {
    a.date_naive() == b.date_naive()
}
pub fn month_name(m: u32) -> &'static str {
    MONTHS.get(m as usize).copied().unwrap_or("")
}
pub fn month_short(m: u32) -> &'static str {
    &month_name(m)[..3]
}

static HOUR24: AtomicBool = AtomicBool::new(false);
/// 12-hour ("2:30pm") or 24-hour ("14:30") clock for every time shown.
pub fn set_hour24(on: bool) {
    HOUR24.store(on, Ordering::Relaxed);
}
pub fn hour24() -> bool {
    HOUR24.load(Ordering::Relaxed)
}

pub fn fmt_time(d: Dt) -> String {
    let (h, m) = (d.hour(), d.minute());
    if hour24() {
        return format!("{h:02}:{m:02}");
    }
    let h12 = if h % 12 == 0 { 12 } else { h % 12 };
    format!("{h12}{}{}", if m > 0 { format!(":{m:02}") } else { String::new() }, if h < 12 { "am" } else { "pm" })
}

/// When the data on screen was fetched: "3:42pm", or "Nov 28, 3:42pm" if not today.
pub fn fmt_when(d: Dt, now: Dt) -> String {
    if same_day(d, now) {
        fmt_time(d)
    } else {
        format!("{} {}, {}", month_short(month0(d)), d.day(), fmt_time(d))
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum View {
    Week,
    Day,
    Month,
    Year,
    List,
}

/// Midnight passed while the app was open: where should the view look now? It follows along if it
/// was showing the current day / week / month / year, and stays put if you had navigated elsewhere.
pub fn rollover(view: View, anchor: Dt, old_today: Dt, today: Dt, first: WeekStart) -> Dt {
    if view == View::List || same_day(anchor, old_today) {
        return today;
    }
    if view == View::Day {
        return anchor;
    }
    let period = |d: Dt| match view {
        View::Week => fmt_key(week_start_of(d, first)),
        View::Year => d.year().to_string(),
        _ => format!("{}-{}", d.year(), d.month0()),
    };
    if period(anchor) == period(old_today) && period(today) != period(old_today) { today } else { anchor }
}

/// The same day of the month `n` months away (clamped: Jan 31 + 1 = Feb 28).
pub fn add_months(d: Dt, n: i32) -> Dt {
    let last = local_js(d.year(), d.month0() as i32 + n + 1, 0).day() as i32;
    local_js(d.year(), d.month0() as i32 + n, (d.day() as i32).min(last))
}

pub fn week_title(ws: Dt) -> String {
    let end = add_days(ws, 6);
    let a = format!("{} {}", month_short(month0(ws)), ws.day());
    let b = format!("{}{}", if end.month() == ws.month() { String::new() } else { format!("{} ", month_short(month0(end))) }, end.day());
    format!("{a} – {b}, {}", end.year())
}

// ---- form input parsing ----

fn valid_date(y: i32, mo: u32, d: u32) -> Option<Dt> {
    NaiveDate::from_ymd_opt(y, mo, d).map(|n| local_naive(n, 0, 0))
}

fn digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

/// Split "a<sep>b" where sep is one of `seps`; both parts must be 1–`max` digits.
fn two_nums(s: &str, seps: &[char], max: usize) -> Option<(u32, u32)> {
    let i = s.find(|c| seps.contains(&c))?;
    let (a, b) = (&s[..i], &s[i + 1..]);
    (digits(a) && digits(b) && a.len() <= max && b.len() <= max).then(|| (a.parse().ok(), b.parse().ok())).and_then(|(a, b)| Some((a?, b?)))
}

fn ymd(s: &str) -> Option<(i32, u32, u32)> {
    let p: Vec<&str> = s.split('-').collect();
    if p.len() != 3 || p[0].len() != 4 || !digits(p[0]) || !digits(p[1]) || !digits(p[2]) || p[1].len() > 2 || p[2].len() > 2 {
        return None;
    }
    Some((p[0].parse().ok()?, p[1].parse().ok()?, p[2].parse().ok()?))
}

/// "", today, tomorrow, +N, mm-dd, yyyy-mm-dd -> local midnight, or None if invalid.
pub fn parse_date(input: &str, fallback: Dt, today: Dt) -> Option<Dt> {
    let s = input.trim().to_lowercase();
    if s.is_empty() {
        return Some(fallback);
    }
    if s == "today" {
        return Some(start_of_day(today));
    }
    if s == "tomorrow" || s == "tmr" {
        return Some(add_days(start_of_day(today), 1));
    }
    if let Some(n) = s.strip_prefix('+').filter(|n| digits(n)) {
        return Some(add_days(start_of_day(today), n.parse().ok()?));
    }
    if let Some((y, m, d)) = ymd(&s) {
        return valid_date(y, m, d);
    }
    if let Some((m, d)) = two_nums(&s, &['-', '/'], 2) {
        let mut dt = valid_date(today.year(), m, d);
        if dt.is_some_and(|x| x < start_of_day(today)) {
            dt = valid_date(today.year() + 1, m, d);
        }
        return dt;
    }
    None
}

/// "Go to date": yyyy-mm-dd, mm-dd (in the year being viewed), a day number (in the month being
/// viewed), +N / -N days from today, today, tomorrow, yesterday.
pub fn parse_goto(input: &str, viewing: Dt, today: Dt) -> Option<Dt> {
    let s = input.trim().to_lowercase();
    if s.is_empty() {
        return None;
    }
    if s == "yesterday" {
        return Some(add_days(start_of_day(today), -1));
    }
    if let Some(n) = s.strip_prefix('-').filter(|n| digits(n) && n.len() <= 5) {
        return Some(add_days(start_of_day(today), -n.parse::<i64>().ok()?));
    }
    if digits(&s) && s.len() <= 2 {
        return valid_date(viewing.year(), viewing.month(), s.parse().ok()?);
    }
    if let Some((m, d)) = two_nums(&s, &['-', '/'], 2) {
        return valid_date(viewing.year(), m, d);
    }
    parse_date(&s, start_of_day(today), today)
}

/// Parsed start field: all day, or a time.
#[derive(Debug, PartialEq, Clone, Copy)]
pub enum StartTime {
    AllDay,
    At(u32, u32),
}

/// "" / "allday" -> all day; 14:30 / 2:30pm / 1430 -> a time; else None.
pub fn parse_time(input: &str) -> Option<StartTime> {
    let s: String = input.trim().to_lowercase().split_whitespace().collect();
    if s.is_empty() || s == "allday" {
        return Some(StartTime::AllDay);
    }
    let (body, ap) = if let Some(b) = s.strip_suffix("am") { (b, Some("am")) } else if let Some(b) = s.strip_suffix("pm") { (b, Some("pm")) } else { (s.as_str(), None) };
    // h, hh, h:mm, hh:mm, hmm, hhmm
    let (hs, ms_) = if let Some((a, b)) = body.split_once(':') {
        (a, Some(b))
    } else if body.len() >= 3 {
        (&body[..body.len() - 2], Some(&body[body.len() - 2..]))
    } else {
        (body, None)
    };
    if !digits(hs) || hs.len() > 2 || ms_.is_some_and(|m| m.len() != 2 || !digits(m)) {
        return None;
    }
    let mut h: u32 = hs.parse().ok()?;
    let mi: u32 = ms_.map(|m| m.parse().unwrap_or(99)).unwrap_or(0);
    if ap == Some("pm") && h < 12 {
        h += 12;
    }
    if ap == Some("am") && h == 12 {
        h = 0;
    }
    if h > 23 || mi > 59 {
        return None;
    }
    Some(StartTime::At(h, mi))
}

/// "", 90, 45m, 1h, 1h30 -> minutes (or `fallback`); -1 if invalid.
pub fn parse_duration(input: &str, fallback: i64) -> i64 {
    let s: String = input.trim().to_lowercase().split_whitespace().collect();
    if s.is_empty() {
        return fallback;
    }
    let (h, rest) = match s.find('h') {
        Some(i) => (Some(&s[..i]), &s[i + 1..]),
        None => (None, s.as_str()),
    };
    if h.is_some_and(|h| !digits(h)) {
        return -1;
    }
    let m = rest.strip_suffix('m').unwrap_or(rest);
    if !m.is_empty() && !digits(m) {
        return -1;
    }
    if h.is_none() && m.is_empty() {
        return -1;
    }
    let mins = h.map(|h| h.parse::<i64>().unwrap_or(0) * 60).unwrap_or(0) + if m.is_empty() { 0 } else { m.parse::<i64>().unwrap_or(0) };
    if mins > 0 { mins } else { -1 }
}

/// An all-day length: "", "2" or "2d" -> days (or `fallback`); -1 if invalid.
pub fn parse_days(input: &str, fallback: i64) -> i64 {
    let s: String = input.trim().to_lowercase().split_whitespace().collect();
    if s.is_empty() {
        return fallback;
    }
    let n = s.strip_suffix('d').unwrap_or(&s);
    if !digits(n) {
        return -1;
    }
    let d: i64 = n.parse().unwrap_or(0);
    if d > 0 { d } else { -1 }
}

/// What the form's date / start / length fields were prefilled with.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Filled {
    pub date: String,
    pub start: String,
    pub len: String,
}

/// The form's Length field: days for an all-day event, minutes otherwise, -1 if invalid. If the
/// event switched between timed and all-day but the prefilled length was left alone, the old
/// number means nothing in the new unit, so the default (1 day / 1 hour) is used.
pub fn form_length(input: &str, all_day: bool, filled: Option<&Filled>) -> i64 {
    let fallback = if all_day { 1 } else { 60 };
    if let Some(f) = filled
        && f.start.is_empty() != all_day
        && input == f.len
    {
        return fallback;
    }
    if all_day { parse_days(input, fallback) } else { parse_duration(input, fallback) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(y: i32, m: u32, day: u32) -> Dt {
        local(y, m, day, 0, 0)
    }

    #[test]
    fn parses_dates() {
        let today = local(2026, 12, 6, 15, 0);
        assert_eq!(parse_date("", d(2026, 1, 1), today), Some(d(2026, 1, 1)));
        assert_eq!(parse_date("tomorrow", d(2026, 1, 1), today), Some(d(2026, 12, 7)));
        assert_eq!(parse_date("+3", d(2026, 1, 1), today), Some(d(2026, 12, 9)));
        assert_eq!(parse_date("2026-12-08", d(2026, 1, 1), today), Some(d(2026, 12, 8)));
        assert_eq!(parse_date("01-05", d(2026, 1, 1), today), Some(d(2027, 1, 5)));
        assert_eq!(parse_date("12/25", d(2026, 1, 1), today), Some(d(2026, 12, 25)));
        assert_eq!(parse_date("2026-02-30", d(2026, 1, 1), today), None);
        assert_eq!(parse_date("nope", d(2026, 1, 1), today), None);
    }

    #[test]
    fn parses_goto() {
        let today = local(2026, 12, 6, 15, 0);
        let viewing = d(2027, 3, 10);
        assert_eq!(parse_goto("15", viewing, today), Some(d(2027, 3, 15)));
        assert_eq!(parse_goto("4-2", viewing, today), Some(d(2027, 4, 2)));
        assert_eq!(parse_goto("-7", viewing, today), Some(d(2026, 11, 29)));
        assert_eq!(parse_goto("yesterday", viewing, today), Some(d(2026, 12, 5)));
        assert_eq!(parse_goto("", viewing, today), None);
    }

    #[test]
    fn parses_times_and_lengths() {
        assert_eq!(parse_time(""), Some(StartTime::AllDay));
        assert_eq!(parse_time("14:30"), Some(StartTime::At(14, 30)));
        assert_eq!(parse_time("2:30pm"), Some(StartTime::At(14, 30)));
        assert_eq!(parse_time("12am"), Some(StartTime::At(0, 0)));
        assert_eq!(parse_time("1430"), Some(StartTime::At(14, 30)));
        assert_eq!(parse_time("9"), Some(StartTime::At(9, 0)));
        assert_eq!(parse_time("25:00"), None);
        assert_eq!(parse_duration("90", 60), 90);
        assert_eq!(parse_duration("45m", 60), 45);
        assert_eq!(parse_duration("1h30", 60), 90);
        assert_eq!(parse_duration("2h", 60), 120);
        assert_eq!(parse_duration("", 60), 60);
        assert_eq!(parse_duration("x", 60), -1);
        assert_eq!(parse_days("2", 1), 2);
        assert_eq!(parse_days("1h", 1), -1);
        let f = Filled { date: "x".into(), start: "".into(), len: "3".into() };
        assert_eq!(form_length("3", false, Some(&f)), 60);
    }

    #[test]
    fn months_and_weeks() {
        assert_eq!(add_months(d(2026, 1, 31), 1), d(2026, 2, 28));
        assert_eq!(add_months(d(2026, 12, 15), 1), d(2027, 1, 15));
        assert_eq!(week_start_of(local(2026, 12, 9, 10, 0), 6), d(2026, 12, 5));
        assert_eq!(week_start_of(local(2026, 12, 9, 10, 0), 1), d(2026, 12, 7));
        assert_eq!(week_title(d(2026, 11, 30)), "Nov 30 – Dec 6, 2026");
        assert_eq!(local_js(2026, 12, 0), d(2026, 12, 31));
    }

    #[test]
    fn rolls_over_midnight() {
        let (old, new) = (d(2026, 12, 6), d(2026, 12, 7));
        assert_eq!(rollover(View::Day, old, old, new, 1), new);
        assert_eq!(rollover(View::Day, d(2026, 12, 20), old, new, 1), d(2026, 12, 20));
        assert_eq!(rollover(View::Week, d(2026, 12, 4), old, new, 1), new); // week changed on Monday
        assert_eq!(rollover(View::Year, d(2026, 3, 1), old, new, 1), d(2026, 3, 1));
        assert_eq!(rollover(View::Year, d(2026, 3, 1), d(2026, 12, 31), d(2027, 1, 1), 1), d(2027, 1, 1));
    }

    #[test]
    fn formats_times() {
        set_hour24(false);
        assert_eq!(fmt_time(local(2026, 1, 1, 14, 30)), "2:30pm");
        assert_eq!(fmt_time(local(2026, 1, 1, 0, 0)), "12am");
    }
}
