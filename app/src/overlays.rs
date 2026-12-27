//! The dialogs and menus, and the actions they lead to (edit, duplicate, delete, move).

use crate::app::{key_of, month_cells, App, Scroll, BACKTAB, DEL, DOWN, ENTER, ESC, LEFT, RIGHT, TAB, UP};
use crate::colors::{event_color, hex, EVENT_COLORS};
use crate::dates::*;
use crate::google_api::SIGN_IN;
use crate::layout::nav_key;
use crate::provider::spawn;
use crate::quickadd::{find_calendar, matches, parse_quick, rank_results};
use crate::recurrence::REPEAT_OPTIONS;
use crate::reminders::{reminder_text, when_text};
use crate::render::model;
use crate::store::{self, Draft, HOTKEYS};
use crate::types::*;
use crate::{DetailBtn, Guest, HelpRow, HelpSection, MenuEntry, SearchRow, SelItem, Select, SettingRow, S};
use chrono::{Datelike, Duration};
use futures::channel::oneshot;
use slint::{ComponentHandle, Model, SharedString};
use std::rc::Rc;

fn ss(s: impl AsRef<str>) -> SharedString {
    s.as_ref().into()
}

/// Reminder choices: None = the calendar's default reminders, [] = none.
fn reminder_choices() -> Vec<(String, Option<Vec<u32>>)> {
    let mut v = vec![("Calendar default".to_string(), None), ("No reminder".to_string(), Some(vec![])), ("At the start".to_string(), Some(vec![0]))];
    for m in [5, 10, 30, 60, 1440] {
        v.push((reminder_text(m), Some(vec![m])));
    }
    v
}

/// Length as the form shows it: days for all-day events, else "45m" / "2h" / "1h30".
fn fmt_len(start: Dt, end: Dt, all_day: bool) -> String {
    if all_day {
        return ((end - start).num_milliseconds() as f64 / DAY_MS as f64).round().max(1.0).to_string();
    }
    length_of(((end - start).num_minutes()).max(1) as u32)
}
/// A length as the form writes it: "45m", "2h", "1h30".
pub fn length_of(m: u32) -> String {
    if m < 60 { format!("{m}m") } else { format!("{}h{}", m / 60, if !m.is_multiple_of(60) { pad2(m % 60) } else { String::new() }) }
}
pub fn clock_of(m: u32) -> String {
    format!("{}:{}", pad2(m / 60), pad2(m % 60))
}
fn hm(d: Dt) -> String {
    format!("{}:{}", pad2(chrono::Timelike::hour(&d)), pad2(chrono::Timelike::minute(&d)))
}

/// The slot for a press at `y0` px and release at `y1` px below midnight. A click gives the half
/// hour under it, one hour long; a drag covers what was dragged over, snapped outward to quarters.
pub fn slot_from_drag(y0: f32, y1: f32, hour_px: f32) -> (u32, u32) {
    const DAY: f32 = 1440.0;
    let at = |y: f32| (y / hour_px * 60.0).clamp(0.0, DAY);
    if (y1 - y0).abs() < 5.0 {
        return (((at(y0) / 30.0).floor() * 30.0).min(DAY - 30.0) as u32, 60);
    }
    let start = ((at(y0.min(y1)) / 15.0).floor() * 15.0).min(DAY - 15.0);
    let end = (start + 15.0).max((at(y0.max(y1)) / 15.0).ceil() * 15.0);
    (start as u32, (end - start) as u32)
}

/// The "Until" field text for a rule: "10x", a date, or blank.
fn until_text(rec: Option<&Recurrence>) -> String {
    match rec {
        Some(r) if r.count.is_some() => format!("{}x", r.count.unwrap()),
        Some(r) if r.until.is_some() => fmt_key(r.until.unwrap()),
        _ => String::new(),
    }
}

/// Descriptions from Google may be HTML: the text only.
fn plain_text(html: &str) -> String {
    let re_br = regex::Regex::new(r"(?i)<br\s*/?>|</p>|</div>|</li>").unwrap();
    let re_tag = regex::Regex::new(r"<[^>]*>").unwrap();
    let s = re_br.replace_all(html, "\n");
    let s = re_tag.replace_all(&s, "");
    s.replace("&nbsp;", " ").replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'").trim().to_string()
}

#[derive(Clone)]
pub enum FormMode {
    /// The add form with the saved draft.
    New,
    /// Prefilled (a duplicate, or a clicked / dragged slot): the draft is left alone.
    Transient,
    Edit { ev: CalEvent, src: EditSource, initial_rep: usize, initial_until: String },
}

#[derive(Clone, PartialEq)]
pub struct ExtrasNow {
    location: Option<String>,
    description: Option<String>,
    color_id: Option<String>,
    transparent: bool,
    reminders: Option<Vec<u32>>,
}

/// Which select is which, in `FormSt::idx` and the window's select list.
const SCOPE: usize = 0;
const CAL: usize = 1;
const REP: usize = 2;
const COLOR: usize = 3;
const BUSY: usize = 4;
const REM: usize = 5;
/// The form's fields as the window numbers them.
const F_SCOPE: i32 = 0;
const F_TITLE: i32 = 1;
const F_CAL: i32 = 5;
const F_REP: i32 = 6;
const F_UNTIL: i32 = 7;
const F_NOTES: i32 = 12;

#[derive(Clone)]
pub struct FormSt {
    mode: FormMode,
    /// Editing a series whose rule calibre can't show: an extra "keep" entry is offered and preselected.
    custom_rule: bool,
    /// Date / start / length as prefilled; None for the draft form.
    filled: Option<Filled>,
    /// Calendars the form can pick from, taken when it opens so a refresh can't shift the choice.
    cals: Vec<Calendar>,
    /// Reminders of the event being edited when they are none of the usual choices.
    own_reminders: Option<Vec<u32>>,
    initial_extras: Option<ExtrasNow>,
    idx: [usize; 6],
    open_sel: Option<usize>,
    heading: String,
    status: (String, bool),
}

impl FormSt {
    fn keep(&self) -> usize {
        REPEAT_OPTIONS.len()
    }
    fn is_series(&self) -> bool {
        matches!(&self.mode, FormMode::Edit { src, .. } if src.series.is_some())
    }
    /// Editing just one occurrence of a series: its repeat rule can't change.
    fn one_of_series(&self) -> bool {
        self.is_series() && self.idx[SCOPE] == 0
    }
    fn rep_row(&self) -> bool {
        !self.one_of_series()
    }
    fn until_row(&self) -> bool {
        self.rep_row() && self.idx[REP] != 0 && self.idx[REP] < self.keep()
    }
    fn rem_items(&self) -> Vec<(String, Option<Vec<u32>>)> {
        let mut v = reminder_choices();
        if let Some(r) = &self.own_reminders {
            v.push((r.iter().map(|m| reminder_text(*m)).collect::<Vec<_>>().join(", "), Some(r.clone())));
        }
        v
    }
    fn items(&self, which: usize) -> Vec<(String, Option<slint::Color>)> {
        match which {
            SCOPE => vec![("This event only".into(), None), ("All events in the series".into(), None)],
            CAL => self.cals.iter().map(|c| (c.name.clone(), Some(hex(&c.color)))).collect(),
            REP => {
                let mut v: Vec<_> = REPEAT_OPTIONS.iter().map(|o| (o.label.to_string(), None)).collect();
                if self.custom_rule {
                    v.push(("Keep current rule (custom)".into(), None));
                }
                v
            }
            COLOR => {
                let mut v = vec![("Calendar color".to_string(), self.cals.get(self.idx[CAL]).map(|c| hex(&c.color)))];
                v.extend(EVENT_COLORS.iter().map(|c| (c.name.to_string(), Some(hex(c.hex)))));
                v
            }
            BUSY => vec![("Busy".into(), None), ("Free".into(), None)],
            _ => self.rem_items().into_iter().map(|(l, _)| (l, None)).collect(),
        }
    }
    /// The visible fields, top to bottom.
    fn order(&self) -> Vec<i32> {
        let mut o = vec![];
        if self.is_series() {
            o.push(F_SCOPE);
        }
        o.extend([F_TITLE, 2, 3, 4, F_CAL]);
        if self.rep_row() {
            o.push(F_REP);
        }
        if self.until_row() {
            o.push(F_UNTIL);
        }
        o.extend([8, 9, 10, 11, F_NOTES]);
        o
    }
}

fn select_of_field(f: i32) -> Option<usize> {
    match f {
        0 => Some(SCOPE),
        5 => Some(CAL),
        6 => Some(REP),
        9 => Some(COLOR),
        10 => Some(BUSY),
        11 => Some(REM),
        _ => None,
    }
}
fn field_of_select(s: usize) -> i32 {
    [0, 5, 6, 9, 10, 11][s]
}

pub struct SearchSt {
    results: Vec<CalEvent>,
    cur: usize,
    remote_for: String,
    remote: Vec<CalEvent>,
    err: bool,
    status: String,
}

pub struct ConfirmSt {
    recurring: bool,
    idx: usize,
    tx: Option<oneshot::Sender<Option<Scope>>>,
}

pub struct SigninSt {
    waiting: bool,
}

pub struct MenuSt {
    ev: CalEvent,
    cur: usize,
}

#[derive(Default)]
pub struct Overlays {
    pub form: Option<FormSt>,
    /// Counts the times the form was opened: a failed save only returns to an untouched form.
    pub form_opened: u64,
    pub details: Option<CalEvent>,
    pub search: Option<SearchSt>,
    pub quick: bool,
    pub settings: Option<usize>,
    pub picker: Option<usize>,
    pub goto: bool,
    pub confirm: Option<ConfirmSt>,
    pub signin: Option<SigninSt>,
    pub signin_attempt: u64,
    pub help: bool,
    pub menu: Option<MenuSt>,
    /// An event being dragged on the grid: its row in the grid model, as it was, and the event.
    pub drag: Option<(usize, crate::GridEvent, CalEvent)>,
}

impl Overlays {
    pub fn any_open(&self) -> bool {
        self.form.is_some() || self.details.is_some() || self.search.is_some() || self.quick || self.settings.is_some() || self.picker.is_some() || self.goto || self.confirm.is_some() || self.signin.is_some() || self.menu.is_some()
    }
}

const SETTINGS_N: usize = 9;

