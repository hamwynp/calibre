//! Reminder notifications and the tray's "next event" line.

use crate::dates::{add_days, fmt_time, month_short, month0, same_day, start_of_day, weekday, Dt, DAYS};
use crate::types::{CalEvent, Calendar};
use chrono::{Datelike, Timelike};
use std::collections::HashSet;

pub struct DueReminder<'a> {
    pub key: String,
    pub ev: &'a CalEvent,
    pub at: i64,
}

/// Reminders that went off in (from, to]: each event's own popup reminders, or its calendar's
/// defaults. Declined events and hidden calendars don't remind you.
pub fn due_reminders<'a>(events: &'a [CalEvent], calendars: &[Calendar], hidden: &HashSet<String>, from: i64, to: i64) -> Vec<DueReminder<'a>> {
    let mut out = vec![];
    for ev in events {
        if hidden.contains(&ev.calendar_id) || ev.my_response.as_deref() == Some("declined") {
            continue;
        }
        let start = ev.start.timestamp_millis();
        if start < from {
            continue;
        }
        let defaults = calendars.iter().find(|c| c.id == ev.calendar_id).map(|c| c.default_reminders.clone()).unwrap_or_default();
        for m in ev.reminders.clone().unwrap_or(defaults) {
            let at = start - m as i64 * 60_000;
            if at > from && at <= to {
                out.push(DueReminder { key: format!("{}|{start}|{m}", ev.id), ev, at });
            }
        }
    }
    out.sort_by_key(|r| r.at);
    out
}

/// "In 10 min · 3pm – 4pm · Room 4", "Now · ...".
pub fn reminder_body(ev: &CalEvent, now: i64) -> String {
    let left = ((ev.start.timestamp_millis() - now) as f64 / 60_000.0).round() as i64;
    let when = if left <= 0 {
        "Now".to_string()
    } else if left < 60 {
        format!("In {left} min")
    } else if left < 1440 {
        format!("In {} h", (left as f64 / 60.0).round())
    } else {
        format!("In {} days", (left as f64 / 1440.0).round())
    };
    let time = if ev.all_day { "All day".into() } else { format!("{} – {}", fmt_time(ev.start), fmt_time(ev.end)) };
    [Some(when), Some(time), ev.location.clone()].into_iter().flatten().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ")
}

/// The tray's line: the next event that hasn't started yet, today or tomorrow.
pub fn next_line(events: &[CalEvent], hidden: &HashSet<String>, now: Dt) -> String {
    let limit = add_days(start_of_day(now), 2);
    let next = events
        .iter()
        .filter(|e| !e.all_day && !hidden.contains(&e.calendar_id) && e.my_response.as_deref() != Some("declined") && e.start > now && e.start < limit)
        .min_by_key(|e| e.start);
    match next {
        None => "Nothing coming up".into(),
        Some(n) => format!("Next: {} · {}{}", n.title, if n.start.day() != now.day() { "tomorrow " } else { "" }, fmt_time(n.start)),
    }
}

/// "Wed, Dec 2 · 3pm – 4pm", "Fri, Dec 4 – Sun, Dec 6", "Thu, Dec 3 · All day".
pub fn when_text(ev: &CalEvent) -> String {
    let label = |d: Dt| format!("{}, {} {}", DAYS[weekday(d) as usize], month_short(month0(d)), d.day());
    if ev.all_day {
        let last = add_days(ev.end, -1);
        return if same_day(ev.start, last) || last < ev.start { format!("{} · All day", label(ev.start)) } else { format!("{} – {}", label(ev.start), label(last)) };
    }
    let midnight_end = ev.end.hour() == 0 && ev.end.minute() == 0 && same_day(ev.start, add_days(ev.end, -1));
    if same_day(ev.start, ev.end) || midnight_end {
        return format!("{} · {} – {}", label(ev.start), fmt_time(ev.start), fmt_time(ev.end));
    }
    format!("{}, {} – {}, {}", label(ev.start), fmt_time(ev.start), label(ev.end), fmt_time(ev.end))
}

/// 10 -> "10 minutes before", 60 -> "1 hour before", 0 -> "At the start".
pub fn reminder_text(min: u32) -> String {
    if min == 0 {
        return "At the start".into();
    }
    let (u, n) = if min.is_multiple_of(10080) {
        ("week", min / 10080)
    } else if min.is_multiple_of(1440) {
        ("day", min / 1440)
    } else if min.is_multiple_of(60) {
        ("hour", min / 60)
    } else {
        ("minute", min)
    };
    format!("{n} {u}{} before", if n == 1 { "" } else { "s" })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dates::local;

    #[test]
    fn reminders_and_tray_line() {
        crate::dates::set_hour24(false);
        let mut ev = CalEvent::simple("a", "Standup", "c", local(2026, 12, 7, 15, 0), local(2026, 12, 7, 15, 30), false);
        ev.reminders = Some(vec![10]);
        let evs = vec![ev];
        let at = local(2026, 12, 7, 14, 50).timestamp_millis();
        let due = due_reminders(&evs, &[], &HashSet::new(), at - 1000, at);
        assert_eq!(due.len(), 1);
        assert_eq!(reminder_body(&evs[0], at), "In 10 min · 3pm – 3:30pm");
        assert_eq!(next_line(&evs, &HashSet::new(), local(2026, 12, 7, 14, 0)), "Next: Standup · 3pm");
        assert_eq!(next_line(&[], &HashSet::new(), local(2026, 12, 7, 14, 0)), "Nothing coming up");
        assert_eq!(reminder_text(60), "1 hour before");
        assert_eq!(when_text(&evs[0]), "Mon, Dec 7 · 3pm – 3:30pm");
    }
}
