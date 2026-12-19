//! What goes where: timed items with side-by-side lanes, the all-day strip, the Tab order, and
//! the list view's rows.

use crate::dates::{add_days, fmt_key, fmt_time, hours_of, month_short, same_day, start_of_day, Dt};
use crate::tasks::{ball_rank, day_balls, tasks_by_day};
use crate::types::{CalEvent, Priority, Task};
use chrono::Timelike;
use std::collections::HashSet;

/// Shown like an all-day event: all-day, or timed and 24 hours or longer.
pub fn in_strip(ev: &CalEvent) -> bool {
    ev.all_day || (ev.end - ev.start).num_milliseconds() >= 86_400_000
}

fn is_date_only(d: Dt) -> bool {
    d.hour() == 0 && d.minute() == 0
}

/// One thing on the time grid: a timed event (index into the events) or a task with a due time.
#[derive(Clone, Debug)]
pub struct TimedItem {
    pub ev: Option<usize>,
    pub task: Option<Priority>,
    pub title: String,
    pub sub: String,
    /// start / end hour within the day
    pub s: f64,
    pub e: f64,
    pub lane: usize,
    pub lanes: usize,
}

pub fn timed_items(events: &[CalEvent], tasks: &[Task], day: Dt, min_len: f64) -> Vec<TimedItem> {
    let ds = start_of_day(day);
    let de = add_days(ds, 1);
    let mut items = vec![];
    for (i, ev) in events.iter().enumerate() {
        if in_strip(ev) || ev.end <= ds || ev.start >= de {
            continue;
        }
        let s = if ev.start < ds { 0.0 } else { hours_of(ev.start) };
        let e = if ev.end >= de { 24.0 } else { hours_of(ev.end) };
        items.push(TimedItem { ev: Some(i), task: None, title: ev.title.clone(), sub: format!("{} – {}", fmt_time(ev.start), fmt_time(ev.end)), s, e: e.max(s + min_len), lane: 0, lanes: 1 });
    }
    for t in tasks {
        let Some(due) = t.due else { continue };
        if is_date_only(due) || due < ds || due >= de {
            continue;
        }
        let s = hours_of(due);
        items.push(TimedItem { ev: None, task: Some(t.priority), title: t.title.clone(), sub: String::new(), s, e: s + min_len, lane: 0, lanes: 1 });
    }
    assign_lanes(&mut items);
    items
}

/// Side-by-side lanes wherever items overlap in time.
fn assign_lanes(items: &mut [TimedItem]) {
    items.sort_by(|a, b| a.s.total_cmp(&b.s).then((b.e - b.s).total_cmp(&(a.e - a.s))));
    let mut cluster: Vec<usize> = vec![];
    let mut lane_ends: Vec<f64> = vec![];
    let mut cluster_end = -1.0;
    for i in 0..items.len() {
        if items[i].s >= cluster_end {
            for &c in &cluster {
                items[c].lanes = lane_ends.len();
            }
            cluster.clear();
            lane_ends.clear();
            cluster_end = -1.0;
        }
        let lane = match lane_ends.iter().position(|end| *end <= items[i].s) {
            Some(l) => l,
            None => {
                lane_ends.push(0.0);
                lane_ends.len() - 1
            }
        };
        lane_ends[lane] = items[i].e;
        items[i].lane = lane;
        cluster.push(i);
        cluster_end = f64::max(cluster_end, items[i].e);
    }
    for &c in &cluster {
        items[c].lanes = lane_ends.len();
    }
}

/// An all-day event, or a task due on a date with no time.
#[derive(Clone, Debug)]
pub struct StripItem {
    pub ev: Option<usize>,
    pub task: Option<Priority>,
    pub title: String,
    rank: u32,
}

pub fn strip_items(events: &[CalEvent], tasks: &[Task], day: Dt) -> Vec<StripItem> {
    let d = start_of_day(day);
    let next = add_days(d, 1);
    let mut out = vec![];
    for (i, ev) in events.iter().enumerate() {
        if !in_strip(ev) || !(ev.start < next && ev.end > d) {
            continue;
        }
        // a long timed event says when it starts and ends on those days
        let title = if ev.all_day {
            ev.title.clone()
        } else if same_day(ev.start, d) {
            format!("{} {}", fmt_time(ev.start), ev.title)
        } else if same_day(ev.end, d) {
            format!("{} (until {})", ev.title, fmt_time(ev.end))
        } else {
            ev.title.clone()
        };
        out.push(StripItem { ev: Some(i), task: None, title, rank: 0 });
    }
    for t in tasks {
        if let Some(due) = t.due
            && is_date_only(due)
            && start_of_day(due) == d
        {
            out.push(StripItem { ev: None, task: Some(t.priority), title: t.title.clone(), rank: 3 - ball_rank(t.priority) });
        }
    }
    // events first, then tasks by priority (high first)
    out.sort_by(|a, b| a.task.is_some().cmp(&b.task.is_some()).then(a.rank.cmp(&b.rank)));
    out
}