impl App {
    /// Show and hide the overlays as the state says.
    pub fn sync_overlays(&self) {
        let ov = self.ov.borrow();
        let ui = self.ui();
        let g = ui.global::<S>();
        g.set_form_open(ov.form.is_some());
        g.set_details_open(ov.details.is_some());
        g.set_search_open(ov.search.is_some());
        g.set_quick_open(ov.quick);
        g.set_settings_open(ov.settings.is_some());
        g.set_picker_open(ov.picker.is_some());
        g.set_goto_open(ov.goto);
        g.set_confirm_open(ov.confirm.is_some());
        g.set_signin_open(ov.signin.is_some());
        g.set_help_open(ov.help);
        g.set_menu_open(ov.menu.is_some());
    }

    /// Something closed: the keyboard goes back to the main view unless another box is open.
    fn closed(&self) {
        self.sync_overlays();
        if !self.modal_open() {
            self.focus_root();
        }
    }

    /// Keys pressed in a dialog (`name` says which; the form adds its field: "form:3").
    pub fn overlay_key(self: &Rc<Self>, name: &str, text: &str, ctrl: bool, shift: bool) -> bool {
        self.st.borrow_mut().touched = true;
        if self.global_key(text, ctrl, shift) {
            return true;
        }
        if let Some(f) = name.strip_prefix("form:") {
            return self.form_key(f.parse().unwrap_or(-1), text, ctrl, shift);
        }
        let k = key_of(text, shift);
        match name {
            "details" => self.details_key(&k, ctrl),
            "search" => self.search_key(&k, ctrl),
            "quick" => match k.as_str() {
                ESC => {
                    self.ov.borrow_mut().quick = false;
                    self.closed();
                    true
                }
                ENTER => {
                    self.quick_submit();
                    true
                }
                _ => false,
            },
            "goto" => match k.as_str() {
                ESC => {
                    self.ov.borrow_mut().goto = false;
                    self.closed();
                    true
                }
                ENTER => {
                    self.goto_submit();
                    true
                }
                TAB | BACKTAB => true,
                _ => false,
            },
            "settings" => self.settings_key(&k),
            "picker" => self.picker_key(&k),
            "confirm" => self.confirm_key(&k),
            "signin" => match k.as_str() {
                ESC => {
                    self.close_signin();
                    true
                }
                ENTER => {
                    self.signin_start();
                    true
                }
                _ => false,
            },
            "menu" => self.menu_key(&k, shift),
            _ => false,
        }
    }

    // ---------- details ----------

    /// The card for an event: next to `at` (window rectangle of what was clicked), or centred.
    pub fn details(self: &Rc<Self>, ev: CalEvent, at: Option<(f32, f32, f32, f32)>) {
        self.close_menu();
        let cal = self.calendar_of(&ev);
        let writable = cal.as_ref().is_some_and(|c| c.writable);
        let ui = self.ui();
        let g = ui.global::<S>();
        g.set_d_title(ss(if ev.title.is_empty() { "(no title)" } else { &ev.title }));
        g.set_d_color(event_color(&ev, &self.st.borrow().calendars));
        let tags: Vec<&str> = [ev.recurring.then_some("Repeats"), ev.transparent.then_some("Free"), ev.pending.then_some("Waiting to sync")].into_iter().flatten().collect();
        g.set_d_when(ss(format!("{}{}", when_text(&ev), if tags.is_empty() { String::new() } else { format!(" · {}", tags.join(" · ")) })));
        g.set_d_cal(ss(format!("{}{}", cal.as_ref().map(|c| c.name.as_str()).unwrap_or("Calendar"), if writable { "" } else { " (read-only)" })));
        g.set_d_location(ss(ev.location.clone().unwrap_or_default()));
        g.set_d_meet(ss(ev.meet_url.clone().unwrap_or_default()));
        let reminders = ev.reminders.clone().or_else(|| cal.as_ref().map(|c| c.default_reminders.clone())).unwrap_or_default();
        g.set_d_reminders(ss(reminders.iter().map(|m| reminder_text(*m)).collect::<Vec<_>>().join(", ")));
        g.set_d_notes(ss(ev.description.as_deref().map(plain_text).unwrap_or_default()));
        let guests = &ev.attendees;
        if guests.is_empty() {
            g.set_d_guest_sum(ss(""));
            g.set_d_guests(model(vec![]));
            g.set_d_guest_more(ss(""));
        } else {
            let counts: Vec<String> = [("accepted", "yes"), ("tentative", "maybe"), ("declined", "no"), ("needsAction", "awaiting")]
                .iter()
                .filter_map(|(r, w)| {
                    let n = guests.iter().filter(|g| g.response == *r).count();
                    (n > 0).then(|| format!("{n} {w}"))
                })
                .collect();
            g.set_d_guest_sum(ss(format!("{} guest{} · {}", guests.len(), if guests.len() == 1 { "" } else { "s" }, counts.join(", "))));
            g.set_d_guests(model(
                guests
                    .iter()
                    .take(12)
                    .map(|a| {
                        let (mark, r) = match a.response.as_str() {
                            "accepted" => ("✓", 1),
                            "declined" => ("✕", 2),
                            "tentative" => ("?", 3),
                            _ => ("·", 0),
                        };
                        Guest { mark: ss(mark), name: ss(format!("{}{}", a.name.clone().filter(|n| !n.is_empty()).unwrap_or(a.email.clone()), if a.is_self { " (you)" } else { "" })), organizer: a.organizer, response: r }
                    })
                    .collect(),
            ));
            g.set_d_guest_more(ss(if guests.len() > 12 { format!("and {} more", guests.len() - 12) } else { String::new() }));
        }
        g.set_d_rsvp(ev.my_response.is_some());
        g.set_d_response(ss(ev.my_response.clone().unwrap_or_default()));
        let mut buttons = vec![];
        if writable {
            buttons.push(DetailBtn { label: ss("Edit"), key: ss("e"), kind: 0 });
        }
        buttons.push(DetailBtn { label: ss("Duplicate"), key: ss("y"), kind: 0 });
        if writable {
            buttons.push(DetailBtn { label: ss("Delete"), key: ss("x"), kind: 4 });
        }
        if ev.html_link.is_some() {
            buttons.push(DetailBtn { label: ss("Google"), key: ss("g"), kind: 0 });
        }
        g.set_d_buttons(model(buttons));
        if let Some((x, y, w, h)) = at {
            g.set_d_ax(x);
            g.set_d_ay(y);
            g.set_d_aw(w);
            g.set_d_ah(h);
        }
        ui.set_details_anchored(at.is_some());
        self.ov.borrow_mut().details = Some(ev);
        self.sync_overlays();
    }

    pub fn close_details(&self) {
        if self.ov.borrow_mut().details.take().is_some() {
            self.closed();
        }
    }

    fn details_key(self: &Rc<Self>, k: &str, ctrl: bool) -> bool {
        if ctrl {
            return false;
        }
        let k = match k {
            DEL => "x",
            ENTER => "e",
            " " | "o" | ESC => {
                self.close_details();
                return true;
            }
            other => other,
        };
        self.details_act(k)
    }

    /// A key or button of the details card.
    pub fn details_act(self: &Rc<Self>, k: &str) -> bool {
        let Some(ev) = self.ov.borrow().details.clone() else { return false };
        let writable = !self.is_read_only(&ev);
        let ok = match k {
            "e" | "x" => writable,
            "y" => true,
            "j" => ev.meet_url.is_some(),
            "g" => ev.html_link.is_some(),
            "a" | "n" | "m" => ev.my_response.is_some(),
            "map" => ev.location.is_some(),
            _ => false,
        };
        if !ok {
            return false;
        }
        self.close_details();
        match k {
            "e" => self.start_edit(ev),
            "y" => self.start_duplicate(ev),
            "x" => self.start_delete(ev),
            "j" => {
                let _ = open::that_detached(ev.meet_url.unwrap());
            }
            "g" => {
                let _ = open::that_detached(ev.html_link.unwrap());
            }
            "map" => {
                let q: String = ev.location.unwrap().chars().map(|c| if c.is_alphanumeric() { c.to_string() } else { format!("%{:02X}", c as u32 & 0xff) }).collect();
                let _ = open::that_detached(format!("https://www.google.com/maps/search/?api=1&query={q}"));
            }
            answer => {
                let r = match answer {
                    "a" => "accepted",
                    "n" => "declined",
                    _ => "tentative",
                };
                self.set_busy("Saving…");
                let me = self.clone();
                spawn(async move {
                    let res = me.p.respond(&ev, r).await;
                    me.set_busy("");
                    match res {
                        Ok(()) => me.load(Scroll::Keep, false),
                        Err(e) => me.show_error(&e),
                    }
                });
            }
        }
        true
    }

    /// A left-click on an event: put the cursor on it and show its details.
    pub fn ev_click(self: &Rc<Self>, key: &str, at: (f32, f32, f32, f32)) {
        let (shown, items) = self.stops();
        let Some(stop) = items.into_iter().find(|s| s.key == key) else { return };
        self.st.borrow_mut().kcur = Some(key.to_string());
        self.render(Scroll::Keep);
        self.details(shown[stop.ev].clone(), Some(at));
    }

    // ---------- edit / duplicate / delete / move ----------

    /// Fetch what the form needs about an event, then open it.
    fn open_with(self: &Rc<Self>, ev: CalEvent, edit: bool) {
        if !self.st.borrow().busy.is_empty() {
            return;
        }
        self.set_busy("Opening…");
        let me = self.clone();
        spawn(async move {
            let r = me.p.load_for_edit(&ev).await;
            me.set_busy("");
            match r {
                // unless something else was opened meanwhile
                Ok(src) if !me.modal_open() => {
                    if edit { me.open_form_edit(ev, src) } else { me.open_form_duplicate(ev, src) }
                }
                Ok(_) => {}
                Err(e) => me.show_error(&e),
            }
        });
    }

    pub fn start_edit(self: &Rc<Self>, ev: CalEvent) {
        if self.is_read_only(&ev) {
            return self.read_only_note(&ev);
        }
        self.open_with(ev, true);
    }

    /// y: the add form with a copy of the event's details, ready to change.
    pub fn start_duplicate(self: &Rc<Self>, ev: CalEvent) {
        self.open_with(ev, false);
    }

