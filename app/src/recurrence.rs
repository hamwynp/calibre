//! Repeat rules: the Repeat list, RRULE lines for Google, and reading them back.

use crate::dates::{local, start_of_day, weekday, Dt};
use crate::types::{Freq, ParsedRule, Recurrence};
use chrono::{Datelike, TimeZone, Utc};

pub struct RepeatOption {
    pub label: &'static str,
    pub rec: Option<(Freq, u32)>,
}

pub const REPEAT_OPTIONS: [RepeatOption; 7] = [
    RepeatOption { label: "Does not repeat", rec: None },
    RepeatOption { label: "Every day", rec: Some((Freq::Daily, 1)) },
    RepeatOption { label: "Every weekday (Mon–Fri)", rec: Some((Freq::Weekdays, 1)) },
    RepeatOption { label: "Every week", rec: Some((Freq::Weekly, 1)) },
    RepeatOption { label: "Every 2 weeks", rec: Some((Freq::Weekly, 2)) },
    RepeatOption { label: "Every month", rec: Some((Freq::Monthly, 1)) },
    RepeatOption { label: "Every year", rec: Some((Freq::Yearly, 1)) },
];

/// Index in REPEAT_OPTIONS of a rule (0 = does not repeat, or not in the list).
pub fn repeat_index(rec: Option<&Recurrence>) -> usize {
    rec.and_then(|r| REPEAT_OPTIONS.iter().position(|o| o.rec == Some((r.freq, r.interval)))).unwrap_or(0)
}

/// RFC 5545 RRULE (what Google expects), e.g. "RRULE:FREQ=WEEKLY;COUNT=10". For timed events an
/// UNTIL date is the end of that local day, in UTC.
pub fn to_rrule(rec: &Recurrence, all_day: bool) -> String {
    let mut parts: Vec<String> = vec![];
    if rec.freq == Freq::Weekdays {
        parts.push("FREQ=WEEKLY".into());
        parts.push("BYDAY=MO,TU,WE,TH,FR".into());
    } else {
        parts.push(format!("FREQ={}", freq_name(rec.freq)));
        if rec.interval > 1 {
            parts.push(format!("INTERVAL={}", rec.interval));
        }
    }
    if let Some(c) = rec.count.filter(|c| *c > 0) {
        parts.push(format!("COUNT={c}"));
    } else if let Some(u) = rec.until {
        if all_day {
            parts.push(format!("UNTIL={:04}{:02}{:02}", u.year(), u.month(), u.day()));
        } else {
            let e = local(u.year(), u.month(), u.day(), 23, 59).with_timezone(&Utc) + chrono::Duration::seconds(59);
            parts.push(format!("UNTIL={}", e.format("%Y%m%dT%H%M%SZ")));
        }
    }
    format!("RRULE:{}", parts.join(";"))
}

fn freq_name(f: Freq) -> &'static str {
    match f {
        Freq::Daily => "DAILY",
        Freq::Weekdays | Freq::Weekly => "WEEKLY",
        Freq::Monthly => "MONTHLY",
        Freq::Yearly => "YEARLY",
    }
}

/// RRULE `UNTIL` ("20261231" or "20261231T205959Z") -> the local day it falls on.
fn parse_until(v: &str) -> Option<Dt> {
    let num = |a: usize, b: usize| v.get(a..b).filter(|s| s.bytes().all(|c| c.is_ascii_digit())).and_then(|s| s.parse::<u32>().ok());
    let (y, m, d) = (num(0, 4)? as i32, num(4, 6)?, num(6, 8)?);
    if v.len() == 8 {
        return Some(local(y, m, d, 0, 0));
    }
    if v.as_bytes().get(8) != Some(&b'T') {
        return None;
    }
    let (h, mi, s) = (num(9, 11)?, num(11, 13)?, num(13, 15)?);
    let t = Utc.with_ymd_and_hms(y, m, d, h, mi, s).single()?.with_timezone(&chrono::Local);
    Some(start_of_day(t))
}

const DAY_CODES: [&str; 7] = ["SU", "MO", "TU", "WE", "TH", "FR", "SA"];

