//! The calendar provider: Google via `google_api`, with a padded window of events cached on disk
//! and served at once (stale-while-revalidate, asking only for what changed), and changes made
//! offline queued and sent in order at the next fetch.
//!
//! Rules that protect the cache: it is only replaced by a successful fetch made with a real
//! calendar list; a calendar that fails to load keeps its older events; and a fetch that started
//! before a newer one (or before a change you made) never overwrites it.
//!
//! Everything here runs on the UI thread (`slint::spawn_local`); network I/O is driven by tokio
//! through `async_compat`. State lives in a RefCell that is never borrowed across an `.await`.

use crate::dates::{add_days, fmt_key, from_ms, local, Dt};
use crate::google_api::{self, AppHandle, GoogleState, OFFLINE, SIGN_IN};
use crate::recurrence::{parse_rrule, to_rrule};
use crate::store::Store;
use crate::types::*;
use chrono::{DateTime, Datelike, Timelike};
use futures::future::LocalBoxFuture;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

const SNAPSHOT: &str = "calibre.google.snapshot";
const CALENDARS: &str = "calibre.google.calendars";
const QUEUE: &str = "calibre.google.queue";
pub const FRESH_MS: i64 = 2 * 60_000;
/// Background refreshes only ask for what changed; a full fetch is done at least this often.
pub const FULL_MS: i64 = 15 * 60_000;
/// Allowance for the difference between this computer's clock and Google's.
const SKEW_MS: i64 = 5 * 60_000;
const PAD_DAYS: i64 = 45;

pub fn is_offline(e: &str) -> bool {
    e.starts_with(OFFLINE)
}
/// The error as the user should see it (without the OFFLINE marker).
pub fn clean(e: String) -> String {
    e.strip_prefix(OFFLINE).map(str::to_string).unwrap_or(e)
}
pub fn is_sign_in(e: &str) -> bool {
    e.starts_with(SIGN_IN)
}

/// Where commands go: Google, the in-memory demo, or a test double.
pub trait Backend {
    fn call<'a>(&'a self, command: &'a str, args: Value) -> LocalBoxFuture<'a, Result<Value, String>>;
}

pub struct GoogleBackend {
    pub dir: AppHandle,
    pub st: GoogleState,
}

fn arg<T: serde::de::DeserializeOwned>(args: &Value, k: &str) -> Result<T, String> {
    serde_json::from_value(args[k].clone()).map_err(|e| format!("bad argument {k}: {e}"))
}
fn val<T: Serialize>(v: T) -> Result<Value, String> {
    serde_json::to_value(v).map_err(|e| e.to_string())
}

impl Backend for GoogleBackend {
    fn call<'a>(&'a self, command: &'a str, a: Value) -> LocalBoxFuture<'a, Result<Value, String>> {
        use google_api::*;
        let (dir, st) = (&self.dir, &self.st);
        Box::pin(async move {
            match command {
                "google_signed_in" => val(google_signed_in(dir)),
                "google_sign_in" => val(google_sign_in(dir, st).await?),
                "google_sign_in_cancel" => {
                    google_sign_in_cancel(st);
                    val(())
                },
                "google_sign_out" => val(google_sign_out(dir, st).await?),
                "google_calendars" => val(google_calendars(dir, st).await?),
                "google_events" => val(google_events(dir, st, arg(&a, "timeMin")?, arg(&a, "timeMax")?, arg(&a, "calendarIds")?, arg(&a, "updatedMin")?).await?),
                "google_create" => val(google_create(dir, st, arg(&a, "args")?).await?),
                "google_event_detail" => val(google_event_detail(dir, st, arg(&a, "calendarId")?, arg(&a, "eventId")?).await?),
                "google_update" => val(google_update(dir, st, arg(&a, "args")?).await?),
                "google_move" => val(google_move(dir, st, arg(&a, "calendarId")?, arg(&a, "eventId")?, arg(&a, "destination")?).await?),
                "google_rsvp" => val(google_rsvp(dir, st, arg(&a, "calendarId")?, arg(&a, "eventId")?, arg(&a, "response")?).await?),
                "google_search" => val(google_search(dir, st, arg(&a, "query")?, arg(&a, "timeMin")?, arg(&a, "timeMax")?, arg(&a, "calendarIds")?).await?),
                "google_delete" => val(google_delete(dir, st, arg(&a, "calendarId")?, arg(&a, "eventId")?).await?),
                other => Err(format!("unknown command {other}")),
            }
        })
    }
}

// ---------- what the backend answers with ----------

#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
struct EventDto {
    id: String,
    #[serde(default)]
    title: String,
    calendar_id: String,
    #[serde(default)]
    start: String,
    #[serde(default)]
    end: String,
    #[serde(default)]
    all_day: bool,
    #[serde(default)]
    recurring: bool,
    #[serde(default)]
    recurring_event_id: Option<String>,
    #[serde(default)]
    cancelled: bool,
    #[serde(default)]
    location: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    meet_url: Option<String>,
    #[serde(default)]
    html_link: Option<String>,
    #[serde(default)]
    color_id: Option<String>,
    #[serde(default)]
    transparent: bool,
    #[serde(default)]
    reminders: Option<Vec<u32>>,
    #[serde(default)]
    attendees: Vec<Attendee>,
    #[serde(default)]
    my_response: Option<String>,
    #[serde(default = "yes")]
    organizer_self: bool,
}
fn yes() -> bool {
    true
}