    /// Ask first; for a repeating event also whether it is this one or the whole series.
    pub fn start_delete(self: &Rc<Self>, ev: CalEvent) {
        if self.is_read_only(&ev) {
            return self.read_only_note(&ev);
        }
        if !self.st.borrow().busy.is_empty() {
            return;
        }
        let what = if ev.recurring { format!("\"{}\" is part of a repeating series.", ev.title) } else { format!("\"{}\" will be removed from your calendar.", ev.title) };
        let answer = self.ask("Delete event?", &what, ev.recurring, "Delete", true);
        let me = self.clone();
        spawn(async move {
            let Ok(Some(scope)) = answer.await else { return };
            let at = {
                let k = me.st.borrow().kcur.clone();
                k.and_then(|k| me.stops().1.iter().position(|s| s.key == k))
            };
            me.set_busy("Deleting…");
            let r = me.p.delete_event(&ev, scope).await;
            me.set_busy("");
            if let Err(e) = r {
                return me.show_error(&e);
            }
            me.load_wait(Scroll::Keep, false).await;
            if let Some(at) = at {
                // keep the cursor where it was: on whatever moved up into that spot
                let all = me.stops().1;
                me.st.borrow_mut().kcur = all.get(at.min(all.len().saturating_sub(1))).map(|s| s.key.clone());
                me.render(Scroll::Keep);
            }
        });
    }

    /// An event was dragged to new times: save them (for a repeating one, ask this one or the series).
    pub fn move_event(self: &Rc<Self>, ev: CalEvent, start: Dt, end: Dt) {
        if !self.st.borrow().busy.is_empty() {
            return self.render(Scroll::Keep);
        }
        self.set_busy("Saving…");
        let me = self.clone();
        spawn(async move {
            let r: Result<(), String> = async {
                let src = me.p.load_for_edit(&ev).await?;
                let mut scope = Scope::One;
                let (mut s, mut e) = (start, end);
                if let Some(series) = &src.series {
                    me.set_busy("");
                    let chosen = me.ask("Change a repeating event?", &format!("\"{}\" is part of a repeating series. Change the time of:", ev.title), true, "Save", false).await;
                    let Ok(Some(chosen)) = chosen else {
                        me.render(Scroll::Keep);
                        return Ok(());
                    };
                    scope = chosen;
                    me.set_busy("Saving…");
                    if scope == Scope::All {
                        // the series moves by the same amount; a whole series only changes its time of day here
                        if !same_day(start, ev.start) {
                            me.set_busy("");
                            me.notify("To move a whole series to another day, use Edit (e)");
                            me.render(Scroll::Keep);
                            return Ok(());
                        }
                        s = series.times.start + (start - ev.start);
                        e = series.times.end + (end - ev.end);
                    }
                }
                let patch = EditPatch { title: ev.title.clone(), calendar_id: ev.calendar_id.clone(), start: s, end: e, all_day: false, times_changed: true, recurrence: RecurrencePatch::Keep, extras: Extras::default() };
                me.p.update_event(&ev, &src, &patch, scope).await?;
                me.st.borrow_mut().kcur = None;
                Ok(())
            }
            .await;
            me.set_busy("");
            if let Err(e) = r {
                me.show_error(&e);
            }
            me.load(Scroll::Keep, false);
        });
    }

    // ---------- dragging on the grid ----------

    pub fn drag_create(self: &Rc<Self>, col: i32, y0: f32, y1: f32, phase: i32) {
        let ui = self.ui();
        let g = ui.global::<S>();
        let (start, len) = slot_from_drag(y0, y1, g.get_hour_px());
        match phase {
            0 => {
                self.st.borrow_mut().dragging = true;
                g.set_ghost(true);
                g.set_ghost_col(col);
                g.set_ghost_s(start as f32 / 60.0);
                g.set_ghost_e((start + len) as f32 / 60.0);
                g.set_ghost_text(ss(format!("{} · {}", clock_of(start), length_of(len))));
            }
            _ => {
                self.st.borrow_mut().dragging = false;
                g.set_ghost(false);
                if phase == 1
                    && let Some(&day) = self.visible_days().get(col as usize)
                {
                    self.open_form_slot(day, clock_of(start), length_of(len));
                }
            }
        }
    }

    pub fn drag_allday(self: &Rc<Self>, from: i32, at: i32, phase: i32) {
        let ui = self.ui();
        let g = ui.global::<S>();
        let (a, b) = (from.min(at), from.max(at));
        match phase {
            0 => {
                self.st.borrow_mut().dragging = true;
                g.set_picking_a(a);
                g.set_picking_b(b);
            }
            _ => {
                self.st.borrow_mut().dragging = false;
                g.set_picking_a(-1);
                g.set_picking_b(-1);
                if phase == 1
                    && let Some(&day) = self.visible_days().get(a as usize)
                {
                    self.open_form_slot(day, String::new(), (b - a + 1).to_string());
                }
            }
        }
    }

    /// Drag an event on the time grid: from the middle to move it (across days in the week view),
    /// from its bottom edge to change its length. Snaps to quarter hours.
    pub fn drag_event(self: &Rc<Self>, key: &str, _dx: f32, dy: f32, col: i32, phase: i32, resize: bool) {
        if self.ov.borrow().drag.is_none() {
            if phase != 0 {
                return;
            }
            let (shown, items) = self.stops();
            let Some(stop) = items.into_iter().find(|s| s.key == key) else { return };
            let Some(row) = (0..self.grid_model.row_count()).find(|&i| self.grid_model.row_data(i).is_some_and(|e| e.key.as_str() == key)) else { return };
            let orig = self.grid_model.row_data(row).unwrap();
            self.ov.borrow_mut().drag = Some((row, orig, shown[stop.ev].clone()));
            self.st.borrow_mut().dragging = true;
        }
        let (row, orig, ev) = self.ov.borrow().drag.clone().unwrap();
        let hour = self.ui().global::<S>().get_hour_px();
        let cols = self.ui().global::<S>().get_cols();
        let mut minutes = ((dy / hour * 60.0) / 15.0).round() as i64 * 15;
        let days = if resize { 0 } else { col.clamp(0, cols - 1) - orig.col } as i64;
        if resize {
            minutes = minutes.max(15 - ((orig.e - orig.s) * 60.0).round() as i64);
        }
        let (s2, e2) = if resize { (ev.start, ev.end + Duration::minutes(minutes)) } else { (add_days(ev.start, days) + Duration::minutes(minutes), add_days(ev.end, days) + Duration::minutes(minutes)) };
        match phase {
            0 => {
                let mut box_ = orig.clone();
                let dh = minutes as f32 / 60.0;
                if resize {
                    box_.e = (orig.e + dh).max(orig.s + 0.25);
                } else {
                    box_.s = orig.s + dh;
                    box_.e = orig.e + dh;
                    box_.col = orig.col + days as i32;
                }
                box_.sub = ss(format!("{} – {}", fmt_time(s2), fmt_time(e2)));
                box_.dragging = true;
                self.grid_model.set_row_data(row, box_);
            }
            _ => {
                self.ov.borrow_mut().drag = None;
                self.st.borrow_mut().dragging = false;
                if phase == 1 && (minutes != 0 || days != 0) {
                    self.grid_model.set_row_data(row, crate::GridEvent { dragging: false, ..self.grid_model.row_data(row).unwrap() });
                    self.move_event(ev, s2, e2);
                } else {
                    // Esc, a cancelled drag, or dropped where it was: put it back
                    self.render(Scroll::Keep);
                }
            }
        }
    }

    // ---------- confirm ----------

    /// The "Delete this event?" box (or "Change a repeating event?"). Resolves with the chosen
    /// scope, or None when cancelled.
    pub fn ask(&self, head: &str, text: &str, recurring: bool, ok: &str, danger: bool) -> oneshot::Receiver<Option<Scope>> {
        self.confirm_finish(None); // never leave an earlier question hanging
        let (tx, rx) = oneshot::channel();
        let ui = self.ui();
        let g = ui.global::<S>();
        g.set_c_title(ss(head));
        g.set_c_msg(ss(text));
        g.set_c_opts(recurring);
        g.set_c_idx(0);
        g.set_c_ok(ss(ok));
        g.set_c_danger(danger);
        self.ov.borrow_mut().confirm = Some(ConfirmSt { recurring, idx: 0, tx: Some(tx) });
        self.sync_overlays();
        rx
    }

    pub fn confirm_finish(&self, v: Option<Scope>) {
        let Some(mut c) = self.ov.borrow_mut().confirm.take() else { return };
        self.closed();
        if let Some(tx) = c.tx.take() {
            let _ = tx.send(v.map(|_| if c.recurring && c.idx == 1 { Scope::All } else { Scope::One }));
        }
    }

    pub fn confirm_opt(&self, i: i32) {
        if let Some(c) = self.ov.borrow_mut().confirm.as_mut() {
            c.idx = i as usize;
        }
        self.ui().global::<S>().set_c_idx(i);
    }

    fn confirm_key(&self, k: &str) -> bool {
        let recurring = self.ov.borrow().confirm.as_ref().is_some_and(|c| c.recurring);
        match k {
            ESC => self.confirm_finish(None),
            ENTER => self.confirm_finish(Some(Scope::One)),
            "j" | DOWN if recurring => self.confirm_opt(1),
            "k" | UP if recurring => self.confirm_opt(0),
            TAB | BACKTAB => {}
            _ => return false,
        }
        true
    }

    // ---------- sign-in ----------

    pub fn open_signin(&self, message: Option<&str>) {
        let msg = message.map(|m| m.strip_prefix(SIGN_IN).unwrap_or(m).to_string()).unwrap_or("calibre needs access to your Google Calendar. Your browser will open so you can approve it.".into());
        let ui = self.ui();
        let g = ui.global::<S>();
        g.set_si_msg(ss(msg));
        g.set_si_status(ss(""));
        g.set_si_err(false);
        g.set_si_waiting(false);
        self.ov.borrow_mut().signin = Some(SigninSt { waiting: false });
        self.sync_overlays();
    }

    /// Close the card, giving up on a sign-in that is still waiting.
    fn close_signin(&self) {
        self.signin_cancel();
        self.ov.borrow_mut().signin = None;
        self.closed();
    }

    fn signin_cancel(&self) {
        let waiting = self.ov.borrow().signin.as_ref().is_some_and(|s| s.waiting);
        if !waiting {
            return;
        }
        {
            let mut ov = self.ov.borrow_mut();
            ov.signin_attempt += 1;
            ov.signin.as_mut().unwrap().waiting = false;
        }
        let ui = self.ui();
        let g = ui.global::<S>();
        g.set_si_waiting(false);
        g.set_si_status(ss("Sign-in cancelled"));
        let p = self.p.clone();
        spawn(async move { p.cancel_sign_in().await });
    }

    pub fn signin_act(self: &Rc<Self>, what: &str) {
        match what {
            "cancel" => self.signin_cancel(),
            _ => self.signin_start(),
        }
    }

