//! One-line quick add ("lunch with Sam fri 1pm for 2h #uni every week"), and the search helpers.

use crate::dates::{add_days, local, local_js, start_of_day, weekday, Dt};
use crate::types::{CalEvent, Calendar, Freq, Recurrence};
use chrono::Datelike;
use regex::Regex;
use std::sync::LazyLock;

#[derive(Debug, Clone)]
pub struct QuickEvent {
    pub title: String,
    pub start: Dt,
    /// Exclusive end (the day after the last day for all-day events).
    pub end: Dt,
    pub all_day: bool,
    /// Text after "#": matched against calendar names by the caller.
    pub calendar: Option<String>,
    pub recurrence: Option<Recurrence>,
}

const WEEKDAYS: [&str; 7] = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"];
const WEEKDAY_WORDS: [&str; 18] = ["sun", "mon", "tue", "wed", "thu", "fri", "sat", "sunday", "monday", "tuesday", "tues", "wednesday", "wednes", "thursday", "thur", "thurs", "friday", "saturday"];
const MONTHS: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
const MONTHS_FULL: [&str; 12] = ["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"];

/// "fri", "friday", "thurs" -> 5; else None.
fn weekday_of(w: &str) -> Option<u32> {
    if w.len() < 3 || !WEEKDAY_WORDS.contains(&w) {
        return None;
    }
    WEEKDAYS.iter().position(|d| w.starts_with(d)).map(|i| i as u32)
}

/// "dec", "december", "sept" -> 11.
fn month_of(w: &str) -> Option<u32> {
    if w.len() < 3 {
        return None;
    }
    let i = MONTHS.iter().position(|m| w.starts_with(m))?;
    (MONTHS_FULL[i].starts_with(w) || w == "sept").then_some(i as u32)
}

macro_rules! re {
    ($name:ident, $pat:expr) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($pat).unwrap());
    };
}
re!(TIME, r"^(\d{1,2})(?::(\d{2}))?(am|pm|a|p)?$");
re!(DAYS_LEN, r"^(\d+)d(?:ays?)?$");
re!(HM_LEN, r"^(?:(\d+(?:\.\d+)?)h(?:rs?|ours?)?)?(?:(\d+)m(?:in(?:s|utes?)?)?)?$");
re!(HMM_LEN, r"^(\d+)h(\d{2})$");
re!(YMD, r"^(\d{4})-(\d{1,2})-(\d{1,2})$");
re!(MD, r"^(\d{1,2})-(\d{1,2})$");
re!(PLUS, r"^\+(\d+)$");
re!(DAYNUM, r"^(\d{1,2})(?:st|nd|rd|th)?$");
re!(RANGE, r"^([\d:]+(?:am|pm|a|p)?)-([\d:]+(?:am|pm|a|p)?)$");
re!(AP_END, r"(am|pm|a|p)$");

/// "1pm", "1:30pm", "13:00", "noon", "midnight" -> minutes after midnight; a bare "5" only if `bare`.
fn time_of(w: &str, bare: bool, pm_hint: bool) -> Option<u32> {
    if w == "noon" {
        return Some(720);
    }
    if w == "midnight" {
        return Some(0);
    }
    let m = TIME.captures(w)?;
    let mut h: u32 = m[1].parse().ok()?;
    let mi: u32 = m.get(2).map(|x| x.as_str().parse().unwrap_or(99)).unwrap_or(0);
    let ap = m.get(3).map(|x| &x.as_str()[..1]);
    if ap.is_none() && m.get(2).is_none() && !bare {
        return None; // a bare number is not a time unless after "at"
    }
    if h > 23 || mi > 59 {
        return None;
    }
    if let Some(ap) = ap {
        if !(1..=12).contains(&h) {
            return None;
        }
        if ap == "p" && h < 12 {
            h += 12;
        }
        if ap == "a" && h == 12 {
            h = 0;
        }
    } else if m.get(2).is_none() && pm_hint && (1..=7).contains(&h) {
        h += 12; // "at 5" means 5pm
    }
    Some(h * 60 + mi)
}

enum Len {
    Min(i64),
    Days(i64),
}