#[derive(Deserialize)]
struct FailedDto {
    #[serde(rename = "calendarId")]
    calendar_id: String,
}
#[derive(Deserialize)]
struct EventsDto {
    events: Vec<EventDto>,
    #[serde(default)]
    failed: Vec<FailedDto>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TimesDto {
    start: String,
    end: String,
    all_day: bool,
    #[serde(default)]
    start_time_zone: Option<String>,
    #[serde(default)]
    end_time_zone: Option<String>,
}
#[derive(Deserialize)]
struct SeriesDto {
    id: String,
    #[serde(flatten)]
    times: TimesDto,
    #[serde(default)]
    recurrence: Option<String>,
}
#[derive(Deserialize)]
struct DetailDto {
    #[serde(flatten)]
    times: TimesDto,
    #[serde(default)]
    series: Option<SeriesDto>,
}

/// "2026-11-23" -> local midnight; RFC 3339 -> the instant.
fn parse_time(s: &str, all_day: bool) -> Dt {
    if all_day {
        let p: Vec<i64> = s.split('-').map(|x| x.parse().unwrap_or(1)).collect();
        if p.len() == 3 {
            return local(p[0] as i32, p[1] as u32, p[2] as u32, 0, 0);
        }
    }
    DateTime::parse_from_rfc3339(s).map(|d| d.with_timezone(&chrono::Local)).unwrap_or_else(|_| crate::dates::now())
}

fn to_event(d: EventDto) -> CalEvent {
    CalEvent {
        id: format!("{}:{}", d.calendar_id, d.id),
        start: parse_time(&d.start, d.all_day),
        end: parse_time(&d.end, d.all_day),
        title: d.title,
        calendar_id: d.calendar_id,
        all_day: d.all_day,
        recurring: d.recurring,
        event_id: Some(d.id),
        series_id: d.recurring_event_id,
        location: d.location,
        description: d.description,
        meet_url: d.meet_url,
        html_link: d.html_link,
        color_id: d.color_id,
        transparent: d.transparent,
        reminders: d.reminders,
        attendees: d.attendees,
        my_response: d.my_response,
        organizer_self: d.organizer_self,
        pending: false,
    }
}

fn to_times(d: &TimesDto) -> EventTimes {
    EventTimes { start: parse_time(&d.start, d.all_day), end: parse_time(&d.end, d.all_day), all_day: d.all_day, start_zone: d.start_time_zone.clone(), end_zone: d.end_time_zone.clone() }
}

/// Local wall-clock time Google takes alongside a timeZone.
fn local_stamp(d: Dt) -> String {
    format!("{}T{:02}:{:02}:00", fmt_key(d), d.hour(), d.minute())
}
/// An exact instant (UTC): lets an edit keep the event's own time zone.
fn instant(d: Dt) -> String {
    d.with_timezone(&chrono::Utc).format("%Y-%m-%dT%H:%M:%SZ").to_string()
}
pub fn local_zone() -> String {
    iana_time_zone::get_timezone().unwrap_or_else(|_| "UTC".into())
}

/// A random event id in the alphabet Google accepts (base32hex).
fn new_event_id() -> String {
    use rand::Rng;
    const ABC: &[u8] = b"0123456789abcdefghijklmnopqrstuv";
    let mut r = rand::thread_rng();
    (0..26).map(|_| ABC[r.gen_range(0..32)] as char).collect()
}

fn overlapping(events: &[CalEvent], from: Dt, to: Dt) -> Vec<CalEvent> {
    events.iter().filter(|e| e.end > from && e.start < to).cloned().collect()
}

/// The details part of a create / update call (only what is set).
fn extras_args(x: &Extras) -> Map<String, Value> {
    let mut out = Map::new();
    if let Some(v) = &x.location {
        out.insert("location".into(), json!(v.clone().unwrap_or_default()));
    }
    if let Some(v) = &x.description {
        out.insert("description".into(), json!(v.clone().unwrap_or_default()));
    }
    if let Some(v) = &x.color_id {
        out.insert("colorId".into(), json!(v.clone().unwrap_or_default()));
    }
    if let Some(v) = x.transparent {
        out.insert("transparent".into(), json!(v));
    }
    match &x.reminders {
        Some(None) => {
            out.insert("useDefaultReminders".into(), json!(true));
        }
        Some(Some(r)) => {
            out.insert("reminders".into(), json!(r));
        }
        None => {}
    }
    out
}

/// The same details as cached event fields (camelCase, as CalEvent serializes).
fn extras_fields(x: &Extras) -> Map<String, Value> {
    let mut out = Map::new();
    if let Some(v) = &x.location {
        out.insert("location".into(), json!(v));
    }
    if let Some(v) = &x.description {
        out.insert("description".into(), json!(v));
    }
    if let Some(v) = &x.color_id {
        out.insert("colorId".into(), json!(v));
    }
    if let Some(v) = x.transparent {
        out.insert("transparent".into(), json!(v));
    }
    if let Some(v) = &x.reminders {
        out.insert("reminders".into(), json!(v));
    }
    out
}

// ---------- the cache ----------

/// The one cached range of events.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Win {
    from: Dt,
    to: Dt,
    #[serde(default, alias = "at")]
    synced_at: i64,
    /// When the whole range was last fetched (not just what changed).
    #[serde(default)]
    full_at: i64,
    events: Vec<CalEvent>,
}

/// Which cached events a queued change touches.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Match {
    calendar_id: String,
    event_id: String,
    /// Every occurrence of the series `event_id`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    series: bool,
}

/// How a queued change shows in the cache until it reaches Google.
#[derive(Clone, Debug, Serialize, Deserialize, Default)]
struct CacheEdit {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    add: Option<CalEvent>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    remove: Option<Match>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    change: Option<Match>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    set: Option<Map<String, Value>>,
}

/// A change made while Google could not be reached, sent at the next chance.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct QueuedOp {
    command: String,
    args: Value,
    /// For messages: the event's title.
    label: String,
    edit: CacheEdit,
}

fn hits(e: &CalEvent, m: &Match) -> bool {
    e.calendar_id == m.calendar_id && (e.event_id.as_deref() == Some(m.event_id.as_str()) || (m.series && e.series_id.as_deref() == Some(m.event_id.as_str())))
}

fn apply_edit(events: &[CalEvent], edit: &CacheEdit) -> Vec<CalEvent> {
    if let Some(add) = &edit.add {
        let mut v: Vec<CalEvent> = events.iter().filter(|e| e.id != add.id).cloned().collect();
        v.push(add.clone());
        return v;
    }
    if let Some(m) = &edit.remove {
        return events.iter().filter(|e| !hits(e, m)).cloned().collect();
    }
    let (Some(m), Some(set)) = (&edit.change, &edit.set) else { return events.to_vec() };
    events
        .iter()
        .map(|e| {
            if !hits(e, m) {
                return e.clone();
            }
            let mut v = serde_json::to_value(e).unwrap_or(Value::Null);
            if let Value::Object(o) = &mut v {
                for (k, x) in set {
                    o.insert(k.clone(), x.clone());
                }
                o.insert("pending".into(), json!(true));
                if let Some(c) = set.get("calendarId").and_then(Value::as_str) {
                    o.insert("id".into(), json!(format!("{c}:{}", e.event_id.clone().unwrap_or_default())));
                }
            }
            serde_json::from_value(v).unwrap_or_else(|_| e.clone())
        })
        .collect()
}

struct State {
    cals: Vec<Calendar>,
    /// When the calendar list was last fetched in this run (0 = only the cached copy).
    cals_at: i64,
    win: Option<Win>,
    /// Number of the latest fetch started, and the oldest number that may no longer be stored.
    seq: u64,
    committed: u64,
    /// Bumped on sign-out, so answers for the old account are dropped.
    session: u64,
    last_attempt: i64,
    background: bool,
    flushing: bool,
    error: Option<String>,
    failed: Vec<String>,
    /// Ids of events whose creation failed, by content: retrying can't make a second copy.
    pending_ids: HashMap<String, String>,
    queue: Vec<QueuedOp>,
    /// Messages about queued changes Google refused, for the app to show once.
    notices: Vec<String>,
}

pub struct Provider {
    pub name: &'static str,
    /// Has a sign-in (Google); the demo doesn't.
    pub has_auth: bool,
    backend: Box<dyn Backend>,
    store: Store,
    now: Box<dyn Fn() -> i64>,
    st: RefCell<State>,
    on_update: RefCell<Option<Rc<dyn Fn()>>>,
}