    fn signin_start(self: &Rc<Self>) {
        let mine = {
            let mut ov = self.ov.borrow_mut();
            let Some(si) = ov.signin.as_mut() else { return };
            si.waiting = true;
            ov.signin_attempt += 1;
            ov.signin_attempt
        };
        let ui = self.ui();
        let g = ui.global::<S>();
        g.set_si_waiting(true);
        g.set_si_err(false);
        g.set_si_status(ss("Waiting for you in the browser…"));
        let me = self.clone();
        spawn(async move {
            let r = me.p.sign_in().await;
            if me.ov.borrow().signin_attempt != mine {
                return;
            }
            if let Some(si) = me.ov.borrow_mut().signin.as_mut() {
                si.waiting = false;
            }
            let ui = me.ui();
            let g = ui.global::<S>();
            g.set_si_waiting(false);
            match r {
                Ok(()) => {
                    me.ov.borrow_mut().signin = None;
                    me.closed();
                    me.refresh_all();
                }
                Err(e) => {
                    g.set_si_err(true);
                    g.set_si_status(ss(e.strip_prefix(SIGN_IN).unwrap_or(&e)));
                }
            }
        });
    }

    // ---------- settings ----------

    pub fn toggle_settings(self: &Rc<Self>) {
        let open = self.ov.borrow().settings.is_some();
        self.ov.borrow_mut().settings = if open { None } else { Some(0) };
        if open {
            self.closed();
        } else {
            self.refresh_settings();
            self.sync_overlays();
        }
    }

    fn refresh_settings(&self) {
        let Some(cur) = self.ov.borrow().settings else { return };
        let st = self.st.borrow();
        let s = &st.settings;
        let hotkey_label = |h: &str| if h == "off" { "Off".to_string() } else { h.replace("CommandOrControl", if cfg!(target_os = "macos") { "⌘" } else { "Ctrl" }) };
        let rows = [
            ("Theme", "System follows your desktop's light or dark setting", None, match s.theme { store::Theme::Dark => "Dark", store::Theme::Light => "Light", store::Theme::System => "System" }.to_string()),
            ("Default view", "The view calibre starts with", None, match s.default_view { View::Day => "Day", View::Week => "Week", View::Month => "Month", View::Year => "Year", View::List => "List" }.to_string()),
            ("Week starts on", "Week, month and year views and the mini calendar", None, match s.week_start { 6 => "Saturday", 0 => "Sunday", _ => "Monday" }.to_string()),
            ("24-hour clock", "14:30 instead of 2:30pm", Some(s.hour24), String::new()),
            ("Shamsi calendar", "Show Jalali dates next to the Gregorian ones (week, day, month and the mini calendar)", Some(s.shamsi), String::new()),
            ("Sidebar", "Mini calendar and calendar list (same as the b key)", Some(st.sidebar), String::new()),
            ("Reminder notifications", "A desktop notification for each event reminder", Some(s.notifications), String::new()),
            ("Keep running in the tray", "Closing the window keeps calibre in the tray, so reminders still come", Some(s.close_to_tray), String::new()),
            ("Quick add from anywhere", "A system-wide shortcut that shows calibre with quick add (X11, macOS, Windows)", None, hotkey_label(&s.hotkey)),
        ];
        let rows = rows
            .into_iter()
            .enumerate()
            .map(|(i, (label, hint, on, value))| SettingRow { label: ss(label), hint: ss(hint), toggle: on.is_some(), on: on.unwrap_or(false), value: ss(value), cur: i == cur })
            .collect();
        drop(st);
        self.ui().global::<S>().set_settings_rows(model(rows));
    }

    fn settings_change(self: &Rc<Self>, dir: i32) {
        let Some(cur) = self.ov.borrow().settings else { return };
        let cycle = |all: &[&str], now: &str| -> String {
            let i = all.iter().position(|x| *x == now).unwrap_or(0) as i32;
            all[((i + dir).rem_euclid(all.len() as i32)) as usize].to_string()
        };
        match cur {
            0 => self.change_settings(|s| {
                let all = [store::Theme::Dark, store::Theme::Light, store::Theme::System];
                let i = all.iter().position(|t| *t == s.theme).unwrap_or(0) as i32;
                s.theme = all[((i + dir).rem_euclid(3)) as usize];
            }),
            1 => self.change_settings(|s| {
                let all = [View::Day, View::Week, View::Month, View::Year, View::List];
                let i = all.iter().position(|v| *v == s.default_view).unwrap_or(1) as i32;
                s.default_view = all[((i + dir).rem_euclid(all.len() as i32)) as usize];
            }),
            2 => self.change_settings(|s| {
                let all = [6, 0, 1];
                let i = all.iter().position(|t| *t == s.week_start).unwrap_or(2) as i32;
                s.week_start = all[((i + dir).rem_euclid(3)) as usize];
            }),
            3 => self.change_settings(|s| s.hour24 = !s.hour24),
            4 => self.change_settings(|s| s.shamsi = !s.shamsi),
            5 => self.toggle_sidebar(),
            6 => self.change_settings(|s| s.notifications = !s.notifications),
            7 => self.change_settings(|s| s.close_to_tray = !s.close_to_tray),
            _ => self.change_settings(|s| s.hotkey = cycle(&HOTKEYS, &s.hotkey)),
        }
        self.refresh_settings();
    }

    pub fn setting_click(self: &Rc<Self>, i: i32) {
        self.ov.borrow_mut().settings = Some(i as usize);
        self.settings_change(1);
    }

    fn settings_key(self: &Rc<Self>, k: &str) -> bool {
        let Some(cur) = self.ov.borrow().settings else { return false };
        match k {
            ESC => {
                self.ov.borrow_mut().settings = None;
                self.closed();
            }
            "j" | DOWN => {
                self.ov.borrow_mut().settings = Some((cur + 1).min(SETTINGS_N - 1));
                self.refresh_settings();
            }
            "k" | UP => {
                self.ov.borrow_mut().settings = Some(cur.saturating_sub(1));
                self.refresh_settings();
            }
            " " | ENTER | "l" | RIGHT => self.settings_change(1),
            "h" | LEFT => self.settings_change(-1),
            _ => return false,
        }
        true
    }

    // ---------- calendar picker ----------

    pub fn open_picker(self: &Rc<Self>) {
        self.ov.borrow_mut().picker = Some(0);
        self.refresh_picker();
        self.sync_overlays();
    }

    pub fn refresh_picker(&self) {
        let Some(cur) = self.ov.borrow().picker else { return };
        let st = self.st.borrow();
        let n = st.calendars.len();
        let cur = cur.min(n.saturating_sub(1));
        let rows = st.calendars.iter().enumerate().map(|(i, c)| crate::CalRow { name: ss(&c.name), color: hex(&c.color), on: !st.hidden.contains(&c.id), cur: i == cur }).collect();
        drop(st);
        self.ov.borrow_mut().picker = Some(cur);
        self.ui().global::<S>().set_picker_rows(model(rows));
    }

    pub fn picker_click(self: &Rc<Self>, i: i32) {
        self.ov.borrow_mut().picker = Some(i as usize);
        let id = self.st.borrow().calendars.get(i as usize).map(|c| c.id.clone());
        if let Some(id) = id {
            self.toggle_calendar(&id);
        }
    }

    fn picker_key(self: &Rc<Self>, k: &str) -> bool {
        let Some(cur) = self.ov.borrow().picker else { return false };
        let n = self.st.borrow().calendars.len();
        match k {
            ESC | "v" => {
                self.ov.borrow_mut().picker = None;
                self.closed();
            }
            "j" | DOWN => {
                self.ov.borrow_mut().picker = Some((cur + 1).min(n.saturating_sub(1)));
                self.refresh_picker();
            }
            "k" | UP => {
                self.ov.borrow_mut().picker = Some(cur.saturating_sub(1));
                self.refresh_picker();
            }
            " " | ENTER => self.picker_click(cur as i32),
            "a" => self.show_all_calendars(),
            _ => return false,
        }
        true
    }

    // ---------- go to date ----------

    pub fn open_goto(&self) {
        let ui = self.ui();
        let g = ui.global::<S>();
        g.set_g_text(ss(""));
        g.set_g_status(ss(""));
        self.ov.borrow_mut().goto = true;
        self.sync_overlays();
    }

    fn goto_submit(self: &Rc<Self>) {
        let text = self.ui().global::<S>().get_g_text();
        let anchor = self.st.borrow().anchor;
        match parse_goto(&text, anchor, now()) {
            Some(d) => {
                self.ov.borrow_mut().goto = false;
                self.closed();
                self.pick_date(d);
            }
            None => self.ui().global::<S>().set_g_status(ss("Try 2026-12-08, 12-08, 15, +30, -7, today or tomorrow")),
        }
    }

    // ---------- search ----------

    pub fn open_search(&self) {
        let ui = self.ui();
        let g = ui.global::<S>();
        g.set_s_query(ss(""));
        g.set_s_rows(model(vec![]));
        g.set_s_status(ss(""));
        g.set_s_err(false);
        self.ov.borrow_mut().search = Some(SearchSt { results: vec![], cur: 0, remote_for: String::new(), remote: vec![], err: false, status: String::new() });
        self.sync_overlays();
    }

    fn search_show(&self) {
        let q = self.ui().global::<S>().get_s_query().trim().to_lowercase();
        let words: Vec<String> = q.split_whitespace().map(String::from).collect();
        let hidden = self.st.borrow().hidden.clone();
        let cals = self.st.borrow().calendars.clone();
        let mut ov = self.ov.borrow_mut();
        let Some(s) = ov.search.as_mut() else { return };
        if words.is_empty() {
            s.results.clear();
            s.status.clear();
        } else {
            let mut found: Vec<CalEvent> = self.p.cached_events().into_iter().filter(|e| !hidden.contains(&e.calendar_id) && matches(e, &words)).collect();
            if s.remote_for == q {
                found.extend(s.remote.iter().filter(|e| !hidden.contains(&e.calendar_id)).cloned());
            }
            s.results = rank_results(found, now()).into_iter().take(60).collect();
            s.cur = s.cur.min(s.results.len().saturating_sub(1));
            if !s.err {
                s.status = if !s.results.is_empty() {
                    String::new()
                } else if s.remote_for == q || !self.p.has_auth {
                    "Nothing found".into()
                } else {
                    "Searching Google…".into()
                };
            }
        }
        let n = now();
        let rows = s
            .results
            .iter()
            .enumerate()
            .map(|(i, ev)| SearchRow {
                title: ss(if ev.title.is_empty() { "(no title)" } else { &ev.title }),
                sub: ss(format!("{} · {}", when_text(ev), cals.iter().find(|c| c.id == ev.calendar_id).map(|c| c.name.as_str()).unwrap_or(""))),
                color: event_color(ev, &cals),
                past: ev.end <= n,
                cur: i == s.cur,
            })
            .collect();
        let ui = self.ui();
        let g = ui.global::<S>();
        g.set_s_rows(model(rows));
        g.set_s_status(ss(&s.status));
        g.set_s_err(s.err);
    }