/// Identity of an event on a day (multi-day events are separate stops, occurrences have their own start).
pub fn nav_key(ev: &CalEvent, day: Dt) -> String {
    format!("{}|{}|{}", ev.id, ev.start.timestamp_millis(), fmt_key(day))
}

/// One stop of the Tab cursor: an event (index) as drawn on a particular day.
#[derive(Clone, Debug)]
pub struct NavItem {
    pub ev: usize,
    pub day: Dt,
    pub key: String,
}

/// Every event stop in reading order: day by day, all-day events first, then by start time.
pub fn nav_items(events: &[CalEvent], days: &[Dt]) -> Vec<NavItem> {
    let mut out = vec![];
    for &d in days {
        let ds = start_of_day(d);
        let de = add_days(ds, 1);
        let mut today: Vec<usize> = (0..events.len())
            .filter(|&i| {
                let ev = &events[i];
                if ev.all_day { ev.start <= ds && ev.end > ds } else { ev.end > ds && ev.start < de }
            })
            .collect();
        today.sort_by(|&a, &b| in_strip(&events[b]).cmp(&in_strip(&events[a])).then(events[a].start.cmp(&events[b].start)));
        for i in today {
            out.push(NavItem { ev: i, day: ds, key: nav_key(&events[i], ds) });
        }
    }
    out
}

// ---------- list view ----------

/// How many days ahead the list view looks.
pub const LIST_DAYS: i64 = 120;

/// Stable-ish key for an event in the list view (dismiss / select).
pub fn event_key(ev: &CalEvent) -> String {
    format!("c:{}|{}|{}", fmt_key(ev.start), if ev.all_day { String::new() } else { format!("{}:{}", ev.start.hour(), ev.start.minute()) }, ev.title)
}

#[derive(Clone, Debug)]
pub struct ListRow {
    pub key: String,
    pub date: Dt,
    pub title: String,
    pub sub: String,
    /// Index into the events; None for a "N tasks due" row.
    pub ev: Option<usize>,
    /// For a task row: the highest priority due that day.
    pub task_priority: Option<Priority>,
    pub day_key: String,
}

/// "9am – 10:30am", "All day", "All day · until Dec 8", "Until 11am" (started earlier)...
fn row_sub(ev: &CalEvent, today: Dt) -> String {
    if ev.all_day {
        let last = add_days(ev.end, -1);
        if same_day(ev.start, last) || last < ev.start {
            return "All day".into();
        }
        return if same_day(last, today) { "All day · ends today".into() } else { format!("All day · until {} {}", month_short(crate::dates::month0(last)), chrono::Datelike::day(&last)) };
    }
    if ev.start < today {
        return if ev.end <= add_days(today, 1) { format!("Until {}", fmt_time(ev.end)) } else { "Ongoing".into() };
    }
    format!("{} – {}", fmt_time(ev.start), fmt_time(ev.end))
}