pub type P = Rc<Provider>;

impl Provider {
    pub fn new(name: &'static str, has_auth: bool, backend: Box<dyn Backend>, store: Store, now: Box<dyn Fn() -> i64>) -> P {
        let cals: Vec<Calendar> = store.get(CALENDARS).unwrap_or_default();
        let win: Option<Win> = store.get::<Win>(SNAPSHOT).map(|mut w| {
            if w.full_at == 0 {
                w.full_at = w.synced_at;
            }
            w
        });
        let queue: Vec<QueuedOp> = store.get(QUEUE).unwrap_or_default();
        Rc::new(Provider {
            name,
            has_auth,
            backend,
            store,
            now,
            st: RefCell::new(State { cals, cals_at: 0, win, seq: 0, committed: 0, session: 0, last_attempt: 0, background: false, flushing: false, error: None, failed: vec![], pending_ids: HashMap::new(), queue, notices: vec![] }),
            on_update: RefCell::new(None),
        })
    }

    async fn invoke(&self, command: &str, args: Value) -> Result<Value, String> {
        self.backend.call(command, args).await
    }

    pub fn on_update(&self, cb: Rc<dyn Fn()>) {
        *self.on_update.borrow_mut() = Some(cb);
    }

    // ---------- sign-in ----------

    pub async fn signed_in(&self) -> bool {
        self.invoke("google_signed_in", json!({})).await.ok().and_then(|v| v.as_bool()).unwrap_or(false)
    }
    pub async fn sign_in(&self) -> Result<(), String> {
        self.invoke("google_sign_in", json!({})).await?;
        let mut s = self.st.borrow_mut();
        s.error = None;
        s.cals_at = 0;
        s.last_attempt = 0;
        Ok(())
    }
    pub async fn cancel_sign_in(&self) {
        let _ = self.invoke("google_sign_in_cancel", json!({})).await;
    }
    pub async fn sign_out(&self) -> Result<(), String> {
        self.invoke("google_sign_out", json!({})).await?;
        {
            let mut s = self.st.borrow_mut();
            s.session += 1;
            s.seq += 1;
            s.committed = s.seq;
            s.win = None;
            s.cals.clear();
            s.cals_at = 0;
            s.last_attempt = 0;
            s.error = None;
            s.failed.clear();
            s.pending_ids.clear();
            s.queue.clear();
        }
        for k in [SNAPSHOT, CALENDARS, QUEUE] {
            self.store.remove(k);
        }
        Ok(())
    }

    // ---------- reading ----------

    pub fn sync_status(&self) -> SyncStatus {
        let s = self.st.borrow();
        SyncStatus { synced_at: s.win.as_ref().map(|w| w.synced_at).filter(|t| *t > 0), error: s.error.clone(), failed: s.failed.clone() }
    }
    pub fn take_notices(&self) -> Vec<String> {
        std::mem::take(&mut self.st.borrow_mut().notices)
    }
    pub fn cached_calendars(&self) -> Vec<Calendar> {
        self.st.borrow().cals.clone()
    }
    pub fn cached_events(&self) -> Vec<CalEvent> {
        self.st.borrow().win.as_ref().map(|w| w.events.clone()).unwrap_or_default()
    }

    pub async fn list_calendars(&self) -> Result<Vec<Calendar>, String> {
        let session = self.st.borrow().session;
        let list = match self.invoke("google_calendars", json!({})).await {
            Ok(v) => v,
            Err(e) => {
                let e = clean(e);
                let mut s = self.st.borrow_mut();
                if session == s.session {
                    s.error = Some(e.clone());
                }
                return Err(e);
            }
        };
        let list: Vec<Calendar> = serde_json::from_value(list).map_err(|e| e.to_string())?;
        let mut s = self.st.borrow_mut();
        if session != s.session {
            return Ok(vec![]);
        }
        s.cals = list.clone();
        s.cals_at = (self.now)();
        drop(s);
        self.store.set(CALENDARS, &list);
        Ok(list)
    }

    fn save_win(&self) {
        if let Some(w) = &self.st.borrow().win {
            self.store.set(SNAPSHOT, w);
        }
    }

    /// Nothing fetched before this moment may be stored any more.
    fn invalidate(&self) {
        let mut s = self.st.borrow_mut();
        s.seq += 1;
        s.committed = s.seq;
    }

    /// The cache as it should look: what Google said, plus the changes still waiting to be sent.
    fn with_queue(&self, events: Vec<CalEvent>) -> Vec<CalEvent> {
        let s = self.st.borrow();
        s.queue.iter().fold(events, |evs, op| apply_edit(&evs, &op.edit))
    }

    /// Fetch a range (or with `since`, only what changed in it since then), cache it unless
    /// something newer happened meanwhile, and return its events.
    async fn fetch_window(self: &Rc<Self>, from: Dt, to: Dt, since: Option<i64>) -> Result<Vec<CalEvent>, String> {
        self.flush().await;
        let seq = {
            let mut s = self.st.borrow_mut();
            s.seq += 1;
            s.last_attempt = (self.now)();
            s.seq
        };
        let started = (self.now)();
        let res: Result<Vec<CalEvent>, String> = async {
            // never fetch with an unknown calendar list: "no calendars" would look like "no events"
            let (stale, base) = {
                let s = self.st.borrow();
                (s.cals.is_empty() || (self.now)() - s.cals_at >= FRESH_MS, if since.is_some() { s.win.clone() } else { None })
            };
            if stale {
                self.list_calendars().await?;
            }
            let ids: Vec<String> = self.st.borrow().cals.iter().map(|c| c.id.clone()).collect();
            let mut args = json!({ "timeMin": instant_ms(from), "timeMax": instant_ms(to), "calendarIds": ids, "updatedMin": null });
            if base.is_some() {
                args["updatedMin"] = json!(from_ms(since.unwrap() - SKEW_MS).with_timezone(&chrono::Utc).to_rfc3339_opts(chrono::SecondsFormat::Millis, true));
            }
            let res: EventsDto = serde_json::from_value(self.invoke("google_events", args).await?).map_err(|e| e.to_string())?;
            let failed_ids: Vec<String> = res.failed.iter().map(|f| f.calendar_id.clone()).collect();
            let events = if let Some(base) = &base {
                // merge the changes into what we have; drop calendars that are gone
                let known: Vec<String> = self.st.borrow().cals.iter().map(|c| c.id.clone()).collect();
                let mut by_id: Vec<CalEvent> = base.events.iter().filter(|e| known.contains(&e.calendar_id)).cloned().collect();
                for d in res.events {
                    let id = format!("{}:{}", d.calendar_id, d.id);
                    by_id.retain(|e| e.id != id);
                    if !d.cancelled {
                        by_id.push(to_event(d));
                    }
                }
                by_id
            } else {
                let kept: Vec<CalEvent> = overlapping(&self.cached_events(), from, to).into_iter().filter(|e| failed_ids.contains(&e.calendar_id)).collect();
                res.events.into_iter().filter(|d| !d.cancelled).map(to_event).chain(kept).collect()
            };
            let events = self.with_queue(events);
            let store = {
                let mut s = self.st.borrow_mut();
                if seq > s.committed {
                    s.committed = seq;
                    let full_at = base.as_ref().map(|b| b.full_at).unwrap_or(started);
                    s.win = Some(Win { from, to, synced_at: started, full_at, events: events.clone() });
                    s.error = None;
                    let names: Vec<String> = failed_ids.iter().map(|id| s.cals.iter().find(|c| &c.id == id).map(|c| c.name.clone()).unwrap_or(id.clone())).collect();
                    s.failed = names;
                    true
                } else {
                    false
                }
            };
            if store {
                self.save_win();
            }
            Ok(overlapping(&events, from, to))
        }
        .await;
        res.map_err(|e| {
            let e = clean(e);
            let mut s = self.st.borrow_mut();
            if seq > s.committed {
                s.error = Some(e.clone());
            }
            e
        })
    }