    pub fn search_edited(self: &Rc<Self>) {
        if let Some(s) = self.ov.borrow_mut().search.as_mut() {
            s.cur = 0;
            s.err = false;
        }
        self.search_show();
        let me = Rc::downgrade(self);
        self.search_timer.start(slint::TimerMode::SingleShot, std::time::Duration::from_millis(450), move || {
            if let Some(me) = me.upgrade() {
                me.ask_google();
            }
        });
    }

    fn ask_google(self: &Rc<Self>) {
        let q = self.ui().global::<S>().get_s_query().trim().to_lowercase();
        let skip = self.ov.borrow().search.as_ref().is_none_or(|s| s.remote_for == q);
        if !self.p.has_auth || q.chars().count() < 2 || skip {
            return;
        }
        let me = self.clone();
        spawn(async move {
            let r = me.p.search(&q).await;
            if me.ui().global::<S>().get_s_query().trim().to_lowercase() != q {
                return;
            }
            if let Some(s) = me.ov.borrow_mut().search.as_mut() {
                s.remote_for = q.clone();
                match r {
                    Ok(found) => {
                        s.remote = found;
                        s.err = false;
                    }
                    Err(e) => {
                        s.remote = vec![];
                        s.err = true;
                        s.status = format!("Only cached events: {e}");
                    }
                }
            }
            me.search_show();
        });
    }

    fn search_key(self: &Rc<Self>, k: &str, ctrl: bool) -> bool {
        let down = k == DOWN || (ctrl && k == "j");
        let up = k == UP || (ctrl && k == "k");
        if k == ESC {
            self.ov.borrow_mut().search = None;
            self.closed();
        } else if down || up {
            if let Some(s) = self.ov.borrow_mut().search.as_mut() {
                s.cur = (s.cur as i64 + if down { 1 } else { -1 }).clamp(0, s.results.len().saturating_sub(1) as i64) as usize;
            }
            self.search_show();
        } else if k == ENTER {
            let (has, cur) = self.ov.borrow().search.as_ref().map(|s| (!s.results.is_empty(), s.cur)).unwrap_or((false, 0));
            if has { self.search_choose(cur as i32) } else { self.ask_google() }
        } else {
            return false;
        }
        true
    }

    pub fn search_choose(self: &Rc<Self>, i: i32) {
        let ev = self.ov.borrow().search.as_ref().and_then(|s| s.results.get(i as usize).cloned());
        let Some(ev) = ev else { return };
        self.ov.borrow_mut().search = None;
        self.closed();
        self.go_to_event(ev);
    }

    /// Show an event's day, select it and open its card. The list and the year have no event cursor: those go to the week.
    fn go_to_event(self: &Rc<Self>, ev: CalEvent) {
        let today = self.today();
        {
            let mut st = self.st.borrow_mut();
            st.anchor = start_of_day(if ev.start < today && ev.end > today { today } else { ev.start });
            if matches!(st.view, View::List | View::Year) {
                st.view = View::Week;
            }
            st.kcur = Some(nav_key(&ev, st.anchor));
        }
        let me = self.clone();
        spawn(async move {
            me.load_wait(Scroll::Keep, false).await;
            me.reveal_cursor();
            me.details(ev, None);
        });
    }

    // ---------- quick add ----------

    pub fn open_quick(&self) {
        self.close_details();
        self.ui().global::<S>().set_q_text(ss(""));
        self.ov.borrow_mut().quick = true;
        self.quick_show();
        self.sync_overlays();
    }

    fn writable(&self) -> Vec<Calendar> {
        self.st.borrow().calendars.iter().filter(|c| c.writable).cloned().collect()
    }
    fn default_calendar(&self) -> Option<Calendar> {
        let w = self.writable();
        let last: String = self.store.get(store::LAST_CAL).unwrap_or_default();
        w.iter().find(|c| c.id == last).or(w.first()).cloned()
    }

    /// The line as understood: the event, its preview text, or why it can't be added.
    fn quick_understood(&self) -> (Option<NewEvent>, String, String, slint::Color) {
        let line = self.ui().global::<S>().get_q_text().trim().to_string();
        let accent = self.palette().accent;
        if line.is_empty() {
            return (None, String::new(), String::new(), accent);
        }
        let q = parse_quick(&line, now());
        let w = self.writable();
        let cal = match &q.calendar {
            Some(name) => find_calendar(&w, name).cloned(),
            None => self.default_calendar(),
        };
        if q.title.is_empty() {
            return (None, String::new(), "Add a title".into(), accent);
        }
        let Some(cal) = cal else {
            return (None, String::new(), q.calendar.as_ref().map(|c| format!("No writable calendar called \"{c}\"")).unwrap_or("No calendar to add to".into()), accent);
        };
        let rep = q.recurrence.as_ref().map(|r| {
            REPEAT_OPTIONS.iter().find(|o| o.rec == Some((r.freq, r.interval))).map(|o| o.label.to_string()).unwrap_or_else(|| {
                let unit = match r.freq {
                    Freq::Daily | Freq::Weekdays => "day",
                    Freq::Weekly => "week",
                    Freq::Monthly => "month",
                    Freq::Yearly => "year",
                };
                format!("Every {} {unit}s", r.interval)
            })
        });
        let preview = CalEvent::simple("", &q.title, &cal.id, q.start, q.end, q.all_day);
        let text = [Some(q.title.clone()), Some(when_text(&preview)), Some(cal.name.clone()), rep].into_iter().flatten().collect::<Vec<_>>().join("  ·  ");
        let ev = NewEvent { title: q.title, calendar_id: cal.id.clone(), start: q.start, end: q.end, all_day: q.all_day, recurrence: q.recurrence, extras: Extras::default() };
        (Some(ev), text, String::new(), hex(&cal.color))
    }

    pub fn quick_show(&self) {
        let (_, text, err, color) = self.quick_understood();
        let ui = self.ui();
        let g = ui.global::<S>();
        g.set_q_preview(ss(&text));
        g.set_q_color(color);
        g.set_q_err(!err.is_empty());
        g.set_q_status(ss(if !err.is_empty() {
            err
        } else if !text.is_empty() {
            "Enter adds it".into()
        } else {
            "e.g. Lunch with Sam fri 1pm for 2h #personal  ·  Standup every weekday 9:30am".into()
        }));
    }

    /// Close at once and add behind it; if that fails, come back with the line and the reason.
    fn quick_submit(self: &Rc<Self>) {
        let (ev, ..) = self.quick_understood();
        let Some(ev) = ev else { return self.quick_show() };
        let line = self.ui().global::<S>().get_q_text().to_string();
        self.ov.borrow_mut().quick = false;
        self.closed();
        let done = self.saving("Adding…");
        let me = self.clone();
        spawn(async move {
            let cal = ev.calendar_id.clone();
            match me.p.create_event(ev).await {
                Ok(_) => {
                    me.store.set(store::LAST_CAL, &cal);
                    done();
                    me.load(Scroll::Keep, false);
                }
                Err(e) => {
                    done();
                    if me.modal_open() {
                        return me.notify(&format!("\"{line}\" was not added: {e}"));
                    }
                    me.ui().global::<S>().set_q_text(ss(&line));
                    me.ov.borrow_mut().quick = true;
                    me.sync_overlays();
                    me.quick_show();
                    let ui = me.ui();
                    let g = ui.global::<S>();
                    g.set_q_err(true);
                    g.set_q_status(ss(e));
                }
            }
        });
    }

    // ---------- the event form ----------

    fn form_texts(&self, title: &str, date: &str, start: &str, len: &str, until: &str, loc: &str, notes: &str) {
        let ui = self.ui();
        let g = ui.global::<S>();
        g.set_f_title(ss(title));
        g.set_f_date(ss(date));
        g.set_f_start(ss(start));
        g.set_f_len(ss(len));
        g.set_f_until(ss(until));
        g.set_f_loc(ss(loc));
        g.set_f_notes(ss(notes));
    }

    /// Location, notes, color, free/busy and reminders: from an event, or blank.
    fn fill_extras(&self, f: &mut FormSt, ev: Option<&CalEvent>) {
        let g = self.ui();
        let g = g.global::<S>();
        g.set_f_loc(ss(ev.and_then(|e| e.location.clone()).unwrap_or_default()));
        g.set_f_notes(ss(ev.and_then(|e| e.description.as_deref().map(plain_text)).unwrap_or_default()));
        f.idx[COLOR] = ev.and_then(|e| e.color_id.as_deref()).and_then(|id| EVENT_COLORS.iter().position(|c| c.id == id)).map(|i| i + 1).unwrap_or(0);
        f.idx[BUSY] = usize::from(ev.is_some_and(|e| e.transparent));
        let r = ev.and_then(|e| e.reminders.clone());
        let usual = reminder_choices();
        f.own_reminders = r.clone().filter(|r| !usual.iter().any(|(_, v)| v.as_ref() == Some(r)));
        f.idx[REM] = f.rem_items().iter().position(|(_, v)| *v == r).unwrap_or(0);
    }

    fn extras_now(&self, f: &FormSt) -> ExtrasNow {
        let ui = self.ui();
        let g = ui.global::<S>();
        let opt = |s: SharedString| Some(s.trim().to_string()).filter(|s| !s.is_empty());
        ExtrasNow {
            location: opt(g.get_f_loc()),
            description: opt(g.get_f_notes()),
            color_id: (f.idx[COLOR] > 0).then(|| EVENT_COLORS[f.idx[COLOR] - 1].id.to_string()),
            transparent: f.idx[BUSY] == 1,
            reminders: f.rem_items().get(f.idx[REM]).and_then(|(_, v)| v.clone()),
        }
    }

    /// Fill date / start / length from the event (or, for "all events", from the series).
    fn fill_times(&self, f: &mut FormSt) {
        let FormMode::Edit { src, .. } = &f.mode else { return };
        let t = match &src.series {
            Some(s) if f.idx[SCOPE] == 1 => s.times.clone(),
            _ => src.one.clone(),
        };
        let date = fmt_key(t.start);
        let start = if t.all_day { String::new() } else { hm(t.start) };
        let len = fmt_len(t.start, t.end, t.all_day);
        let ui = self.ui();
        let g = ui.global::<S>();
        g.set_f_date(ss(&date));
        g.set_f_start(ss(&start));
        g.set_f_len(ss(&len));
        f.filled = Some(Filled { date, start, len });
    }