/// "2h", "90m", "1h30", "45min" -> minutes; "3d" -> days.
fn length_of(w: &str) -> Option<Len> {
    if let Some(m) = DAYS_LEN.captures(w) {
        return Some(Len::Days(m[1].parse().ok()?));
    }
    if let Some(m) = HM_LEN.captures(w)
        && (m.get(1).is_some() || m.get(2).is_some())
    {
        let h: f64 = m.get(1).map(|x| x.as_str().parse().unwrap_or(0.0)).unwrap_or(0.0);
        let mi: f64 = m.get(2).map(|x| x.as_str().parse().unwrap_or(0.0)).unwrap_or(0.0);
        return Some(Len::Min((h * 60.0 + mi).round() as i64));
    }
    if let Some(m) = HMM_LEN.captures(w) {
        return Some(Len::Min(m[1].parse::<i64>().ok()? * 60 + m[2].parse::<i64>().ok()?));
    }
    None
}

fn unit_min(u: &str) -> Option<f64> {
    match u {
        "m" | "min" | "mins" | "minute" | "minutes" => Some(1.0),
        "h" | "hr" | "hrs" | "hour" | "hours" => Some(60.0),
        _ => None,
    }
}
fn unit_day(u: &str) -> Option<f64> {
    match u {
        "d" | "day" | "days" => Some(1.0),
        "w" | "week" | "weeks" => Some(7.0),
        _ => None,
    }
}

fn repeat_word(w: &str) -> Option<Recurrence> {
    let (f, n) = match w {
        "daily" => (Freq::Daily, 1),
        "weekly" => (Freq::Weekly, 1),
        "monthly" => (Freq::Monthly, 1),
        "yearly" | "annually" => (Freq::Yearly, 1),
        "biweekly" => (Freq::Weekly, 2),
        "weekdays" => (Freq::Weekdays, 1),
        _ => return None,
    };
    Some(Recurrence::every(f, n))
}

/// month/day this year, or next year if that day has passed.
fn upcoming(today: Dt, month: u32, day: u32) -> Dt {
    let d = local_js(today.year(), month as i32, day as i32);
    if d < today { local_js(today.year() + 1, month as i32, day as i32) } else { d }
}

/// "1", "3pm" -> [13:00, 15:00]: an am/pm on either end applies to a bare other end.
fn range(a: &str, b: &str) -> Option<(u32, u32)> {
    let ap = |s: &str| AP_END.captures(s).map(|m| m[1].to_string()).unwrap_or_default();
    let sa = if !ap(a).is_empty() { ap(a) } else { ap(b) };
    let s = time_of(&format!("{a}{}", if !ap(a).is_empty() || a.contains(':') { "" } else { &sa }), true, false)?;
    let e = time_of(&format!("{b}{}", if !ap(b).is_empty() || b.contains(':') { "" } else { &sa }), true, false)?;
    // "11-1pm": 11am to 1pm
    if ap(a).is_empty() && ap(b) == "pm" && s >= 720 && s > e {
        return Some((s - 720, e));
    }
    Some((s, e))
}