    fn refresh_in_background(self: &Rc<Self>, w: &Win) {
        {
            let mut s = self.st.borrow_mut();
            if s.background {
                return;
            }
            s.background = true;
        }
        let delta = (self.now)() - w.full_at < FULL_MS && w.synced_at > 0;
        let (from, to, since) = (w.from, w.to, delta.then_some(w.synced_at));
        let me = self.clone();
        spawn(async move {
            let _ = me.fetch_window(from, to, since).await; // syncStatus() carries the reason
            me.st.borrow_mut().background = false;
            let cb = me.on_update.borrow().clone();
            if let Some(cb) = cb {
                cb();
            }
        });
    }

    fn covers(&self, from: Dt, to: Dt) -> bool {
        self.st.borrow().win.as_ref().is_some_and(|w| w.from <= from && w.to >= to)
    }

    /// The cached events in a range, at once; `complete` is false if part of it was never fetched.
    pub fn peek_events(&self, from: Dt, to: Dt) -> (Vec<CalEvent>, bool) {
        (overlapping(&self.cached_events(), from, to), self.covers(from, to))
    }

    pub async fn list_events(self: &Rc<Self>, from: Dt, to: Dt, force: bool) -> Result<Vec<CalEvent>, String> {
        let w = self.st.borrow().win.clone();
        if !force
            && let Some(w) = w.filter(|_| self.covers(from, to))
        {
            if (self.now)() - self.st.borrow().last_attempt >= FRESH_MS {
                self.refresh_in_background(&w);
            }
            return Ok(overlapping(&w.events, from, to));
        }
        let events = self.fetch_window(add_days(from, -PAD_DAYS), add_days(to, PAD_DAYS), None).await?;
        Ok(overlapping(&events, from, to))
    }

    // ---------- changes ----------

    /// A change reached Google: apply it to the cache, then fetch the real result. The change is
    /// done, so a failing fetch is not an error for the caller.
    async fn after_change(self: &Rc<Self>, edit: CacheEdit) {
        self.invalidate();
        let w = self.st.borrow().win.clone();
        let Some(w) = w else { return };
        self.st.borrow_mut().win = Some(Win { events: apply_edit(&w.events, &edit), ..w.clone() });
        self.save_win();
        if self.fetch_window(w.from, w.to, None).await.is_err() {
            self.st.borrow_mut().last_attempt = 0; // try again at the next chance
        }
    }

    /// Keep a change Google could not be reached for, and show it in the cache right away.
    fn enqueue(&self, op: QueuedOp) {
        let q = {
            let mut s = self.st.borrow_mut();
            if let Some(w) = s.win.as_mut() {
                w.events = apply_edit(&w.events, &op.edit);
            }
            s.queue.push(op);
            s.last_attempt = 0;
            s.queue.clone()
        };
        self.store.set(QUEUE, &q);
        self.invalidate();
        self.save_win();
    }

    /// Send a change now, or queue it when Google can't be reached. Ok(true) = queued.
    async fn send_or_queue(self: &Rc<Self>, op: QueuedOp) -> Result<bool, String> {
        if !self.st.borrow().queue.is_empty() {
            // keep the order: this waits behind the changes made before it
            self.enqueue(op);
            let me = self.clone();
            spawn(async move { me.flush().await });
            return Ok(true);
        }
        match self.invoke(&op.command, op.args.clone()).await {
            Ok(_) => Ok(false),
            Err(e) if is_offline(&e) => {
                self.enqueue(op);
                Ok(true)
            }
            Err(e) => Err(clean(e)),
        }
    }

    /// Send the queued changes, in order, until one can't reach Google.
    pub async fn flush(&self) {
        {
            let mut s = self.st.borrow_mut();
            if s.queue.is_empty() || s.flushing {
                return;
            }
            s.flushing = true;
        }
        loop {
            let op = self.st.borrow().queue.first().cloned();
            let Some(op) = op else { break };
            if let Err(e) = self.invoke(&op.command, op.args.clone()).await {
                if is_offline(&e) {
                    break;
                }
                self.st.borrow_mut().notices.push(format!("Couldn't save \"{}\": {}", op.label, clean(e)));
            }
            let q = {
                let mut s = self.st.borrow_mut();
                if !s.queue.is_empty() {
                    s.queue.remove(0);
                }
                s.queue.clone()
            };
            self.store.set(QUEUE, &q);
        }
        self.st.borrow_mut().flushing = false;
    }