    fn remember_filled(&self, f: &mut FormSt) {
        let ui = self.ui();
        let g = ui.global::<S>();
        f.filled = Some(Filled { date: g.get_f_date().into(), start: g.get_f_start().into(), len: g.get_f_len().into() });
    }

    fn new_form(&self, mode: FormMode, heading: &str) -> FormSt {
        FormSt { mode, custom_rule: false, filled: None, cals: self.writable(), own_reminders: None, initial_extras: None, idx: [0; 6], open_sel: None, heading: heading.into(), status: (String::new(), false) }
    }

    /// Show the form; `pick` chooses the calendar from the list taken now.
    fn show_form(&self, mut f: FormSt, pick: Option<usize>, status: Option<&str>) {
        f.idx[CAL] = pick.unwrap_or(0);
        f.open_sel = None;
        f.status = (status.unwrap_or("").to_string(), false);
        {
            let mut ov = self.ov.borrow_mut();
            ov.form_opened += 1;
            ov.form = Some(f);
        }
        self.refresh_form();
        self.sync_overlays();
        self.focus_field(F_TITLE);
    }

    fn last_used(&self, cals: &[Calendar]) -> Option<usize> {
        let last: String = self.store.get(store::LAST_CAL).unwrap_or_default();
        cals.iter().position(|c| c.id == last)
    }

    pub fn open_form_new(self: &Rc<Self>) {
        self.close_details();
        let mut f = self.new_form(FormMode::New, "New event");
        let draft: Draft = self.store.get(store::DRAFT).unwrap_or_default();
        let default_date = if self.st.borrow().view == View::List { self.today() } else { self.cursor_stop().map(|s| s.day).unwrap_or(self.st.borrow().anchor) };
        let date = if draft.date.is_empty() { fmt_key(default_date) } else { draft.date.clone() };
        self.form_texts(&draft.title, &date, &draft.start, &draft.len, &draft.until, "", "");
        self.fill_extras(&mut f, None);
        let pick = self.last_used(&f.cals);
        self.show_form(f, pick, None);
    }

    /// The add form on a clicked or dragged slot; the draft is left alone.
    pub fn open_form_slot(self: &Rc<Self>, day: Dt, start: String, len: String) {
        self.close_details();
        let mut f = self.new_form(FormMode::Transient, "New event");
        self.form_texts("", &fmt_key(day), &start, &len, "", "", "");
        self.remember_filled(&mut f);
        self.fill_extras(&mut f, None);
        let pick = self.last_used(&f.cals);
        self.show_form(f, pick, None);
    }

    fn open_form_edit(&self, ev: CalEvent, src: EditSource) {
        let rule = src.series.as_ref().map(|s| s.rule.clone());
        let custom = rule.as_ref().is_some_and(|r| r.exotic);
        let keep = REPEAT_OPTIONS.len();
        let initial_rep = if custom { keep } else { crate::recurrence::repeat_index(rule.as_ref().and_then(|r| r.rec.as_ref())) };
        let initial_until = match &rule {
            Some(r) if !r.exotic => until_text(r.rec.as_ref()),
            _ => String::new(),
        };
        let mut f = self.new_form(FormMode::Edit { ev: ev.clone(), src, initial_rep, initial_until: initial_until.clone() }, "Edit event");
        f.custom_rule = custom;
        f.idx[REP] = initial_rep;
        self.form_texts(&ev.title, "", "", "", &initial_until, "", "");
        self.fill_extras(&mut f, Some(&ev));
        f.initial_extras = Some(self.extras_now(&f));
        self.fill_times(&mut f);
        let pick = f.cals.iter().position(|c| c.id == ev.calendar_id);
        self.show_form(f, pick, None);
    }

    /// The add form, prefilled with everything about `ev` (this occurrence's date, the series' repeat rule).
    fn open_form_duplicate(&self, ev: CalEvent, src: EditSource) {
        let mut f = self.new_form(FormMode::Transient, "Duplicate event");
        let t = &src.one;
        let rule = src.series.as_ref().map(|s| s.rule.clone());
        let exotic = rule.as_ref().is_some_and(|r| r.exotic);
        f.idx[REP] = match &rule {
            Some(r) if !exotic => crate::recurrence::repeat_index(r.rec.as_ref()),
            _ => 0,
        };
        let until = match &rule {
            Some(r) if !exotic => until_text(r.rec.as_ref()),
            _ => String::new(),
        };
        self.form_texts(&ev.title, &fmt_key(t.start), &if t.all_day { String::new() } else { hm(t.start) }, &fmt_len(t.start, t.end, t.all_day), &until, "", "");
        self.fill_extras(&mut f, Some(&ev));
        self.remember_filled(&mut f);
        let pick = f.cals.iter().position(|c| c.id == ev.calendar_id).or(self.last_used(&f.cals));
        self.show_form(f, pick, exotic.then_some("This event's custom repeat rule was not copied; set Repeat if you want one."));
    }

    /// Draw the form's selects, rows and status from its state.
    fn refresh_form(&self) {
        let ov = self.ov.borrow();
        let Some(f) = ov.form.as_ref() else { return };
        let ui = self.ui();
        let g = ui.global::<S>();
        let selects: Vec<Select> = (0..6)
            .map(|w| {
                let items = f.items(w);
                let idx = f.idx[w].min(items.len().saturating_sub(1));
                let (label, color) = items.get(idx).cloned().unwrap_or(("None".into(), None));
                Select {
                    label: ss(label),
                    open: f.open_sel == Some(w),
                    idx: idx as i32,
                    color: color.unwrap_or_default(),
                    has_color: color.is_some(),
                    items: model(items.into_iter().map(|(l, c)| SelItem { label: ss(l), color: c.unwrap_or_default(), has_color: c.is_some() }).collect()),
                }
            })
            .collect();
        g.set_f_selects(model(selects));
        g.set_f_heading(ss(&f.heading));
        g.set_f_scope_row(f.is_series());
        g.set_f_rep_row(f.rep_row());
        g.set_f_until_row(f.until_row());
        g.set_f_status(ss(&f.status.0));
        g.set_f_err(f.status.1);
    }

    fn focus_field(&self, i: i32) {
        let ui = self.ui();
        ui.set_form_field(i);
        ui.set_focus_to("form".into());
        ui.set_focus_seq(ui.get_focus_seq() + 1);
    }

    fn form_status(&self, msg: &str, err: bool) {
        if let Some(f) = self.ov.borrow_mut().form.as_mut() {
            f.status = (msg.to_string(), err);
        }
        self.refresh_form();
    }

    fn fail(&self, msg: &str, field: i32) {
        self.form_status(msg, true);
        self.focus_field(field);
    }

    pub fn close_form(&self) {
        self.ov.borrow_mut().form = None;
        self.closed();
    }

    /// Typing in a field: the add form keeps its draft.
    pub fn form_edited(&self, _field: &str) {
        let is_new = self.ov.borrow().form.as_ref().is_some_and(|f| matches!(f.mode, FormMode::New));
        if is_new {
            self.save_draft();
        }
    }

    fn save_draft(&self) {
        let ui = self.ui();
        let g = ui.global::<S>();
        let d = Draft { title: g.get_f_title().into(), date: g.get_f_date().into(), start: g.get_f_start().into(), len: g.get_f_len().into(), until: g.get_f_until().into() };
        self.store.set(store::DRAFT, &d);
    }

    fn clear_form(&self) {
        let is_new = self.ov.borrow().form.as_ref().is_some_and(|f| matches!(f.mode, FormMode::New));
        if !is_new {
            return;
        }
        self.form_texts("", "", "", "", "", "", "");
        {
            let mut ov = self.ov.borrow_mut();
            let f = ov.form.as_mut().unwrap();
            f.idx[REP] = 0;
            f.idx[COLOR] = 0;
            f.idx[BUSY] = 0;
            f.idx[REM] = 0;
            f.own_reminders = None;
        }
        self.save_draft();
        self.form_status("Draft cleared", false);
        self.focus_field(F_TITLE);
    }

    /// Choose item `i` of select `w` (it then closes), or with -1 open / close it, -2 close it.
    pub fn select_click(&self, w: i32, i: i32) {
        let w = w as usize;
        {
            let mut ov = self.ov.borrow_mut();
            let Some(f) = ov.form.as_mut() else { return };
            match i {
                -1 => f.open_sel = if f.open_sel == Some(w) || f.items(w).is_empty() { None } else { Some(w) },
                -2 => {
                    if f.open_sel == Some(w) {
                        f.open_sel = None
                    }
                }
                i => {
                    f.open_sel = None;
                    drop(ov);
                    self.select_set(w, i as i64);
                    self.focus_field(field_of_select(w));
                    return;
                }
            }
        }
        self.refresh_form();
    }

    fn select_set(&self, w: usize, i: i64) {
        {
            let mut ov = self.ov.borrow_mut();
            let Some(f) = ov.form.as_mut() else { return };
            let n = f.items(w).len() as i64;
            if n == 0 {
                return;
            }
            f.idx[w] = i.rem_euclid(n) as usize;
            if w == SCOPE {
                let mut fc = f.clone();
                drop(ov);
                self.fill_times(&mut fc);
                if let Some(f) = self.ov.borrow_mut().form.as_mut() {
                    f.filled = fc.filled;
                }
            }
        }
        self.refresh_form();
    }