/// Read a quick-add line. Words that set the date, time, length, calendar or repeat are taken out;
/// the rest is the title. With a time and no date it is today; with neither, all day today.
pub fn parse_quick(input: &str, now: Dt) -> QuickEvent {
    let raw: Vec<&str> = input.split_whitespace().collect();
    let words: Vec<String> = raw.iter().map(|w| w.to_lowercase().trim_end_matches([',', '.', ';']).to_string()).collect();
    let mut used = vec![false; raw.len()];
    let today = start_of_day(now);
    let (mut date, mut start_min, mut end_min, mut len_min, mut len_days): (Option<Dt>, Option<u32>, Option<u32>, Option<i64>, Option<i64>) = (None, None, None, None, None);
    let mut all_day = false;
    let mut calendar = None;
    let mut recurrence = None;
    let word = |i: usize| words.get(i).map(String::as_str).unwrap_or("");

    let mut i = 0;
    while i < words.len() {
        if used[i] {
            i += 1;
            continue;
        }
        let mut take = |n: usize| {
            for k in i..(i + n).min(used.len()) {
                used[k] = true;
            }
        };
        let (w, nx, nx2) = (word(i), word(i + 1), word(i + 2));

        if w.starts_with('#') && w.len() > 1 {
            calendar = Some(raw[i][1..].to_string());
            take(1);
        } else if (w == "all" && nx == "day") || w == "allday" || w == "all-day" {
            all_day = true;
            take(if w == "all" { 2 } else { 1 });
        } else if let Some(r) = repeat_word(w) {
            recurrence = Some(r);
            take(1);
        } else if (w == "every" || w == "each") && {
            let n = nx.parse::<u32>().ok();
            let unit = if n.is_some() { nx2 } else { nx };
            let k = n.unwrap_or(if unit == "other" { 2 } else { 1 });
            let u = if unit == "other" { nx2 } else { unit };
            let span = if n.is_some() || unit == "other" { 3 } else { 2 };
            let freq = match u {
                "day" | "days" => Some(Freq::Daily),
                "weekday" | "weekdays" => Some(Freq::Weekdays),
                "week" | "weeks" => Some(Freq::Weekly),
                "month" | "months" => Some(Freq::Monthly),
                "year" | "years" => Some(Freq::Yearly),
                _ => None,
            };
            if let Some(f) = freq {
                recurrence = Some(Recurrence::every(f, if f == Freq::Weekdays { 1 } else { k }));
                take(span);
                true
            } else if let Some(wd) = weekday_of(nx) {
                // "every friday": weekly, starting on the next friday
                recurrence = Some(Recurrence::every(Freq::Weekly, 1));
                date.get_or_insert(add_days(today, ((wd + 7 - weekday(today)) % 7) as i64));
                take(2);
                true
            } else {
                false
            }
        } {
        } else if w == "for" && {
            if let Some(l) = length_of(nx) {
                match l {
                    Len::Min(m) => len_min = Some(m),
                    Len::Days(d) => len_days = Some(d),
                }
                take(2);
                true
            } else if let (Ok(n), true) = (nx.parse::<f64>(), unit_min(nx2).is_some() || unit_day(nx2).is_some()) {
                if let Some(u) = unit_min(nx2) {
                    len_min = Some((n * u).round() as i64);
                } else {
                    len_days = Some((n * unit_day(nx2).unwrap()).round() as i64);
                }
                take(3);
                true
            } else {
                false
            }
        } {
        } else if w == "today" || w == "tonight" {
            date = Some(today);
            if w == "tonight" && start_min.is_none() {
                start_min = Some(20 * 60);
            }
            take(1);
        } else if ["tomorrow", "tmr", "tmrw", "tomorow"].contains(&w) {
            date = Some(add_days(today, 1));
            take(1);
        } else if w == "in" && !nx.is_empty() && nx.bytes().all(|b| b.is_ascii_digit()) && unit_day(nx2).is_some() {
            date = Some(add_days(today, (nx.parse::<f64>().unwrap_or(0.0) * unit_day(nx2).unwrap()) as i64));
            take(3);
        } else if (w == "next" || w == "this" || w == "on") && weekday_of(nx).is_some() {
            // "on fri" / "this fri": the coming one (today if it is friday); "next fri": never today
            let mut d = (weekday_of(nx).unwrap() + 7 - weekday(today)) % 7;
            if w == "next" && d == 0 {
                d = 7;
            }
            date = Some(add_days(today, d as i64));
            take(2);
        } else if let Some(wd) = weekday_of(w) {
            date = Some(add_days(today, ((wd + 7 - weekday(today)) % 7) as i64));
            take(1);
        } else if let Some(m) = YMD.captures(w) {
            date = Some(local_js(m[1].parse().unwrap_or(1970), m[2].parse::<i32>().unwrap_or(1) - 1, m[3].parse().unwrap_or(1)));
            take(1);
        } else if let Some(m) = MD.captures(w).filter(|m| m[1].parse::<u32>().unwrap_or(99) <= 12 && m[2].parse::<u32>().unwrap_or(99) <= 31) {
            date = Some(upcoming(today, m[1].parse::<u32>().unwrap() - 1, m[2].parse().unwrap()));
            take(1);
        } else if let Some(m) = PLUS.captures(w) {
            date = Some(add_days(today, m[1].parse().unwrap_or(0)));
            take(1);
        } else if let (Some(mo), Some(dn)) = (month_of(w), day_num(nx)) {
            date = Some(upcoming(today, mo, dn));
            take(2);
        } else if let (Some(dn), Some(mo)) = (day_num(w), month_of(nx)) {
            date = Some(upcoming(today, mo, dn)); // "8 dec", "8th december"
            take(2);
        } else if let Some((s, e)) = RANGE.captures(w).and_then(|m| range(&m[1], &m[2])) {
            (start_min, end_min) = (Some(s), Some(e));
            take(1);
        } else {
            // "from 1pm to 3pm", "1pm to 3pm", "at 5", "1pm"
            let from = if w == "from" || w == "at" { 1 } else { 0 };
            let a = word(i + from);
            let sep = word(i + from + 1);
            let b = word(i + from + 2);
            if (sep == "to" || sep == "until" || sep == "-") && !b.is_empty()
                && let Some((s, e)) = range(a, b)
            {
                (start_min, end_min) = (Some(s), Some(e));
                take(from + 3);
            } else if let Some(t) = time_of(a, from == 1 && w == "at", w == "at").filter(|_| from == 0 || w == "at") {
                start_min = Some(t);
                take(from + 1);
            }
        }
        i += 1;
    }

    // "at"/"on"/"from" left dangling at the edges of what was taken out
    let mut title_words: Vec<&str> = raw.iter().enumerate().filter(|(i, _)| !used[*i]).map(|(_, w)| *w).collect();
    while title_words.last().is_some_and(|w| ["at", "on", "from", "for", "-"].contains(&w.to_lowercase().as_str())) {
        title_words.pop();
    }
    let title = title_words.join(" ").trim().to_string();

    let day = date.unwrap_or(today);
    let Some(sm) = start_min.filter(|_| !all_day) else {
        return QuickEvent { title, start: day, end: add_days(day, len_days.unwrap_or(1)), all_day: true, calendar, recurrence };
    };
    let start = local(day.year(), day.month(), day.day(), sm / 60, sm % 60);
    let mut minutes = len_min.unwrap_or(len_days.map(|d| d * 1440).unwrap_or(60));
    if let Some(em) = end_min {
        minutes = if em > sm { (em - sm) as i64 } else { (em + 1440 - sm) as i64 };
    }
    QuickEvent { title, start, end: start + chrono::Duration::minutes(minutes), all_day: false, calendar, recurrence }
}