    pub async fn create_event(self: &Rc<Self>, ev: NewEvent) -> Result<CalEvent, String> {
        let mut args = Map::new();
        args.insert("calendarId".into(), json!(ev.calendar_id));
        args.insert("title".into(), json!(ev.title));
        args.insert("allDay".into(), json!(ev.all_day));
        args.insert("start".into(), json!(if ev.all_day { fmt_key(ev.start) } else { local_stamp(ev.start) }));
        args.insert("end".into(), json!(if ev.all_day { fmt_key(ev.end) } else { local_stamp(ev.end) }));
        args.insert("timeZone".into(), json!(local_zone()));
        args.insert("recurrence".into(), json!(ev.recurrence.as_ref().map(|r| to_rrule(r, ev.all_day))));
        args.extend(extras_args(&ev.extras));
        let content = Value::Object(args.clone()).to_string();
        let id = {
            let mut s = self.st.borrow_mut();
            let id = s.pending_ids.get(&content).cloned().unwrap_or_else(new_event_id);
            s.pending_ids.insert(content.clone(), id.clone());
            id
        };
        args.insert("id".into(), json!(id));
        let call = json!({ "args": Value::Object(args) });
        match self.invoke("google_create", call.clone()).await {
            Ok(v) => {
                self.st.borrow_mut().pending_ids.remove(&content);
                let created = to_event(serde_json::from_value(v).map_err(|e| e.to_string())?);
                self.after_change(CacheEdit { add: Some(created.clone()), ..Default::default() }).await;
                Ok(created)
            }
            Err(e) if is_offline(&e) => {
                // offline: keep it, show it now, send it later (with the same id, so it can't be doubled)
                self.st.borrow_mut().pending_ids.remove(&content);
                let mut local_ev = CalEvent::simple(&format!("{}:{id}", ev.calendar_id), &ev.title, &ev.calendar_id, ev.start, ev.end, ev.all_day);
                local_ev.event_id = Some(id.clone());
                local_ev.recurring = ev.recurrence.is_some();
                local_ev.location = ev.extras.location.clone().flatten();
                local_ev.description = ev.extras.description.clone().flatten();
                local_ev.color_id = ev.extras.color_id.clone().flatten();
                local_ev.transparent = ev.extras.transparent.unwrap_or(false);
                local_ev.reminders = ev.extras.reminders.clone().flatten();
                local_ev.pending = true;
                self.send_or_queue(QueuedOp { command: "google_create".into(), args: call, label: ev.title.clone(), edit: CacheEdit { add: Some(local_ev.clone()), ..Default::default() } }).await?;
                Ok(local_ev)
            }
            Err(e) => Err(clean(e)),
        }
    }

    pub async fn load_for_edit(&self, ev: &CalEvent) -> Result<EditSource, String> {
        let one = EventTimes { start: ev.start, end: ev.end, all_day: ev.all_day, start_zone: None, end_zone: None };
        // not on Google yet, or Google can't be reached: edit what we know (this event only)
        let Some(eid) = ev.event_id.clone().filter(|_| !ev.pending) else { return Ok(EditSource { one, series: None }) };
        let d: DetailDto = match self.invoke("google_event_detail", json!({ "calendarId": ev.calendar_id, "eventId": eid })).await {
            Ok(v) => serde_json::from_value(v).map_err(|e| e.to_string())?,
            Err(e) if is_offline(&e) => return Ok(EditSource { one, series: None }),
            Err(e) => return Err(clean(e)),
        };
        let series = d.series.as_ref().map(|s| {
            let times = to_times(&s.times);
            let rule = parse_rrule(s.recurrence.as_deref(), times.start);
            Series { times, id: s.id.clone(), rule }
        });
        Ok(EditSource { one: to_times(&d.times), series })
    }

    /// Sends only what changed, so an event keeps its time zone and a series its exceptions.
    pub async fn update_event(self: &Rc<Self>, ev: &CalEvent, src: &EditSource, patch: &EditPatch, scope: Scope) -> Result<(), String> {
        let whole = scope == Scope::All && src.series.is_some();
        let event_id = if whole { src.series.as_ref().unwrap().id.clone() } else { ev.event_id.clone().unwrap_or_default() };
        let original = if whole { &src.series.as_ref().unwrap().times } else { &src.one };
        // a single occurrence can't change its repeat rule
        let set_recurrence = (whole || src.series.is_none()) && !matches!(patch.recurrence, RecurrencePatch::Keep);
        let rec = match &patch.recurrence {
            RecurrencePatch::Set(r) => r.clone(),
            RecurrencePatch::Keep => None,
        };
        let title = (patch.title != ev.title).then(|| patch.title.clone());
        // Google wants start, end and their zones along with a new repeat rule
        let times = (patch.times_changed || set_recurrence).then(|| {
            let zone = local_zone();
            json!({
                "allDay": patch.all_day,
                "start": if patch.all_day { fmt_key(patch.start) } else { instant(patch.start) },
                "end": if patch.all_day { fmt_key(patch.end) } else { instant(patch.end) },
                "startTimeZone": original.start_zone.clone().unwrap_or(zone.clone()),
                "endTimeZone": original.end_zone.clone().or(original.start_zone.clone()).unwrap_or(zone),
            })
        });
        let extras = extras_args(&patch.extras);
        let m = Match { calendar_id: ev.calendar_id.clone(), event_id: event_id.clone(), series: whole };
        let mut set = extras_fields(&patch.extras);
        if let Some(t) = &title {
            set.insert("title".into(), json!(t));
        }
        // the cache only moves this occurrence's times; a series' new times come with the next fetch
        if !whole && times.is_some() {
            set.insert("start".into(), json!(patch.start.to_rfc3339()));
            set.insert("end".into(), json!(patch.end.to_rfc3339()));
            set.insert("allDay".into(), json!(patch.all_day));
        }
        // an event still waiting to be created: change what will be created instead
        if ev.pending && self.rewrite_queued_create(ev, patch) {
            return Ok(());
        }
        if title.is_some() || times.is_some() || set_recurrence || !extras.is_empty() {
            let mut a = Map::new();
            a.insert("calendarId".into(), json!(ev.calendar_id));
            a.insert("eventId".into(), json!(event_id));
            a.insert("title".into(), json!(title));
            a.insert("times".into(), times.clone().unwrap_or(Value::Null));
            a.insert("setRecurrence".into(), json!(set_recurrence));
            a.insert("recurrence".into(), json!(if set_recurrence { rec.as_ref().map(|r| to_rrule(r, patch.all_day)) } else { None }));
            a.extend(extras);
            self.send_or_queue(QueuedOp {
                command: "google_update".into(),
                args: json!({ "args": Value::Object(a) }),
                label: patch.title.clone(),
                edit: CacheEdit { change: Some(m.clone()), set: Some(set.clone()), ..Default::default() },
            })
            .await?;
        }
        if patch.calendar_id != ev.calendar_id {
            let mut moved = set.clone();
            moved.insert("calendarId".into(), json!(patch.calendar_id));
            let r = self
                .send_or_queue(QueuedOp {
                    command: "google_move".into(),
                    args: json!({ "calendarId": ev.calendar_id, "eventId": event_id, "destination": patch.calendar_id }),
                    label: patch.title.clone(),
                    edit: CacheEdit { change: Some(m.clone()), set: Some(moved.clone()), ..Default::default() },
                })
                .await;
            match r {
                Ok(true) => return Ok(()),
                Ok(false) => set = moved,
                Err(e) => {
                    self.after_change(CacheEdit { change: Some(m), set: Some(set), ..Default::default() }).await;
                    return Err(format!("Saved, but could not move it to the other calendar: {e}"));
                }
            }
        }
        if !self.st.borrow().queue.is_empty() {
            return Ok(()); // shown from the queue; synced later
        }
        self.after_change(CacheEdit { change: Some(m), set: Some(set), ..Default::default() }).await;
        Ok(())
    }