    fn form_key(self: &Rc<Self>, field: i32, text: &str, ctrl: bool, shift: bool) -> bool {
        let k = key_of(text, shift);
        let (open_sel, order, notes_lines) = {
            let ov = self.ov.borrow();
            let Some(f) = ov.form.as_ref() else { return false };
            (f.open_sel, f.order(), self.ui().global::<S>().get_f_notes().contains('\n'))
        };
        let sel = select_of_field(field);
        if k == ESC {
            if let Some(w) = open_sel {
                self.select_click(w as i32, -2);
            } else {
                self.close_form();
            }
            return true;
        }
        if ctrl && (k == "l" || k == "L") {
            self.clear_form();
            return true;
        }
        if ctrl {
            return false;
        }
        // an open list: move in it, Enter / Space chooses
        if let (Some(w), Some(s)) = (open_sel, sel)
            && w == s
        {
            let cur = self.ov.borrow().form.as_ref().map(|f| f.idx[w] as i64).unwrap_or(0);
            match k.as_str() {
                DOWN | "j" => self.select_set(w, cur + 1),
                UP | "k" => self.select_set(w, cur - 1),
                ENTER | " " => self.select_click(w as i32, -2),
                _ => return true,
            }
            return true;
        }
        if let Some(s) = sel {
            let cur = self.ov.borrow().form.as_ref().map(|f| f.idx[s] as i64).unwrap_or(0);
            match k.as_str() {
                " " => {
                    self.select_click(s as i32, -1);
                    return true;
                }
                RIGHT | "l" => {
                    self.select_set(s, cur + 1);
                    return true;
                }
                LEFT | "h" => {
                    self.select_set(s, cur - 1);
                    return true;
                }
                _ => {}
            }
        }
        match k.as_str() {
            ENTER => {
                if shift && field == F_NOTES {
                    return false; // a new line in the notes
                }
                self.form_submit();
                true
            }
            TAB | BACKTAB | DOWN | UP => {
                if (k == DOWN || k == UP) && field == F_NOTES && notes_lines {
                    return false;
                }
                let back = k == UP || k == BACKTAB || (k == TAB && shift);
                let i = order.iter().position(|&x| x == field);
                let n = order.len();
                let next = match i {
                    Some(i) => order[(i + if back { n - 1 } else { 1 }) % n],
                    None => F_TITLE,
                };
                self.focus_field(next);
                true
            }
            _ => false,
        }
    }

    fn form_submit(self: &Rc<Self>) {
        let Some(f) = self.ov.borrow().form.clone() else { return };
        let ui = self.ui();
        let g = ui.global::<S>();
        let title = g.get_f_title().trim().to_string();
        if title.is_empty() {
            return self.fail("Give it a title", F_TITLE);
        }
        let today = now();
        let Some(date) = parse_date(&g.get_f_date(), start_of_day(today), today) else { return self.fail("Date: yyyy-mm-dd, mm-dd, +N, tomorrow", 2) };
        let Some(time) = parse_time(&g.get_f_start()) else { return self.fail("Time: 14:30 or 2:30pm (blank = all day)", 3) };
        let all_day = time == StartTime::AllDay;
        let dur = form_length(&g.get_f_len(), all_day, f.filled.as_ref());
        if dur < 0 {
            return self.fail(if all_day { "All day: length is a number of days, like 2" } else { "Length: 90, 45m, 1h30" }, 4);
        }
        let Some(calendar) = f.cals.get(f.idx[CAL]).cloned() else { return self.fail("No calendar to add to", F_CAL) };
        if let FormMode::Edit { ev, .. } = &f.mode
            && calendar.id != ev.calendar_id
            && f.is_series()
            && f.idx[SCOPE] == 0
        {
            return self.fail("A repeating event moves as a whole: set Change to \"All events in the series\"", F_SCOPE);
        }

        let keep = f.keep();
        let mut recurrence: Option<Recurrence> = None;
        let opt = if f.idx[REP] < keep { REPEAT_OPTIONS[f.idx[REP]].rec } else { None };
        if let Some((freq, interval)) = opt
            && f.rep_row()
        {
            let mut r = Recurrence::every(freq, interval);
            let u = g.get_f_until().trim().to_lowercase();
            if let Some(n) = u.strip_suffix('x').and_then(|n| n.parse::<u32>().ok()) {
                r.count = Some(n);
            } else if !u.is_empty() {
                let Some(until) = parse_date(&u, date, today) else { return self.fail("Until: a date, 10x for 10 times, or blank", F_UNTIL) };
                if until < date {
                    return self.fail("Until is before the start date", F_UNTIL);
                }
                r.until = Some(until);
            }
            recurrence = Some(r);
        }

        let (start, end) = match time {
            StartTime::AllDay => (date, add_days(date, dur)),
            StartTime::At(h, m) => {
                let s = local(date.year(), date.month(), date.day(), h, m);
                (s, s + Duration::minutes(dur))
            }
        };
        let x = self.extras_now(&f);

        if let FormMode::Edit { ev, src, initial_rep, initial_until } = &f.mode {
            // only send a repeat rule when it was actually changed: re-sending would drop the series' skipped dates
            let changed = f.idx[REP] != *initial_rep || (f.idx[REP] > 0 && f.idx[REP] < keep && g.get_f_until().trim() != initial_until);
            let times_changed = match &f.filled {
                None => true,
                Some(fl) => g.get_f_date().as_str() != fl.date || g.get_f_start().as_str() != fl.start || g.get_f_len().as_str() != fl.len,
            };
            let init = f.initial_extras.clone().unwrap_or(ExtrasNow { location: None, description: None, color_id: None, transparent: false, reminders: None });
            let extras = Extras {
                location: (x.location != init.location).then(|| x.location.clone()),
                description: (x.description != init.description).then(|| x.description.clone()),
                color_id: (x.color_id != init.color_id).then(|| x.color_id.clone()),
                transparent: (x.transparent != init.transparent).then_some(x.transparent),
                reminders: (x.reminders != init.reminders).then(|| x.reminders.clone()),
            };
            let patch = EditPatch {
                title,
                calendar_id: calendar.id.clone(),
                start,
                end,
                all_day,
                times_changed,
                recurrence: if changed && !f.one_of_series() && f.idx[REP] < keep { RecurrencePatch::Set(recurrence) } else { RecurrencePatch::Keep },
                extras,
            };
            let scope = if src.series.is_some() && f.idx[SCOPE] == 1 { Scope::All } else { Scope::One };
            let (ev, src) = (ev.clone(), src.clone());
            let me = self.clone();
            self.in_background("Saving…", f, Box::pin(async move { me.p.update_event(&ev, &src, &patch, scope).await }));
        } else {
            // only what was set: a new event otherwise follows its calendar's defaults
            let ev = NewEvent {
                title,
                calendar_id: calendar.id.clone(),
                start,
                end,
                all_day,
                recurrence,
                extras: Extras {
                    location: x.location.clone().map(Some),
                    description: x.description.clone().map(Some),
                    color_id: x.color_id.clone().map(Some),
                    transparent: x.transparent.then_some(true),
                    reminders: x.reminders.clone().map(Some),
                },
            };
            let me = self.clone();
            let cal_id = calendar.id.clone();
            self.in_background(
                &format!("Adding to {}…", calendar.name),
                f,
                Box::pin(async move {
                    me.p.create_event(ev).await?;
                    me.store.set(store::LAST_CAL, &cal_id);
                    Ok(())
                }),
            );
        }
    }

    /// Close the form at once and save behind it, with `label` in the header. If saving fails the
    /// form comes back as it was, with the reason.
    fn in_background(self: &Rc<Self>, label: &str, f: FormSt, save: futures::future::LocalBoxFuture<'static, Result<(), String>>) {
        let ui = self.ui();
        let g = ui.global::<S>();
        let texts: [String; 7] = [g.get_f_title(), g.get_f_date(), g.get_f_start(), g.get_f_len(), g.get_f_until(), g.get_f_loc(), g.get_f_notes()].map(|s| s.to_string());
        let opened = self.ov.borrow().form_opened;
        let kept_draft = matches!(f.mode, FormMode::New);
        let draft: Draft = self.store.get(store::DRAFT).unwrap_or_default();
        if kept_draft {
            self.store.set(store::DRAFT, &Draft::default());
        }
        self.close_form();
        let done = self.saving(label);
        let me = self.clone();
        spawn(async move {
            let r = save.await;
            done();
            match r {
                Ok(()) => me.load(Scroll::Keep, false),
                Err(message) => {
                    if me.ov.borrow().form_opened == opened && !me.modal_open() {
                        if kept_draft {
                            me.store.set(store::DRAFT, &draft);
                        }
                        let [t, d, s, l, u, lo, n] = texts;
                        me.form_texts(&t, &d, &s, &l, &u, &lo, &n);
                        let mut f = f;
                        f.status = (message, true);
                        f.open_sel = None;
                        me.ov.borrow_mut().form = Some(f);
                        me.refresh_form();
                        me.sync_overlays();
                        me.focus_field(F_TITLE);
                    } else {
                        // something else is on screen: say so, and keep a new event's draft if there is room
                        let saved: Draft = me.store.get(store::DRAFT).unwrap_or_default();
                        if kept_draft && saved.title.is_empty() {
                            me.store.set(store::DRAFT, &draft);
                        }
                        me.notify(&format!("{} was not saved: {message}", if texts[0].is_empty() { "The event" } else { &texts[0] }));
                    }
                }
            }
        });
    }

    // ---------- right-click menu ----------

    pub fn ev_menu(self: &Rc<Self>, key: &str, x: f32, y: f32) {
        let (shown, items) = self.stops();
        let Some(stop) = items.into_iter().find(|s| s.key == key) else { return };
        self.open_menu(shown[stop.ev].clone(), x, y);
    }

    pub fn list_menu(self: &Rc<Self>, i: i32, x: f32, y: f32) {
        self.st.borrow_mut().cursor = i as usize;
        self.render(Scroll::Keep);
        let ev = self.cursor_event();
        if let Some(ev) = ev {
            self.open_menu(ev, x, y);
        }
    }

    fn menu_entries(&self, ev: &CalEvent) -> Vec<(String, bool)> {
        let ro = self.is_read_only(ev);
        vec![(if ro { "Edit (read-only calendar)".into() } else { "Edit event…".into() }, ro), ("Duplicate…".into(), false), ("Delete…".into(), ro)]
    }

    fn open_menu(&self, ev: CalEvent, x: f32, y: f32) {
        self.close_details();
        let entries = self.menu_entries(&ev);
        let cur = entries.iter().position(|e| !e.1).unwrap_or(0);
        let ui = self.ui();
        let g = ui.global::<S>();
        g.set_menu_items(model(entries.iter().map(|(l, d)| MenuEntry { label: ss(l), disabled: *d }).collect()));
        g.set_menu_cur(cur as i32);
        g.set_menu_x(x);
        g.set_menu_y(y);
        self.ov.borrow_mut().menu = Some(MenuSt { ev, cur });
        self.sync_overlays();
    }

    pub fn close_menu(&self) {
        if self.ov.borrow_mut().menu.take().is_some() {
            self.closed();
        }
    }

    pub fn menu_pick(self: &Rc<Self>, i: i32) {
        let Some(m) = self.ov.borrow_mut().menu.take() else { return };
        self.closed();
        if self.menu_entries(&m.ev).get(i as usize).is_none_or(|e| e.1) {
            return;
        }
        match i {
            0 => self.start_edit(m.ev),
            1 => self.start_duplicate(m.ev),
            _ => self.start_delete(m.ev),
        }
    }