/// Read an RRULE line back. Rules calibre cannot represent exactly come back `exotic`.
/// `start` is the series' first start: a weekly BYDAY of that same weekday is plain weekly.
pub fn parse_rrule(line: Option<&str>, start: Dt) -> ParsedRule {
    let Some(line) = line.filter(|l| !l.is_empty()) else { return ParsedRule { rec: None, exotic: false } };
    let body = line.strip_prefix("RRULE:").or_else(|| line.strip_prefix("rrule:")).unwrap_or(line);
    let kv: Vec<(String, String)> = body
        .split(';')
        .filter_map(|p| p.split_once('=').map(|(k, v)| (k.to_uppercase(), v.to_uppercase())))
        .collect();
    let get = |k: &str| kv.iter().find(|(a, _)| a == k).map(|(_, v)| v.as_str());
    let freq = match get("FREQ") {
        Some("DAILY") => Freq::Daily,
        Some("WEEKLY") => Freq::Weekly,
        Some("MONTHLY") => Freq::Monthly,
        Some("YEARLY") => Freq::Yearly,
        _ => return ParsedRule { rec: None, exotic: true },
    };
    let interval = get("INTERVAL").and_then(|v| v.parse::<u32>().ok()).filter(|n| *n >= 1).unwrap_or(1);
    let mut rec = Recurrence::every(freq, interval);
    let mut exotic = kv.iter().any(|(k, _)| !["FREQ", "INTERVAL", "COUNT", "UNTIL", "BYDAY", "WKST"].contains(&k.as_str()));
    if let Some(by) = get("BYDAY") {
        if freq == Freq::Weekly && by == "MO,TU,WE,TH,FR" && interval == 1 {
            rec.freq = Freq::Weekdays;
        } else if !(freq == Freq::Weekly && by == DAY_CODES[weekday(start) as usize]) {
            exotic = true;
        }
    }
    if let Some(c) = get("COUNT") {
        rec.count = c.parse().ok().filter(|n| *n > 0);
    }
    if let Some(u) = get("UNTIL") {
        match parse_until(u) {
            Some(d) => rec.until = Some(d),
            None => exotic = true,
        }
    }
    if !REPEAT_OPTIONS.iter().any(|o| o.rec == Some((rec.freq, rec.interval))) {
        exotic = true;
    }
    ParsedRule { rec: Some(rec), exotic }
}

/// "Every 3 days" style text for a rule not in the list.
#[allow(dead_code)]
pub fn rule_text(rec: &Recurrence) -> String {
    if let Some(o) = REPEAT_OPTIONS.iter().find(|o| o.rec == Some((rec.freq, rec.interval))) {
        return o.label.into();
    }
    let unit = match rec.freq {
        Freq::Daily => "day",
        Freq::Weekdays => "weekday",
        Freq::Weekly => "week",
        Freq::Monthly => "month",
        Freq::Yearly => "year",
    };
    format!("Every {} {unit}s", rec.interval)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_rules() {
        let mut r = Recurrence::every(Freq::Weekly, 2);
        assert_eq!(to_rrule(&r, false), "RRULE:FREQ=WEEKLY;INTERVAL=2");
        r.count = Some(10);
        assert_eq!(to_rrule(&r, false), "RRULE:FREQ=WEEKLY;INTERVAL=2;COUNT=10");
        let w = Recurrence::every(Freq::Weekdays, 1);
        assert_eq!(to_rrule(&w, true), "RRULE:FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR");
        let u = Recurrence { until: Some(local(2026, 12, 31, 0, 0)), ..Recurrence::every(Freq::Daily, 1) };
        assert_eq!(to_rrule(&u, true), "RRULE:FREQ=DAILY;UNTIL=20261231");
    }

    #[test]
    fn reads_rules_back() {
        let start = local(2026, 12, 7, 9, 0); // a Monday
        assert_eq!(parse_rrule(Some("RRULE:FREQ=WEEKLY;BYDAY=MO"), start), ParsedRule { rec: Some(Recurrence::every(Freq::Weekly, 1)), exotic: false });
        assert_eq!(parse_rrule(Some("RRULE:FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR"), start).rec.unwrap().freq, Freq::Weekdays);
        assert!(parse_rrule(Some("RRULE:FREQ=DAILY;INTERVAL=3"), start).exotic);
        assert!(parse_rrule(Some("RRULE:FREQ=MONTHLY;BYMONTHDAY=7"), start).exotic);
        let r = parse_rrule(Some("RRULE:FREQ=DAILY;UNTIL=20261231"), start).rec.unwrap();
        assert_eq!(r.until, Some(local(2026, 12, 31, 0, 0)));
        assert_eq!(parse_rrule(None, start), ParsedRule { rec: None, exotic: false });
    }
}