    /// Change a create that is still queued; false if there is none for this event.
    fn rewrite_queued_create(&self, ev: &CalEvent, patch: &EditPatch) -> bool {
        let edit = {
            let mut s = self.st.borrow_mut();
            let Some(op) = s.queue.iter_mut().find(|o| o.command == "google_create" && o.edit.add.as_ref().is_some_and(|a| a.event_id == ev.event_id)) else { return false };
            if let Some(Value::Object(a)) = op.args.get_mut("args") {
                a.insert("title".into(), json!(patch.title));
                a.insert("calendarId".into(), json!(patch.calendar_id));
                a.insert("allDay".into(), json!(patch.all_day));
                a.insert("start".into(), json!(if patch.all_day { fmt_key(patch.start) } else { local_stamp(patch.start) }));
                a.insert("end".into(), json!(if patch.all_day { fmt_key(patch.end) } else { local_stamp(patch.end) }));
                a.extend(extras_args(&patch.extras));
                if let RecurrencePatch::Set(r) = &patch.recurrence {
                    a.insert("recurrence".into(), json!(r.as_ref().map(|r| to_rrule(r, patch.all_day))));
                }
            }
            op.label = patch.title.clone();
            let mut add = op.edit.add.clone().unwrap();
            let x = &patch.extras;
            if let Some(v) = &x.location {
                add.location = v.clone();
            }
            if let Some(v) = &x.description {
                add.description = v.clone();
            }
            if let Some(v) = &x.color_id {
                add.color_id = v.clone();
            }
            if let Some(v) = x.transparent {
                add.transparent = v;
            }
            if let Some(v) = &x.reminders {
                add.reminders = v.clone();
            }
            add.title = patch.title.clone();
            add.calendar_id = patch.calendar_id.clone();
            add.id = format!("{}:{}", patch.calendar_id, ev.event_id.clone().unwrap_or_default());
            add.start = patch.start;
            add.end = patch.end;
            add.all_day = patch.all_day;
            op.edit = CacheEdit { add: Some(add), ..Default::default() };
            let edit = op.edit.clone();
            if let Some(w) = s.win.as_mut() {
                let kept: Vec<CalEvent> = w.events.iter().filter(|e| e.event_id != ev.event_id).cloned().collect();
                w.events = apply_edit(&kept, &edit);
            }
            s.queue.clone()
        };
        self.store.set(QUEUE, &edit);
        self.invalidate();
        self.save_win();
        true
    }

    pub async fn delete_event(self: &Rc<Self>, ev: &CalEvent, scope: Scope) -> Result<(), String> {
        let mut id = ev.event_id.clone().unwrap_or_default();
        let whole = scope == Scope::All && ev.recurring;
        // never sent: forget it, and everything queued for it
        let queued_create = self.st.borrow().queue.iter().any(|o| o.command == "google_create" && o.edit.add.as_ref().is_some_and(|a| a.event_id.as_deref() == Some(id.as_str())));
        if ev.pending && queued_create {
            let q = {
                let mut s = self.st.borrow_mut();
                let needle = format!("\"{id}\"");
                s.queue.retain(|o| !o.args.to_string().contains(&needle));
                if let Some(w) = s.win.as_mut() {
                    w.events.retain(|e| e.event_id.as_deref() != Some(id.as_str()));
                }
                s.queue.clone()
            };
            self.store.set(QUEUE, &q);
            self.invalidate();
            self.save_win();
            return Ok(());
        }
        // events cached before series ids were tracked: ask Google
        if whole {
            id = match &ev.series_id {
                Some(s) => s.clone(),
                None => self.load_for_edit(ev).await?.series.map(|s| s.id).unwrap_or(id),
            };
        }
        let edit = CacheEdit { remove: Some(Match { calendar_id: ev.calendar_id.clone(), event_id: id.clone(), series: whole }), ..Default::default() };
        let queued = self
            .send_or_queue(QueuedOp { command: "google_delete".into(), args: json!({ "calendarId": ev.calendar_id, "eventId": id }), label: ev.title.clone(), edit: edit.clone() })
            .await?;
        if !queued {
            self.after_change(edit).await;
        }
        Ok(())
    }

    pub async fn respond(self: &Rc<Self>, ev: &CalEvent, response: &str) -> Result<(), String> {
        let eid = ev.event_id.clone().unwrap_or_default();
        let mut set = Map::new();
        set.insert("myResponse".into(), json!(response));
        let edit = CacheEdit { change: Some(Match { calendar_id: ev.calendar_id.clone(), event_id: eid.clone(), series: false }), set: Some(set), ..Default::default() };
        let queued = self
            .send_or_queue(QueuedOp { command: "google_rsvp".into(), args: json!({ "calendarId": ev.calendar_id, "eventId": eid, "response": response }), label: ev.title.clone(), edit: edit.clone() })
            .await?;
        if !queued {
            self.after_change(edit).await;
        }
        Ok(())
    }

    /// Search events beyond what is cached (a year back, two ahead).
    pub async fn search(&self, query: &str) -> Result<Vec<CalEvent>, String> {
        let now = (self.now)();
        let ids: Vec<String> = self.st.borrow().cals.iter().map(|c| c.id.clone()).collect();
        let args = json!({
            "query": query,
            "timeMin": instant_ms(from_ms(now - 365 * 86_400_000)),
            "timeMax": instant_ms(from_ms(now + 2 * 365 * 86_400_000)),
            "calendarIds": ids,
        });
        let v = self.invoke("google_search", args).await.map_err(clean)?;
        let found: Vec<EventDto> = serde_json::from_value(v).map_err(|e| e.to_string())?;
        Ok(found.into_iter().map(to_event).collect())
    }
}