fn day_num(s: &str) -> Option<u32> {
    let m = DAYNUM.captures(s)?;
    m[1].parse::<u32>().ok().filter(|n| (1..=31).contains(n))
}

/// The calendar a "#name" means: an exact name, else the first that starts with it, else one containing it.
pub fn find_calendar<'a>(cals: &'a [Calendar], q: &str) -> Option<&'a Calendar> {
    let s = q.to_lowercase().replace(['-', '_'], " ");
    let name = |c: &Calendar| c.name.to_lowercase();
    cals.iter().find(|c| name(c) == s).or_else(|| cals.iter().find(|c| name(c).starts_with(&s))).or_else(|| cals.iter().find(|c| name(c).contains(&s)))
}

/// Does an event contain every search word (title, place, notes)?
pub fn matches(ev: &CalEvent, words: &[String]) -> bool {
    let text = [Some(ev.title.as_str()), ev.location.as_deref(), ev.description.as_deref()].into_iter().flatten().collect::<Vec<_>>().join(" ").to_lowercase();
    words.iter().all(|w| text.contains(w.as_str()))
}

/// Upcoming first (soonest first), then past ones (latest first); duplicates dropped.
pub fn rank_results(events: Vec<CalEvent>, now: Dt) -> Vec<CalEvent> {
    let mut seen = std::collections::HashSet::new();
    let unique: Vec<CalEvent> = events.into_iter().filter(|e| seen.insert(format!("{}{}", e.id, e.start.timestamp_millis()))).collect();
    let (mut up, mut past): (Vec<_>, Vec<_>) = unique.into_iter().partition(|e| e.end > now);
    up.sort_by_key(|e| e.start);
    past.sort_by_key(|e| std::cmp::Reverse(e.start));
    up.extend(past);
    up
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Timelike;

    fn now() -> Dt {
        local(2026, 12, 5, 10, 0) // Saturday
    }
    fn q(s: &str) -> QuickEvent {
        parse_quick(s, now())
    }
    fn hm(d: Dt) -> String {
        format!("{}/{} {}:{:02}", d.month(), d.day(), d.hour(), d.minute())
    }

    #[test]
    fn weekday_time_length() {
        let e = q("Lunch with Sam fri 1pm for 2h");
        assert_eq!(e.title, "Lunch with Sam");
        assert_eq!(hm(e.start), "12/11 13:00");
        assert_eq!(hm(e.end), "12/11 15:00");
        assert!(!e.all_day);
    }

    #[test]
    fn all_day_today_without_a_time() {
        let e = q("Laundry");
        assert!(e.all_day);
        assert_eq!(hm(e.start), "12/5 0:00");
        assert_eq!(hm(e.end), "12/6 0:00");
    }

    #[test]
    fn time_ranges() {
        assert_eq!(hm(q("Exam tomorrow 9-11am").start), "12/6 9:00");
        assert_eq!(hm(q("Exam tomorrow 9-11am").end), "12/6 11:00");
        assert_eq!(hm(q("Talk 1-3pm").start), "12/5 13:00");
        assert_eq!(hm(q("Shift 11-1pm").start), "12/5 11:00");
        assert_eq!(hm(q("Call from 2pm to 3:30pm").end), "12/5 15:30");
        assert_eq!(hm(q("Party 10pm-1am").end), "12/6 1:00");
        assert_eq!(q("Party 10pm-1am").title, "Party");
    }

    #[test]
    fn at_five_is_afternoon() {
        assert_eq!(hm(q("Gym at 5").start), "12/5 17:00");
        assert_eq!(q("Gym at 5").title, "Gym");
        assert_eq!(q("Read chapter 4").title, "Read chapter 4");
        assert!(q("Read chapter 4").all_day);
    }

    #[test]
    fn dates() {
        assert_eq!(hm(q("Dentist dec 8 10am").start), "12/8 10:00");
        assert_eq!(hm(q("Dentist 8th dec").start), "12/8 0:00");
        assert_eq!(q("Trip 2027-01-03").start.year(), 2027);
        assert_eq!(hm(q("Renew nov 2").start), "11/2 0:00");
        assert_eq!(q("Renew nov 2").start.year(), 2027);
        assert_eq!(hm(q("Call in 3 days").start), "12/8 0:00");
        assert_eq!(hm(q("Brunch sat 11am").start), "12/5 11:00");
        assert_eq!(hm(q("Brunch next sat 11am").start), "12/12 11:00");
    }

    #[test]
    fn calendar_repeat_all_day() {
        let e = q("Signals lecture mon 9am for 90 min #uni every week");
        assert_eq!(e.calendar.as_deref(), Some("uni"));
        assert_eq!(e.recurrence, Some(Recurrence::every(Freq::Weekly, 1)));
        assert_eq!(hm(e.end), "12/7 10:30");
        assert_eq!(e.title, "Signals lecture");
        assert_eq!(q("Standup every weekday 9:30am").recurrence, Some(Recurrence::every(Freq::Weekdays, 1)));
        assert_eq!(q("Payday every 2 weeks").recurrence, Some(Recurrence::every(Freq::Weekly, 2)));
        assert_eq!(q("Conference dec 14 for 3 days").end.day(), 17);
        assert!(q("Holiday tomorrow 3pm all day").all_day);
    }

    #[test]
    fn finds_calendars_and_ranks_results() {
        let cal = |id: &str, name: &str| Calendar { id: id.into(), name: name.into(), color: String::new(), writable: true, default_reminders: vec![] };
        let cals = vec![cal("1", "Personal"), cal("2", "University"), cal("3", "Uni clubs")];
        assert_eq!(find_calendar(&cals, "uni").unwrap().id, "2");
        assert_eq!(find_calendar(&cals, "uni-clubs").unwrap().id, "3");
        assert_eq!(find_calendar(&cals, "sonal").unwrap().id, "1");
        assert!(find_calendar(&cals, "work").is_none());
        let ev = |id: &str, d: u32| CalEvent::simple(id, id, "1", local(2026, 12, d, 9, 0), local(2026, 12, d, 10, 0), false);
        let ids: Vec<String> = rank_results(vec![ev("old", 1), ev("soon", 6), ev("later", 9), ev("recent", 4)], now()).into_iter().map(|e| e.id).collect();
        assert_eq!(ids, ["soon", "later", "recent", "old"]);
    }
}