/// Upcoming events (still going on today, or later; minus dismissed ones), with a "N tasks due"
/// row for every day in the next LIST_DAYS days that has tasks but no events. An event that began
/// before today is listed under today.
pub fn build_rows(events: &[CalEvent], tasks: &[Task], dismissed: &HashSet<String>, now: Dt) -> Vec<ListRow> {
    let today = start_of_day(now);
    let today_key = fmt_key(today);
    let shown_day = |ev: &CalEvent| if ev.start < today { today } else { start_of_day(ev.start) };
    let mut evs: Vec<usize> = (0..events.len()).filter(|&i| events[i].end > today && !dismissed.contains(&event_key(&events[i]))).collect();
    evs.sort_by(|&a, &b| events[a].start.cmp(&events[b].start).then(events[b].all_day.cmp(&events[a].all_day)));
    let ev_dates: HashSet<String> = evs.iter().map(|&i| fmt_key(shown_day(&events[i]))).collect();
    let max_date = fmt_key(add_days(today, LIST_DAYS));
    let by_day = tasks_by_day(tasks);
    let mut task_keys: Vec<&String> = by_day.keys().filter(|k| !ev_dates.contains(*k) && **k >= today_key && **k <= max_date).collect();
    task_keys.sort();

    let task_row = |k: &String| {
        let ts = &by_day[k];
        let top = ts.iter().copied().reduce(|a, b| if ball_rank(b.priority) > ball_rank(a.priority) { b } else { a }).unwrap();
        let date = start_of_day(top.due.unwrap());
        ListRow {
            key: format!("t:{k}"),
            date,
            title: format!("{} task{} due", ts.len(), if ts.len() == 1 { "" } else { "s" }),
            sub: top.title.clone(),
            ev: None,
            task_priority: day_balls(Some(ts), now).first().map(|b| b.priority),
            day_key: k.clone(),
        }
    };

    let mut out = vec![];
    let mut ti = 0;
    for i in evs {
        let ev = &events[i];
        let day = shown_day(ev);
        let k = fmt_key(day);
        while ti < task_keys.len() && *task_keys[ti] < k {
            out.push(task_row(task_keys[ti]));
            ti += 1;
        }
        out.push(ListRow { key: event_key(ev), date: day, title: ev.title.clone(), sub: row_sub(ev, today), ev: Some(i), task_priority: None, day_key: k });
    }
    while ti < task_keys.len() {
        out.push(task_row(task_keys[ti]));
        ti += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dates::local;

    fn ev(title: &str, s: Dt, e: Dt) -> CalEvent {
        CalEvent::simple(title, title, "c", s, e, false)
    }

    #[test]
    fn overlapping_events_share_the_width() {
        let d = local(2026, 12, 7, 0, 0);
        let evs = vec![
            ev("a", local(2026, 12, 7, 9, 0), local(2026, 12, 7, 11, 0)),
            ev("b", local(2026, 12, 7, 10, 0), local(2026, 12, 7, 12, 0)),
            ev("c", local(2026, 12, 7, 13, 0), local(2026, 12, 7, 14, 0)),
        ];
        let items = timed_items(&evs, &[], d, 0.5);
        let by = |t: &str| items.iter().find(|i| i.title == t).unwrap().clone();
        assert_eq!((by("a").lane, by("a").lanes), (0, 2));
        assert_eq!((by("b").lane, by("b").lanes), (1, 2));
        assert_eq!((by("c").lane, by("c").lanes), (0, 1));
    }

    #[test]
    fn long_events_go_to_the_strip() {
        let d = local(2026, 12, 7, 0, 0);
        let trip = ev("trip", local(2026, 12, 6, 18, 0), local(2026, 12, 8, 12, 0));
        assert!(in_strip(&trip));
        let s = strip_items(std::slice::from_ref(&trip), &[], d);
        assert_eq!(s[0].title, "trip");
        let last = strip_items(&[trip], &[], local(2026, 12, 8, 0, 0));
        assert_eq!(last[0].title, "trip (until 12pm)");
    }

    #[test]
    fn list_rows_put_ongoing_events_under_today_and_fill_task_days() {
        let now = local(2026, 12, 7, 10, 0);
        let evs = vec![ev("ongoing", local(2026, 12, 5, 9, 0), local(2026, 12, 9, 9, 0)), ev("later", local(2026, 12, 10, 9, 0), local(2026, 12, 10, 10, 0))];
        let tasks = vec![Task { id: "1".into(), title: "hw".into(), due: Some(local(2026, 12, 8, 0, 0)), priority: Priority::H }];
        let rows = build_rows(&evs, &tasks, &HashSet::new(), now);
        let titles: Vec<&str> = rows.iter().map(|r| r.title.as_str()).collect();
        assert_eq!(titles, ["ongoing", "1 task due", "later"]);
        assert_eq!(rows[0].sub, "Ongoing");
        assert_eq!(rows[0].day_key, "2026-12-07");
    }

    #[test]
    fn tab_order_is_day_by_day_long_first() {
        let d = local(2026, 12, 7, 0, 0);
        let evs = vec![ev("late", local(2026, 12, 7, 15, 0), local(2026, 12, 7, 16, 0)), CalEvent::simple("ad", "ad", "c", d, add_days(d, 1), true), ev("early", local(2026, 12, 7, 9, 0), local(2026, 12, 7, 10, 0))];
        let order: Vec<&str> = nav_items(&evs, &[d]).iter().map(|n| evs[n.ev].title.as_str()).collect();
        assert_eq!(order, ["ad", "early", "late"]);
    }
}