fn instant_ms(d: Dt) -> String {
    d.with_timezone(&chrono::Utc).to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

thread_local! {
    static SYNC_MODE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Without an event loop (screenshots), futures run to the end where they are started.
pub fn set_sync_mode(on: bool) {
    SYNC_MODE.with(|m| m.set(on));
}

/// Run a future on the UI thread (network I/O goes through tokio).
pub fn spawn(f: impl std::future::Future<Output = ()> + 'static) {
    if SYNC_MODE.with(|m| m.get()) {
        use futures::FutureExt;
        let _ = Box::pin(f).now_or_never(); // the demo's futures are ready at once
        return;
    }
    let _ = slint::spawn_local(async_compat::Compat::new(f));
}

// ---------- demo backend: an in-memory Google for trying calibre without an account ----------

pub struct DemoBackend {
    events: RefCell<Vec<Value>>,
}

impl DemoBackend {
    pub fn new(now: Dt) -> Self {
        let mon = crate::dates::monday_of(now);
        let d = |n: i64| add_days(mon, n);
        let at = |day: Dt, h: u32, m: u32| local(day.year(), day.month(), day.day(), h, m).to_rfc3339();
        let date = |day: Dt| fmt_key(day);
        let mut evs = vec![
            json!({ "id": "s1", "title": "Signals lecture", "calendarId": "university", "start": at(d(0), 9, 0), "end": at(d(0), 10, 30), "allDay": false, "recurring": false }),
            json!({ "id": "s2", "title": "Gym", "calendarId": "personal", "start": at(d(0), 18, 0), "end": at(d(0), 19, 0), "allDay": false, "recurring": false }),
            json!({ "id": "s3", "title": "Study group", "calendarId": "university", "start": at(d(1), 9, 30), "end": at(d(1), 11, 0), "allDay": false, "recurring": false }),
            json!({ "id": "s4", "title": "Lab report due", "calendarId": "university", "start": date(d(1)), "end": date(d(2)), "allDay": true, "recurring": false }),
            json!({ "id": "s5", "title": "Circuits midterm", "calendarId": "exams", "start": at(d(2), 9, 0), "end": at(d(2), 10, 30), "allDay": false, "recurring": false, "location": "Hall B, room 204", "reminders": [60, 1440] }),
            json!({ "id": "s6", "title": "Review session", "calendarId": "university", "start": at(d(2), 9, 45), "end": at(d(2), 11, 0), "allDay": false, "recurring": false }),
            json!({ "id": "s7", "title": "Project sync with Sam", "calendarId": "university", "start": at(d(2), 15, 0), "end": at(d(2), 16, 0), "allDay": false, "recurring": false,
                "description": "Go over the report draft and split the slides.", "meetUrl": "https://meet.google.com/abc-defg-hij", "organizerSelf": false, "myResponse": "needsAction",
                "attendees": [
                    { "email": "sam@example.com", "name": "Sam Rahimi", "response": "accepted", "self": false, "organizer": true },
                    { "email": "you@example.com", "name": "You", "response": "needsAction", "self": true, "organizer": false },
                    { "email": "nika@example.com", "name": "Nika", "response": "tentative", "self": false, "organizer": false }
                ] }),
            json!({ "id": "s12", "title": "شب یلدا", "calendarId": "holidays", "start": date(d(-12)), "end": date(d(-11)), "allDay": true, "recurring": false }),
            json!({ "id": "s13", "title": "Road trip", "calendarId": "personal", "start": at(d(5), 18, 0), "end": at(d(7), 12, 0), "allDay": false, "recurring": false, "colorId": "6", "location": "Rasht" }),
            json!({ "id": "s8", "title": "Sam's birthday", "calendarId": "birthdays", "start": date(d(4)), "end": date(d(5)), "allDay": true, "recurring": false }),
            json!({ "id": "s9", "title": "Project week", "calendarId": "university", "start": date(d(3)), "end": date(d(6)), "allDay": true, "recurring": false }),
            json!({ "id": "s10", "title": "Dinner", "calendarId": "personal", "start": at(d(4), 19, 0), "end": at(d(4), 21, 0), "allDay": false, "recurring": false }),
            json!({ "id": "s11", "title": "Hike", "calendarId": "personal", "start": at(d(5), 8, 0), "end": at(d(5), 13, 0), "allDay": false, "recurring": false, "colorId": "10", "transparent": true }),
        ];
        // a weekly class, as a few occurrences of one series
        for w in -4..8 {
            evs.push(json!({ "id": format!("w1_{w}"), "title": "Robotics", "calendarId": "university", "start": at(d(w * 7 + 3), 13, 0), "end": at(d(w * 7 + 3), 14, 30), "allDay": false, "recurring": true, "recurringEventId": "w1" }));
        }
        DemoBackend { events: RefCell::new(evs) }
    }

    fn find(&self, cal: &str, id: &str) -> Option<usize> {
        self.events.borrow().iter().position(|e| e["calendarId"] == cal && e["id"] == id)
    }
}

impl Backend for DemoBackend {
    fn call<'a>(&'a self, command: &'a str, a: Value) -> LocalBoxFuture<'a, Result<Value, String>> {
        Box::pin(async move {
            let s = |v: &Value| v.as_str().unwrap_or_default().to_string();
            match command {
                "google_signed_in" => Ok(json!(true)),
                "google_sign_in" | "google_sign_in_cancel" | "google_sign_out" => Ok(Value::Null),
                "google_calendars" => Ok(json!([
                    { "id": "personal", "name": "Personal", "color": "#8bd5ca", "writable": true, "defaultReminders": [10] },
                    { "id": "university", "name": "University", "color": "#a2cffe", "writable": true, "defaultReminders": [10] },
                    { "id": "exams", "name": "Exams", "color": "#ed8796", "writable": true },
                    { "id": "birthdays", "name": "Birthdays", "color": "#f5bde6", "writable": true },
                    { "id": "holidays", "name": "Holidays in Iran", "color": "#eed49f", "writable": false }
                ])),
                "google_events" => Ok(json!({ "events": *self.events.borrow(), "failed": [] })),
                "google_search" => {
                    let q = s(&a["query"]).to_lowercase();
                    Ok(json!(self.events.borrow().iter().filter(|e| s(&e["title"]).to_lowercase().contains(&q)).cloned().collect::<Vec<_>>()))
                }
                "google_create" => {
                    let x = &a["args"];
                    let all_day = x["allDay"].as_bool().unwrap_or(false);
                    let t = |k: &str| if all_day { s(&x[k]) } else { chrono::NaiveDateTime::parse_from_str(&s(&x[k]), "%Y-%m-%dT%H:%M:%S").ok().map(|n| crate::dates::local(n.year(), n.month(), n.day(), n.hour(), n.minute()).to_rfc3339()).unwrap_or_default() };
                    let ev = json!({ "id": x["id"], "title": x["title"], "calendarId": x["calendarId"], "start": t("start"), "end": t("end"), "allDay": all_day, "recurring": false,
                        "location": x["location"], "description": x["description"], "colorId": x["colorId"], "transparent": x["transparent"].as_bool().unwrap_or(false), "reminders": x["reminders"] });
                    self.events.borrow_mut().push(ev.clone());
                    Ok(ev)
                }
                "google_event_detail" => {
                    let i = self.find(&s(&a["calendarId"]), &s(&a["eventId"])).ok_or("Google can't find that")?;
                    let e = self.events.borrow()[i].clone();
                    let series = e["recurringEventId"].as_str().map(|sid| json!({ "id": sid, "start": e["start"], "end": e["end"], "allDay": e["allDay"], "recurrence": "RRULE:FREQ=WEEKLY" }));
                    Ok(json!({ "start": e["start"], "end": e["end"], "allDay": e["allDay"], "series": series }))
                }
                "google_update" => {
                    let x = &a["args"];
                    let i = self.find(&s(&x["calendarId"]), &s(&x["eventId"]));
                    if let Some(i) = i {
                        let mut evs = self.events.borrow_mut();
                        let e = &mut evs[i];
                        if let Some(t) = x["title"].as_str() {
                            e["title"] = json!(t);
                        }
                        if let Some(t) = x["times"].as_object() {
                            e["start"] = t["start"].clone();
                            e["end"] = t["end"].clone();
                            e["allDay"] = t["allDay"].clone();
                        }
                        for k in ["location", "description", "colorId", "transparent", "reminders"] {
                            if !x[k].is_null() {
                                e[k] = x[k].clone();
                            }
                        }
                    }
                    Ok(Value::Null)
                }
                "google_move" => {
                    if let Some(i) = self.find(&s(&a["calendarId"]), &s(&a["eventId"])) {
                        self.events.borrow_mut()[i]["calendarId"] = a["destination"].clone();
                    }
                    Ok(Value::Null)
                }
                "google_rsvp" => {
                    if let Some(i) = self.find(&s(&a["calendarId"]), &s(&a["eventId"])) {
                        self.events.borrow_mut()[i]["myResponse"] = a["response"].clone();
                    }
                    Ok(Value::Null)
                }
                "google_delete" => {
                    let (cal, id) = (s(&a["calendarId"]), s(&a["eventId"]));
                    self.events.borrow_mut().retain(|e| !(e["calendarId"] == cal.as_str() && (e["id"] == id.as_str() || e["recurringEventId"] == id.as_str())));
                    Ok(Value::Null)
                }
                other => Err(format!("unknown command {other}")),
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    type Handler = Box<dyn Fn(&Value) -> Result<Value, String>>;

    /// A stand-in for Google: every command is a handler a test can replace.
    struct Fake {
        on: RefCell<HashMap<String, Handler>>,
        calls: RefCell<Vec<(String, Value)>>,
    }
    struct FakeRef(Rc<Fake>);
    impl Backend for FakeRef {
        fn call<'a>(&'a self, command: &'a str, args: Value) -> LocalBoxFuture<'a, Result<Value, String>> {
            self.0.calls.borrow_mut().push((command.into(), args.clone()));
            let r = self.0.on.borrow().get(command).map(|h| h(&args)).unwrap_or(Ok(Value::Null));
            Box::pin(async move { r })
        }
    }

    fn dto(id: &str, cal: &str) -> Value {
        json!({ "id": id, "title": id, "calendarId": cal, "start": "2026-12-01T09:00:00Z", "end": "2026-12-01T10:00:00Z", "allDay": false, "recurring": false })
    }

    fn setup(store: Store) -> (P, Rc<Fake>, Rc<Cell<i64>>) {
        let fake = Rc::new(Fake { on: RefCell::new(HashMap::new()), calls: RefCell::new(vec![]) });
        {
            let mut on = fake.on.borrow_mut();
            on.insert("google_calendars".into(), Box::new(|_| Ok(json!([{ "id": "a", "name": "Alpha", "color": "#fff", "writable": true }, { "id": "b", "name": "Beta", "color": "#000", "writable": true }]))));
            on.insert("google_events".into(), Box::new(|_| Ok(json!({ "events": [dto("1", "a"), dto("2", "b")], "failed": [] }))));
            on.insert("google_create".into(), Box::new(|a| Ok(dto(a["args"]["id"].as_str().unwrap(), a["args"]["calendarId"].as_str().unwrap()))));
        }
        let clock = Rc::new(Cell::new(1_000_000i64));
        let c = clock.clone();
        let p = Provider::new("test", true, Box::new(FakeRef(fake.clone())), store, Box::new(move || c.get()));
        (p, fake, clock)
    }

    fn offline(_: &Value) -> Result<Value, String> {
        Err(format!("{OFFLINE}Can't reach Google"))
    }

    fn range() -> (Dt, Dt) {
        (local(2026, 11, 30, 0, 0), local(2026, 12, 7, 0, 0))
    }

    fn block<T>(f: impl std::future::Future<Output = T>) -> T {
        futures::executor::block_on(f)
    }

    #[test]
    fn a_fresh_start_offline_shows_the_cache() {
        let store = Store::temp();
        let (p, _, _) = setup(store.clone());
        let (from, to) = range();
        block(p.list_events(from, to, false)).unwrap();
        let (p2, fake2, _) = setup(store);
        fake2.on.borrow_mut().insert("google_calendars".into(), Box::new(offline));
        fake2.on.borrow_mut().insert("google_events".into(), Box::new(offline));
        assert_eq!(p2.cached_calendars().len(), 2);
        let (evs, complete) = p2.peek_events(from, to);
        assert!(complete);
        assert_eq!(evs.len(), 2);
    }

    #[test]
    fn offline_changes_are_queued_shown_and_sent_later() {
        let (p, fake, _) = setup(Store::temp());
        let (from, to) = range();
        block(p.list_events(from, to, false)).unwrap();
        fake.on.borrow_mut().insert("google_create".into(), Box::new(offline));
        let ev = NewEvent { title: "x".into(), calendar_id: "a".into(), start: local(2026, 12, 2, 9, 0), end: local(2026, 12, 2, 10, 0), all_day: false, recurrence: None, extras: Extras::default() };
        let made = block(p.create_event(ev)).unwrap();
        assert!(made.pending);
        assert!(p.cached_events().iter().any(|e| e.id == made.id && e.pending));
        // back online: the next fetch sends it first, with the same id
        let id = made.event_id.clone().unwrap();
        fake.on.borrow_mut().insert("google_create".into(), Box::new(|a| Ok(dto(a["args"]["id"].as_str().unwrap(), "a"))));
        block(p.list_events(from, to, true)).unwrap();
        let sent: Vec<Value> = fake.calls.borrow().iter().filter(|(c, _)| c == "google_create").map(|(_, a)| a.clone()).collect();
        assert_eq!(sent.last().unwrap()["args"]["id"], json!(id));
        assert_eq!(p.st.borrow().queue.len(), 0);
    }

    #[test]
    fn a_failing_calendar_keeps_its_older_events() {
        let (p, fake, _) = setup(Store::temp());
        let (from, to) = range();
        block(p.list_events(from, to, false)).unwrap();
        fake.on.borrow_mut().insert("google_events".into(), Box::new(|_| Ok(json!({ "events": [dto("1", "a")], "failed": [{ "calendarId": "b", "message": "boom" }] }))));
        let evs = block(p.list_events(from, to, true)).unwrap();
        assert_eq!(evs.len(), 2);
        assert_eq!(p.sync_status().failed, vec!["Beta".to_string()]);
    }

    #[test]
    fn deleting_a_queued_create_forgets_it() {
        let (p, fake, _) = setup(Store::temp());
        let (from, to) = range();
        block(p.list_events(from, to, false)).unwrap();
        fake.on.borrow_mut().insert("google_create".into(), Box::new(offline));
        let ev = NewEvent { title: "x".into(), calendar_id: "a".into(), start: local(2026, 12, 2, 9, 0), end: local(2026, 12, 2, 10, 0), all_day: false, recurrence: None, extras: Extras::default() };
        let made = block(p.create_event(ev)).unwrap();
        block(p.delete_event(&made, Scope::One)).unwrap();
        assert!(p.st.borrow().queue.is_empty());
        assert!(!p.cached_events().iter().any(|e| e.id == made.id));
    }
}
