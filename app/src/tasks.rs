//! Taskwarrior integration (optional): pending tasks via `task export`. Finished tasks are never
//! read: they just disappear from the calendar.

use crate::dates::{add_days, fmt_key, Dt};
use crate::types::{CalEvent, Priority, Task};
use chrono::{TimeZone, Utc};
use std::collections::HashMap;
use std::process::{Command, Stdio};

/// Where to look for `task`. Apps started from the macOS Dock get a minimal PATH that leaves out
/// Homebrew and MacPorts, so their usual places are tried after the PATH.
const CANDIDATES: &[&str] = &["task", "/opt/homebrew/bin/task", "/usr/local/bin/task", "/opt/local/bin/task"];

fn export(program: &str) -> Option<String> {
    let mut cmd = Command::new(program);
    cmd.args(["rc.confirmation=off", "rc.hooks=off", "status:pending", "export"])
        // never wait on a question (a first run asks whether to create ~/.taskrc)
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // no console window flashing up
    }
    let out = cmd.output().ok()?;
    (out.status.success() && !out.stdout.is_empty()).then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Taskwarrior stamp like 20260728T200000Z (UTC) -> local time.
fn parse_due(s: &str) -> Option<Dt> {
    if s.len() < 15 {
        return None;
    }
    let n = |a: usize, b: usize| s.get(a..b)?.parse::<u32>().ok();
    Some(Utc.with_ymd_and_hms(n(0, 4)? as i32, n(4, 6)?, n(6, 8)?, n(9, 11)?, n(11, 13)?, 0).single()?.with_timezone(&chrono::Local))
}

/// Pending tasks (blocking: run it off the UI thread). Taskwarrior missing = no tasks.
pub fn load_tasks() -> Vec<Task> {
    let Some(text) = CANDIDATES.iter().find_map(|p| export(p)) else { return vec![] };
    let Ok(raw) = serde_json::from_str::<Vec<serde_json::Value>>(&text) else { return vec![] };
    raw.iter()
        .map(|t| Task {
            id: t["uuid"].as_str().unwrap_or_default().into(),
            title: t["description"].as_str().unwrap_or_default().into(),
            due: t["due"].as_str().and_then(parse_due),
            priority: match t["priority"].as_str() {
                Some("H") => Priority::H,
                Some("M") => Priority::M,
                Some("L") => Priority::L,
                _ => Priority::None,
            },
        })
        .collect()
}

pub fn demo_tasks(today: Dt) -> Vec<Task> {
    let at = |n: i64, h: u32, m: u32| {
        let d = add_days(today, n);
        crate::dates::local(chrono::Datelike::year(&d), chrono::Datelike::month(&d), chrono::Datelike::day(&d), h, m)
    };
    let t = |id: &str, title: &str, due: Dt, priority| Task { id: id.into(), title: title.into(), due: Some(due), priority };
    vec![
        t("t1", "Submit lab report", at(1, 0, 0), Priority::H),
        t("t2", "Buy groceries", at(1, 0, 0), Priority::M),
        t("t3", "Email advisor", at(1, 0, 0), Priority::None),
        t("t4", "Call mom", at(2, 17, 30), Priority::L),
        t("t5", "Renew library books", at(-1, 0, 0), Priority::M),
        t("t6", "Read chapter 4", at(5, 0, 0), Priority::L),
    ]
}

pub fn ball_rank(p: Priority) -> u32 {
    match p {
        Priority::H => 3,
        Priority::M => 2,
        Priority::L => 1,
        Priority::None => 0,
    }
}

/// The sync strikes a finished task's title through with this combining character.
const STRIKE: char = '\u{0336}';

/// How to draw an event of the synced "Tasks" calendar: a pending task is drawn as a task, so its
/// event is dropped (None); so is a finished one (its title is struck through). Other events are
/// kept as they are.
pub fn keep_task_event(ev: &CalEvent, tasks_calendar: Option<&str>, tasks: &[Task]) -> bool {
    if Some(ev.calendar_id.as_str()) != tasks_calendar {
        return true;
    }
    if ev.title.contains(STRIKE) {
        return false;
    }
    let title = ev.title.trim();
    // the deadline is the all-day event's day, or the end of the timed one
    !tasks.iter().any(|t| {
        t.due.is_some_and(|due| {
            t.title.trim() == title && if ev.all_day { fmt_key(due) == fmt_key(add_days(ev.end, -1)) } else { due == ev.end }
        })
    })
}

/// dayKey -> tasks due that day.
pub fn tasks_by_day(tasks: &[Task]) -> HashMap<String, Vec<&Task>> {
    let mut m: HashMap<String, Vec<&Task>> = HashMap::new();
    for t in tasks {
        if let Some(d) = t.due {
            m.entry(fmt_key(d)).or_default().push(t);
        }
    }
    m
}

#[derive(Clone, Debug, PartialEq)]
pub struct Ball {
    pub rank: u32,
    pub priority: Priority,
    pub overdue: bool,
}

/// Distinct priority balls for a day, high -> low; `overdue` marks a rank with past-due tasks.
pub fn day_balls(tasks: Option<&Vec<&Task>>, now: Dt) -> Vec<Ball> {
    let mut balls: Vec<Ball> = vec![];
    for t in tasks.map(|v| v.as_slice()).unwrap_or(&[]) {
        let rank = ball_rank(t.priority);
        let od = t.due.is_some_and(|d| now > d);
        match balls.iter_mut().find(|b| b.rank == rank) {
            Some(b) => b.overdue |= od,
            None => balls.push(Ball { rank, priority: t.priority, overdue: od }),
        }
    }
    balls.sort_by_key(|a| std::cmp::Reverse(a.rank));
    balls
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dates::local;

    #[test]
    fn synced_task_copies() {
        let tasks = vec![
            Task { id: "1".into(), title: "ml hw3".into(), due: Some(local(2026, 12, 11, 0, 0)), priority: Priority::H },
            Task { id: "2".into(), title: "call".into(), due: Some(local(2026, 12, 11, 15, 0)), priority: Priority::None },
        ];
        let day = CalEvent::simple("e", "ml hw3", "t", local(2026, 12, 11, 0, 0), local(2026, 12, 12, 0, 0), true);
        // dropped while the task is pending, only in the Tasks calendar and on its deadline
        assert!(!keep_task_event(&day, Some("t"), &tasks));
        let call = CalEvent::simple("e", "call", "t", local(2026, 12, 11, 14, 30), local(2026, 12, 11, 15, 0), false);
        assert!(!keep_task_event(&call, Some("t"), &tasks));
        assert!(keep_task_event(&CalEvent { calendar_id: "other".into(), ..day.clone() }, Some("t"), &tasks));
        let other_day = CalEvent::simple("e", "ml hw3", "t", local(2026, 12, 12, 0, 0), local(2026, 12, 13, 0, 0), true);
        assert!(keep_task_event(&other_day, Some("t"), &tasks));
        // removed once finished (struck through by the sync)
        let struck = CalEvent { title: "ml hw3".chars().flat_map(|c| [c, STRIKE]).collect(), ..day.clone() };
        assert!(!keep_task_event(&struck, Some("t"), &[]));
        assert!(keep_task_event(&CalEvent { calendar_id: "other".into(), ..struck }, Some("t"), &[]));
    }

    #[test]
    fn parses_due() {
        let d = parse_due("20260728T200000Z").unwrap();
        assert_eq!(d.with_timezone(&Utc).to_rfc3339(), "2026-07-28T20:00:00+00:00");
    }
}
