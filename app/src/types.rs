//! The data the app works with. Serialized in the same shape the TypeScript app stored, so its
//! cache and offline queue carry over.

use crate::dates::Dt;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Calendar {
    pub id: String,
    pub name: String,
    pub color: String,
    /// false for read-only calendars (holidays, subscribed...).
    pub writable: bool,
    /// Minutes before the start of the calendar's default reminders.
    #[serde(default)]
    pub default_reminders: Vec<u32>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Attendee {
    pub email: String,
    #[serde(default)]
    pub name: Option<String>,
    /// accepted, declined, tentative or needsAction
    pub response: String,
    #[serde(rename = "self", default)]
    pub is_self: bool,
    #[serde(default)]
    pub organizer: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CalEvent {
    pub id: String,
    pub title: String,
    pub calendar_id: String,
    pub start: Dt,
    /// For all-day events `end` is exclusive (the day after the last day).
    pub end: Dt,
    pub all_day: bool,
    /// One occurrence of a repeating event.
    #[serde(default)]
    pub recurring: bool,
    /// The provider's own id for this event (Google: without the calendar prefix).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event_id: Option<String>,
    /// For an occurrence of a repeating event: the id of the whole series.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub series_id: Option<String>,
    #[serde(default)]
    pub location: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub meet_url: Option<String>,
    #[serde(default)]
    pub html_link: Option<String>,
    #[serde(default)]
    pub color_id: Option<String>,
    #[serde(default)]
    pub transparent: bool,
    /// Popup reminders, minutes before; None = the calendar's defaults.
    #[serde(default)]
    pub reminders: Option<Vec<u32>>,
    #[serde(default)]
    pub attendees: Vec<Attendee>,
    /// Your answer when you are a guest.
    #[serde(default)]
    pub my_response: Option<String>,
    /// You organize it (or it has no other organizer).
    #[serde(default = "yes")]
    pub organizer_self: bool,
    /// Not yet saved to the provider (made offline).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pending: bool,
}

fn yes() -> bool {
    true
}

impl CalEvent {
    pub fn simple(id: &str, title: &str, calendar_id: &str, start: Dt, end: Dt, all_day: bool) -> Self {
        CalEvent {
            id: id.into(),
            title: title.into(),
            calendar_id: calendar_id.into(),
            start,
            end,
            all_day,
            recurring: false,
            event_id: Some(id.into()),
            series_id: None,
            location: None,
            description: None,
            meet_url: None,
            html_link: None,
            color_id: None,
            transparent: false,
            reminders: None,
            attendees: vec![],
            my_response: None,
            organizer_self: true,
            pending: false,
        }
    }
}

/// What an event has besides its times; also what the form can set. `None` = leave alone.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Extras {
    pub location: Option<Option<String>>,
    pub description: Option<Option<String>>,
    /// Google event color "1".."11"; Some(None) = the calendar's color.
    pub color_id: Option<Option<String>>,
    pub transparent: Option<bool>,
    /// Some(None) = the calendar's defaults.
    pub reminders: Option<Option<Vec<u32>>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Freq {
    Daily,
    Weekdays,
    Weekly,
    Monthly,
    Yearly,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Recurrence {
    pub freq: Freq,
    /// Repeat every N days/weeks/months/years (ignored for weekdays).
    pub interval: u32,
    /// Last day (inclusive) an occurrence may start on.
    pub until: Option<Dt>,
    /// Total number of occurrences.
    pub count: Option<u32>,
}

impl Recurrence {
    pub fn every(freq: Freq, interval: u32) -> Self {
        Recurrence { freq, interval, until: None, count: None }
    }
}

#[derive(Clone, Debug)]
pub struct NewEvent {
    pub title: String,
    pub calendar_id: String,
    pub start: Dt,
    pub end: Dt,
    pub all_day: bool,
    pub recurrence: Option<Recurrence>,
    pub extras: Extras,
}

/// A repeat rule as read back from the provider.
#[derive(Clone, Debug, PartialEq)]
pub struct ParsedRule {
    pub rec: Option<Recurrence>,
    /// Parts calibre can't show (every 3 days, BYMONTHDAY...): kept unless changed.
    pub exotic: bool,
}

/// One event's times, as the edit form needs them.
#[derive(Clone, Debug)]
pub struct EventTimes {
    pub start: Dt,
    pub end: Dt,
    pub all_day: bool,
    pub start_zone: Option<String>,
    pub end_zone: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Series {
    pub times: EventTimes,
    pub id: String,
    pub rule: ParsedRule,
}

/// What the edit form needs to know about an event.
#[derive(Clone, Debug)]
pub struct EditSource {
    pub one: EventTimes,
    /// Present when the event repeats: the whole series.
    pub series: Option<Series>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    One,
    All,
}

#[derive(Clone, Debug)]
pub enum RecurrencePatch {
    Keep,
    Set(Option<Recurrence>),
}

#[derive(Clone, Debug)]
pub struct EditPatch {
    pub title: String,
    /// The calendar the event should be on (differs from its current one = move it).
    pub calendar_id: String,
    pub start: Dt,
    pub end: Dt,
    pub all_day: bool,
    /// False when date, start and length were left as they were: the times are then not sent.
    pub times_changed: bool,
    pub recurrence: RecurrencePatch,
    /// Only the details that changed.
    pub extras: Extras,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Priority {
    H,
    M,
    L,
    None,
}

/// A pending Taskwarrior task (read-only here).
#[derive(Clone, Debug, PartialEq)]
pub struct Task {
    pub id: String,
    pub title: String,
    pub due: Option<Dt>,
    pub priority: Priority,
}

/// How up to date the data on screen is.
#[derive(Clone, Debug, Default)]
pub struct SyncStatus {
    pub synced_at: Option<i64>,
    pub error: Option<String>,
    /// Names of calendars that could not be loaded.
    pub failed: Vec<String>,
}