    fn menu_key(self: &Rc<Self>, k: &str, shift: bool) -> bool {
        let Some((ev, cur)) = self.ov.borrow().menu.as_ref().map(|m| (m.ev.clone(), m.cur)) else { return false };
        let enabled: Vec<usize> = self.menu_entries(&ev).iter().enumerate().filter(|(_, e)| !e.1).map(|(i, _)| i).collect();
        let at = enabled.iter().position(|&i| i == cur).unwrap_or(0);
        let n = enabled.len().max(1);
        let next = match k {
            ESC => {
                self.close_menu();
                return true;
            }
            ENTER => {
                self.menu_pick(cur as i32);
                return true;
            }
            DOWN | "j" => enabled.get((at + 1) % n),
            TAB if !shift => enabled.get((at + 1) % n),
            UP | "k" | BACKTAB | TAB => enabled.get((at + n - 1) % n),
            _ => return false,
        };
        if let Some(&i) = next {
            if let Some(m) = self.ov.borrow_mut().menu.as_mut() {
                m.cur = i;
            }
            self.ui().global::<S>().set_menu_cur(i as i32);
        }
        true
    }

    /// A click on the dimmed backdrop of a dialog.
    pub fn backdrop(self: &Rc<Self>, name: &str) {
        match name {
            "form" => self.close_form(),
            "details" => self.close_details(),
            "menu" => self.close_menu(),
            "search" => {
                self.ov.borrow_mut().search = None;
                self.closed();
            }
            "quick" => {
                self.ov.borrow_mut().quick = false;
                self.closed();
            }
            "goto" => {
                self.ov.borrow_mut().goto = false;
                self.closed();
            }
            "settings" => {
                self.ov.borrow_mut().settings = None;
                self.closed();
            }
            "picker" => {
                self.ov.borrow_mut().picker = None;
                self.closed();
            }
            "confirm" => self.confirm_finish(None),
            "signin" => self.close_signin(),
            "help" => self.toggle_help(),
            _ => {}
        }
    }

    // ---------- help ----------

    pub fn toggle_help(&self) {
        let open = !self.ov.borrow().help;
        self.ov.borrow_mut().help = open;
        if open {
            let ctx = {
                let ov = self.ov.borrow();
                if ov.form.is_some() {
                    "form"
                } else if ov.picker.is_some() {
                    "calendars"
                } else {
                    match self.st.borrow().view {
                        View::Week => "week",
                        View::Day => "day",
                        View::Month => "month",
                        View::Year => "year",
                        View::List => "list",
                    }
                }
            };
            let ui = self.ui();
            let g = ui.global::<S>();
            g.set_help_title(ss(format!("Shortcuts – {}", if ctx == "form" { "add / edit event" } else { ctx })));
            g.set_help_stamp(ss(concat!("calibre ", env!("CARGO_PKG_VERSION"))));
            g.set_help_sections(model(help_sections(ctx)));
        }
        self.sync_overlays();
    }

    /// The month view: a day cell was clicked.
    pub fn cell_click(self: &Rc<Self>, i: i32) {
        let (anchor, ws) = (self.st.borrow().anchor, self.st.borrow().settings.week_start);
        if let Some(&d) = month_cells(anchor, ws).get(i as usize) {
            self.set_view(View::Day, Some(d));
        }
    }
}

fn help_sections(ctx: &str) -> Vec<HelpSection> {
    let ev_keys: &[(&str, &str)] = &[
        ("Tab · Shift+Tab", "Next / previous event, starting at the day cursor"),
        ("Space · o", "Details of the selected event"),
        ("e · Enter", "Edit the selected event"),
        ("y", "Duplicate it (opens the add form, filled in)"),
        ("x · Delete", "Delete it (asks first)"),
        ("Esc", "Hide the event / day cursor"),
    ];
    let common: &[(&str, &str)] = &[
        ("v", "Choose which calendars to show"),
        ("b", "Show / hide the sidebar"),
        ("a", "Add an event"),
        ("A", "Quick add from one line (\"lunch fri 1pm #work\")"),
        ("/", "Search events"),
        ("g", "Go to a date"),
        ("Click", "An event's details (join, answer, edit...)"),
        ("Right-click", "Edit / Duplicate / Delete an event"),
        ("Ctrl+I", "Settings (theme, default view, week start, clock, Shamsi, sidebar)"),
        ("r", "Refresh from Google"),
        ("Ctrl+/", "Show / hide this help"),
    ];
    let sec = |title: &str, rows: &[(&str, &str)], plain: bool| HelpSection {
        title: ss(title),
        rows: model(rows.iter().map(|(k, w)| HelpRow { keys: model(if plain { vec![ss(k)] } else { k.split(" · ").map(ss).collect() }), what: ss(w), plain }).collect()),
    };
    match ctx {
        "week" => vec![
            sec(
                "WEEK",
                &[
                    ("h l · ← →", "Select the previous / next day"),
                    ("j k · ↓ ↑", "Scroll"),
                    ("a", "Add an event on the selected day"),
                    ("Enter", "Open the selected day (or edit the event)"),
                    ("H · L", "Previous / next week"),
                    ("t", "Jump to today"),
                    ("J", "Scroll to the bottom"),
                    ("K", "Scroll to the top (all-day items)"),
                    ("- · =", "Zoom out / in"),
                    ("0", "Reset zoom"),
                    ("d", "Day view (of the selected event's day)"),
                    ("m", "Month view"),
                    ("Y", "Year view"),
                    ("s", "List (schedule) view"),
                    ("Click · Drag", "On an empty slot: add an event there"),
                    ("Drag an event", "Move it (its bottom edge: change its length)"),
                ],
                false,
            ),
            sec("EVERYWHERE", common, false),
            sec("SELECTED EVENT", ev_keys, false),
        ],
        "day" => vec![
            sec(
                "DAY",
                &[
                    ("j k · ↓ ↑", "Scroll"),
                    ("H · L", "Previous / next day"),
                    ("t", "Jump to today"),
                    ("J · K", "Bottom / top (all-day items)"),
                    ("- · =", "Zoom out / in"),
                    ("0", "Reset zoom"),
                    ("w · d", "Week view"),
                    ("m", "Month view"),
                    ("Y", "Year view"),
                    ("s", "List (schedule) view"),
                    ("Click · Drag", "On an empty slot: add an event there"),
                    ("Drag an event", "Move it (its bottom edge: change its length)"),
                ],
                false,
            ),
            sec("EVERYWHERE", common, false),
            sec("SELECTED EVENT", ev_keys, false),
        ],
        "month" => vec![
            sec(
                "MONTH",
                &[
                    ("h l · ← →", "Select the previous / next day"),
                    ("j k · ↓ ↑", "Select the week below / above"),
                    ("H · L", "Previous / next month"),
                    ("t · 0", "Today"),
                    ("Enter", "Open the selected day (or event)"),
                    ("d", "Day view of the selection"),
                    ("w · m", "Week view"),
                    ("Y", "Year view"),
                    ("s", "List (schedule) view"),
                    ("Click a day", "Open that day"),
                ],
                false,
            ),
            sec("EVERYWHERE", common, false),
            sec("SELECTED EVENT", ev_keys, false),
        ],
        "list" => vec![
            sec(
                "LIST",
                &[
                    ("j k · ↓ ↑", "Move the cursor"),
                    ("Space", "Select (moves down)"),
                    ("x · d", "Dismiss selected / current"),
                    ("u", "Undo dismiss"),
                    ("Enter", "Open in Google Calendar"),
                    ("e", "Edit the event"),
                    ("y", "Duplicate the event"),
                    ("Delete", "Delete the event (asks first)"),
                    ("w · s", "Week view"),
                    ("m", "Month view"),
                    ("Y", "Year view"),
                ],
                false,
            ),
            sec("EVERYWHERE", common, false),
        ],
        "year" => vec![
            sec(
                "YEAR",
                &[
                    ("h l · ← →", "Select the previous / next day"),
                    ("j k · ↓ ↑", "Select the week below / above"),
                    ("H · L", "Previous / next year"),
                    ("t · 0", "Today"),
                    ("Enter · d", "Open the selected day"),
                    ("w · Y", "Week view"),
                    ("m", "Month view"),
                    ("s", "List (schedule) view"),
                    ("Click", "On a day or a month's name: open it"),
                ],
                false,
            ),
            sec("EVERYWHERE", common, false),
        ],
        "calendars" => vec![sec(
            "CALENDARS",
            &[("j k · ↓ ↑", "Move"), ("Space · Enter", "Show / hide the calendar"), ("a", "Show all calendars"), ("Esc · v", "Close"), ("Ctrl+/", "Show / hide this help")],
            false,
        )],
        _ => vec![
            sec(
                "ADD / EDIT EVENT",
                &[("Enter", "Add / save the event"), ("Tab · Shift+Tab", "Next / previous field"), ("↑ ↓", "Move between fields"), ("Esc", "Close (draft is kept)"), ("Ctrl+L", "Clear the draft"), ("Ctrl+/", "Show / hide this help")],
                false,
            ),
            sec("LISTS (CALENDAR, REPEAT...)", &[("Space", "Open the list"), ("j k · ↑ ↓", "Move in the open list"), ("Enter · Space", "Choose"), ("h l · ← →", "Change without opening")], false),
            sec(
                "FIELD FORMATS",
                &[("Date", "2026-12-08 · 12-08 · +3 · today · tomorrow"), ("Start", "14:30 · 2:30pm · blank = all day"), ("Length", "60 · 45m · 1h30 (days if all day)"), ("Until", "blank = forever · a date · 10x = 10 times")],
                true,
            ),
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slots_from_clicks_and_drags() {
        // a click: the half hour under it, one hour long
        assert_eq!(slot_from_drag(100.0, 102.0, 40.0), (150, 60));
        // a drag: snapped outward to quarter hours
        assert_eq!(slot_from_drag(100.0, 170.0, 40.0), (150, 105));
        // dragged upward works too
        assert_eq!(slot_from_drag(170.0, 100.0, 40.0), (150, 105));
        // never past the end of the day
        assert_eq!(slot_from_drag(959.0, 961.0, 40.0), (1410, 60));
    }

    #[test]
    fn lengths_and_clocks() {
        assert_eq!(length_of(45), "45m");
        assert_eq!(length_of(120), "2h");
        assert_eq!(length_of(90), "1h30");
        assert_eq!(clock_of(570), "09:30");
    }

    #[test]
    fn html_notes_become_text() {
        assert_eq!(plain_text("a<br>b <b>c</b> &amp; d"), "a\nb c & d");
    }
}
