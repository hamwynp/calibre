//! The app: its state, loading, navigation, and the keys of the main view.
//! `render.rs` turns the state into what the window shows; `overlays.rs` runs the dialogs.

use crate::dates::*;
use crate::layout::{nav_items, NavItem, ListRow, LIST_DAYS};
use crate::overlays::Overlays;
use crate::provider::{is_sign_in, spawn, P};
use crate::store::{self, Settings, Store};
use crate::tasks::keep_task_event;
use crate::types::*;
use crate::{AppWindow, S};
use chrono::Datelike;
use slint::ComponentHandle;
use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

pub const TAB: &str = "\t";
pub const BACKTAB: &str = "\u{19}";
pub const ESC: &str = "\u{1b}";
pub const ENTER: &str = "\n";
pub const UP: &str = "\u{F700}";
pub const DOWN: &str = "\u{F701}";
pub const LEFT: &str = "\u{F702}";
pub const RIGHT: &str = "\u{F703}";
pub const DEL: &str = "\u{7f}";

/// Zoom levels for the time grid (px per hour); 20 shows the whole day at a glance.
pub const ZOOM_LEVELS: [f32; 12] = [14.0, 20.0, 28.0, 36.0, 44.0, 52.0, 60.0, 72.0, 86.0, 102.0, 120.0, 140.0];
pub const DEFAULT_ZOOM: f32 = 20.0;

/// The key as on a US layout when the active layout types something else (Persian): `h` stays
/// `h` whatever letter the key writes, so the shortcuts work without switching layouts.
pub fn key_of(text: &str, shift: bool) -> String {
    let mut it = text.chars();
    let (Some(c), None) = (it.next(), it.next()) else { return text.to_string() };
    if c.is_ascii() || ('\u{F700}'..='\u{F8FF}').contains(&c) {
        return text.to_string();
    }
    if let Some(d) = "۰۱۲۳۴۵۶۷۸۹".chars().position(|x| x == c).or_else(|| "٠١٢٣٤٥٦٧٨٩".chars().position(|x| x == c)) {
        return d.to_string();
    }
    const MAP: &[(char, char)] = &[
        ('ض', 'q'), ('ص', 'w'), ('ث', 'e'), ('ق', 'r'), ('ف', 't'), ('غ', 'y'), ('ع', 'u'), ('ه', 'i'), ('خ', 'o'), ('ح', 'p'), ('ج', '['), ('چ', ']'),
        ('ش', 'a'), ('س', 's'), ('ی', 'd'), ('ي', 'd'), ('ب', 'f'), ('ل', 'g'), ('ا', 'h'), ('ت', 'j'), ('ن', 'k'), ('م', 'l'), ('ک', ';'), ('ك', ';'), ('گ', '\''),
        ('ظ', 'z'), ('ط', 'x'), ('ز', 'c'), ('ر', 'v'), ('ذ', 'b'), ('د', 'n'), ('پ', 'm'), ('و', ','),
    ];
    match MAP.iter().find(|(p, _)| *p == c) {
        Some((_, us)) if shift && us.is_ascii_alphabetic() => us.to_ascii_uppercase().to_string(),
        Some((_, us)) => us.to_string(),
        None => text.to_string(),
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Scroll {
    Keep,
    Top,
    Now,
}

pub struct St {
    pub view: View,
    /// The date being looked at: week = the week containing it, day = that day, month / year = the selected day.
    pub anchor: Dt,
    pub events: Vec<CalEvent>,
    /// Pending tasks (finished ones are never loaded: they just disappear).
    pub tasks: Vec<Task>,
    pub calendars: Vec<Calendar>,
    /// Events of the shown calendars as last drawn (indices in render models point here).
    pub shown: Vec<CalEvent>,
    pub syncing: i32,
    /// What a slow action is doing right now ("Deleting…"), shown in the header.
    pub busy: String,
    /// Saves running behind a closed form, oldest first.
    pub saves: Vec<(u64, String)>,
    pub save_seq: u64,
    /// Waiting for events the cache doesn't have.
    pub loading: bool,
    /// The day the app thinks it is, to notice midnight passing.
    pub last_today: Dt,
    pub load_seq: u64,

    // list view: one cursor, multi-select, dismiss + undo
    pub dismissed: HashSet<String>,
    pub undo: Vec<Vec<String>>,
    pub cursor: usize,
    pub selected: HashSet<String>,
    pub rows: Vec<ListRow>,

    /// Keyboard cursor over events (Tab) in week / day / month: the key of the current stop.
    pub kcur: Option<String>,
    /// The day cursor (week / month / year) only shows once it has been moved; Esc hides it.
    pub day_shown: bool,

    pub hidden: HashSet<String>,
    pub collapsed: HashSet<String>,
    pub sidebar: bool,
    pub settings: Settings,
    pub mini: Dt,
    pub last_anchor_month: (i32, u32),
    pub zoom: f32,

    pub notice: String,
    pub sign_in_prompted: bool,
    pub confirm_sign_out: bool,
    /// Set when the user scrolls or presses a key: stops the re-centring on "now" after launch.
    pub touched: bool,
    /// A drag on the grid is under way: redrawing would cut it off.
    pub dragging: bool,
}

pub struct App {
    pub ui: slint::Weak<AppWindow>,
    pub p: P,
    pub store: Store,
    pub demo: bool,
    pub st: RefCell<St>,
    pub ov: RefCell<Overlays>,
    pub grid_model: Rc<slint::VecModel<crate::GridEvent>>,
    pub timers: RefCell<Vec<slint::Timer>>,
    pub notice_timer: slint::Timer,
    pub sign_out_timer: slint::Timer,
    pub search_timer: slint::Timer,
    pub desk: RefCell<Option<Rc<crate::desktop::Desktop>>>,
}

pub type A = Rc<App>;

impl App {
    pub fn new(ui: &AppWindow, p: P, store: Store, demo: bool) -> A {
        let settings = store.settings();
        set_hour24(settings.hour24);
        let anchor = start_of_day(now());
        let zoom = store.get_num(store::ZOOM).map(|z| z as f32).filter(|z| ZOOM_LEVELS.contains(z)).unwrap_or(DEFAULT_ZOOM);
        let st = St {
            view: settings.default_view,
            anchor,
            events: vec![],
            tasks: vec![],
            calendars: p.cached_calendars(),
            shown: vec![],
            syncing: 0,
            busy: String::new(),
            saves: vec![],
            save_seq: 0,
            loading: false,
            last_today: anchor,
            load_seq: 0,
            dismissed: store.get_set(store::DISMISSED),
            undo: vec![],
            cursor: 0,
            selected: HashSet::new(),
            rows: vec![],
            kcur: None,
            day_shown: false,
            hidden: store.get_set(store::HIDDEN),
            collapsed: store.get_set(store::COLLAPSED),
            sidebar: store.sidebar_shown(),
            settings,
            mini: local(anchor.year(), anchor.month(), 1, 0, 0),
            last_anchor_month: (anchor.year(), anchor.month()),
            zoom,
            notice: String::new(),
            sign_in_prompted: false,
            confirm_sign_out: false,
            touched: false,
            dragging: false,
        };
        let grid_model = Rc::new(slint::VecModel::default());
        ui.global::<S>().set_events(slint::ModelRc::from(grid_model.clone()));
        Rc::new(App {
            ui: ui.as_weak(),
            p,
            store,
            demo,
            st: RefCell::new(st),
            ov: RefCell::new(Overlays::default()),
            grid_model,
            timers: RefCell::new(vec![]),
            notice_timer: slint::Timer::default(),
            sign_out_timer: slint::Timer::default(),
            search_timer: slint::Timer::default(),
            desk: RefCell::new(None),
        })
    }

    pub fn ui(&self) -> AppWindow {
        self.ui.upgrade().expect("window")
    }

    // ---------- errors / sign-in ----------

    /// A short-lived message in the header (click it to dismiss).
    pub fn notify(self: &Rc<Self>, message: &str) {
        self.st.borrow_mut().notice = message.to_string();
        self.ui().global::<S>().set_notice(message.into());
        let me = Rc::downgrade(self);
        self.notice_timer.start(slint::TimerMode::SingleShot, std::time::Duration::from_secs(10), move || {
            if let Some(me) = me.upgrade() {
                me.st.borrow_mut().notice.clear();
                me.ui().global::<S>().set_notice("".into());
            }
        });
    }

    /// Errors starting with "SIGN_IN:" open the sign-in card; everything else shows in the header.
    pub fn show_error(self: &Rc<Self>, e: &str) {
        if is_sign_in(e) {
            self.st.borrow_mut().sign_in_prompted = true;
            if !self.ov.borrow().signin.is_some() {
                self.open_signin(Some(e));
            }
            return;
        }
        self.notify(e);
    }

    /// A background sync can find the sign-in expired: offer to sign in again, once.
    fn prompt_sign_in(self: &Rc<Self>) {
        let error = self.p.sync_status().error;
        match error {
            Some(e) if is_sign_in(&e)
                && !self.st.borrow().sign_in_prompted && !self.modal_open() => {
                    self.show_error(&e);
                }
            None => self.st.borrow_mut().sign_in_prompted = false,
            _ => {}
        }
    }

    /// Show a save in the header until the returned function is called.
    pub fn saving(self: &Rc<Self>, label: &str) -> impl FnOnce() + use<> {
        let id = {
            let mut st = self.st.borrow_mut();
            st.save_seq += 1;
            let id = st.save_seq;
            st.saves.push((id, label.to_string()));
            id
        };
        self.render_status();
        let me = self.clone();
        move || {
            me.st.borrow_mut().saves.retain(|(i, _)| *i != id);
            me.render_status();
        }
    }

    pub fn set_busy(&self, text: &str) {
        self.st.borrow_mut().busy = text.to_string();
        self.render_status();
    }

    pub fn sign_out_clicked(self: &Rc<Self>) {
        if !self.st.borrow().confirm_sign_out {
            self.st.borrow_mut().confirm_sign_out = true;
            let me = Rc::downgrade(self);
            self.sign_out_timer.start(slint::TimerMode::SingleShot, std::time::Duration::from_secs(3), move || {
                if let Some(me) = me.upgrade() {
                    me.st.borrow_mut().confirm_sign_out = false;
                    me.render(Scroll::Keep);
                }
            });
            self.render(Scroll::Keep);
            return;
        }
        self.st.borrow_mut().confirm_sign_out = false;
        self.sign_out_timer.stop();
        let me = self.clone();
        spawn(async move {
            match me.p.sign_out().await {
                Ok(()) => {
                    {
                        let mut st = me.st.borrow_mut();
                        st.load_seq += 1; // drop events still on their way for the old account
                        st.events.clear();
                        st.calendars.clear();
                        st.sign_in_prompted = true;
                    }
                    me.render(Scroll::Keep);
                    me.open_signin(Some("You're signed out. Sign in again to see your calendar."));
                }
                Err(e) => me.show_error(&e),
            }
        });
    }

    // ---------- what range does each view need? ----------

    pub fn today(&self) -> Dt {
        start_of_day(now())
    }
    pub fn week_start(&self) -> Dt {
        let st = self.st.borrow();
        week_start_of(st.anchor, st.settings.week_start)
    }
    pub fn week_days(&self) -> Vec<Dt> {
        let first = self.week_start();
        (0..7).map(|i| add_days(first, i)).collect()
    }
    pub fn month_cells(&self) -> Vec<Dt> {
        let st = self.st.borrow();
        month_cells(st.anchor, st.settings.week_start)
    }

    pub fn range(&self) -> (Dt, Dt) {
        let view = self.st.borrow().view;
        let anchor = self.st.borrow().anchor;
        match view {
            View::Week => (self.week_start(), add_days(self.week_start(), 7)),
            View::Day => (anchor, add_days(anchor, 1)),
            View::Month => {
                let c = self.month_cells();
                (c[0], add_days(c[41], 1))
            }
            View::Year => (local(anchor.year(), 1, 1, 0, 0), local(anchor.year() + 1, 1, 1, 0, 0)),
            View::List => (self.today(), add_days(self.today(), LIST_DAYS + 1)),
        }
    }

    /// Does the visible range contain today? (then we centre on "now", otherwise show 12am)
    pub fn shows_today(&self) -> bool {
        let (from, to) = self.range();
        let t = self.today();
        from <= t && t < to
    }

    pub fn mode_for_nav(&self) -> Scroll {
        let v = self.st.borrow().view;
        if matches!(v, View::Week | View::Day) && self.shows_today() { Scroll::Now } else { Scroll::Top }
    }

    /// Events of the shown calendars, with the synced copies of tasks dropped.
    pub fn visible_events(&self) -> Vec<CalEvent> {
        let st = self.st.borrow();
        let mirror = st.calendars.iter().find(|c| c.name == "Tasks" && c.writable).map(|c| c.id.clone());
        st.events.iter().filter(|e| !st.hidden.contains(&e.calendar_id) && keep_task_event(e, mirror.as_deref(), &st.tasks)).cloned().collect()
    }

    /// Take the provider's latest calendar list (it may have been refreshed along with events).
    fn sync_calendars(&self) {
        let cached = self.p.cached_calendars();
        if !cached.is_empty() {
            self.st.borrow_mut().calendars = cached;
        }
    }

    // ---------- loading ----------

    /// Show a range: what's cached at once, then the provider's answer.
    pub fn load(self: &Rc<Self>, mode: Scroll, force: bool) {
        spawn(self.load_wait(mode, force));
    }

    /// `load`, for callers that wait for the answer. The cached events are drawn right away.
    pub fn load_wait(self: &Rc<Self>, mode: Scroll, force: bool) -> impl std::future::Future<Output = ()> + 'static {
        let seq = {
            let mut st = self.st.borrow_mut();
            st.load_seq += 1;
            st.syncing += 1;
            st.load_seq
        };
        let (from, to) = self.range();
        let (peek, complete) = self.p.peek_events(from, to);
        {
            let mut st = self.st.borrow_mut();
            st.events = peek;
            st.loading = !complete;
        }
        // with everything cached the view can be placed right away (and is then left alone)
        self.render(if complete { mode } else { Scroll::Keep });
        let me = self.clone();
        async move {
            let r = me.p.list_events(from, to, force).await;
            let latest = me.st.borrow().load_seq == seq;
            me.st.borrow_mut().syncing -= 1;
            match r {
                Ok(evs) if latest => me.st.borrow_mut().events = evs,
                Err(e) if latest && is_sign_in(&e) => me.show_error(&e),
                _ => {} // a newer navigation superseded this one; or the header shows why
            }
            me.st.borrow_mut().loading = false;
            me.sync_calendars();
            me.render(if latest && !complete { mode } else { Scroll::Keep });
            me.desktop_refresh();
        }
    }

    /// Refresh without any fuss: the provider fetches only if its cache is getting old, and the
    /// view is redrawn only if something actually changed.
    pub fn quiet_refresh(self: &Rc<Self>) {
        if self.st.borrow().syncing > 0 {
            return;
        }
        let seq = self.st.borrow().load_seq;
        let me = self.clone();
        spawn(async move {
            let shown_now = |me: &App| {
                let st = me.st.borrow();
                serde_json::to_string(&(&st.events, &st.calendars)).unwrap_or_default()
            };
            let before = shown_now(&me);
            let (from, to) = me.range();
            if let Ok(evs) = me.p.list_events(from, to, false).await {
                if me.st.borrow().load_seq != seq {
                    return;
                }
                me.st.borrow_mut().events = evs;
            }
            me.sync_calendars();
            me.prompt_sign_in();
            for n in me.p.take_notices() {
                me.notify(&n);
            }
            if shown_now(&me) != before { me.render(Scroll::Keep) } else { me.render_status() }
        });
    }

    pub fn refresh_tasks(self: &Rc<Self>) {
        if self.demo {
            self.st.borrow_mut().tasks = crate::tasks::demo_tasks(self.today());
            return self.render(Scroll::Keep);
        }
        // `task export` can take a moment: off the UI thread
        let (tx, rx) = futures::channel::oneshot::channel();
        std::thread::spawn(move || {
            let _ = tx.send(crate::tasks::load_tasks());
        });
        let me = self.clone();
        spawn(async move {
            if let Ok(tasks) = rx.await {
                me.st.borrow_mut().tasks = tasks;
                me.render(Scroll::Keep);
            }
        });
    }

    /// Fetch everything again, now.
    pub fn refresh_all(self: &Rc<Self>) {
        self.st.borrow_mut().sign_in_prompted = false;
        self.refresh_tasks();
        self.st.borrow_mut().syncing += 1;
        self.render_status();
        let me = self.clone();
        spawn(async move {
            match me.p.list_calendars().await {
                Ok(c) => me.st.borrow_mut().calendars = c,
                Err(e) if is_sign_in(&e) => me.show_error(&e),
                Err(_) => {}
            }
            me.st.borrow_mut().syncing -= 1;
            me.load(Scroll::Keep, true);
        });
    }

    /// Midnight passed while the app was open: follow along to the new day / week / month.
    pub fn follow_today(self: &Rc<Self>) -> bool {
        let now = self.today();
        let (view, anchor, last, ws) = {
            let st = self.st.borrow();
            (st.view, st.anchor, st.last_today, st.settings.week_start)
        };
        if same_day(now, last) {
            return false;
        }
        let next = rollover(view, anchor, last, now, ws);
        let moved = !same_day(next, anchor);
        {
            let mut st = self.st.borrow_mut();
            st.last_today = now;
            if moved {
                st.kcur = None;
            }
            st.anchor = next;
        }
        self.load(if moved { self.mode_for_nav() } else { Scroll::Keep }, false);
        true
    }

    /// Start the app: draw the cache, then the network; and the timers that keep it fresh.
    pub fn start(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.p.on_update(Rc::new(move || {
            if let Some(me) = weak.upgrade() {
                me.quiet_refresh(); // a background refresh finished
            }
        }));
        let every = |ms: u64, f: Box<dyn Fn(&A)>| {
            let weak = Rc::downgrade(self);
            let t = slint::Timer::default();
            t.start(slint::TimerMode::Repeated, std::time::Duration::from_millis(ms), move || {
                if let Some(me) = weak.upgrade() {
                    f(&me);
                }
            });
            self.timers.borrow_mut().push(t);
        };
        // every minute: keep the "now" line moving and pick up changes made elsewhere
        every(
            60_000,
            Box::new(|me| {
                if me.follow_today() {
                    return;
                }
                if me.ov.borrow().form.is_none() {
                    me.render(Scroll::Keep);
                }
                me.quiet_refresh();
            }),
        );
        every(5 * 60_000, Box::new(|me| me.refresh_tasks()));

        self.refresh_tasks();
        let me = self.clone();
        spawn(async move {
            if me.p.has_auth && !me.p.signed_in().await {
                me.st.borrow_mut().sign_in_prompted = true;
                me.open_signin(None);
                me.render(Scroll::Now);
                return;
            }
            // draws the cached events first; the network is only waited for when there are none
            me.load(Scroll::Now, false);
        });
    }

    // ---------- navigation ----------

    pub fn step(self: &Rc<Self>, dir: i64) {
        let today = self.today();
        {
            let mut st = self.st.borrow_mut();
            st.kcur = None;
            let ws = st.settings.week_start;
            match st.view {
                View::Week => {
                    // like the month: the same weekday stays selected, and the current week selects today
                    let next = add_days(st.anchor, 7 * dir);
                    st.anchor = if same_day(week_start_of(next, ws), week_start_of(today, ws)) { today } else { next };
                }
                View::Day => st.anchor = add_days(st.anchor, dir),
                View::Month => {
                    // keep the same day selected; coming back to the current month selects today
                    let next = add_months(st.anchor, dir as i32);
                    st.anchor = if next.year() == today.year() && next.month() == today.month() { today } else { next };
                }
                View::Year => {
                    let next = add_months(st.anchor, 12 * dir as i32);
                    st.anchor = if next.year() == today.year() { today } else { next };
                }
                View::List => return,
            }
        }
        self.load(self.mode_for_nav(), false);
    }

    /// Week / month / year view: move the selected day, turning the page when it leaves it.
    fn move_day(self: &Rc<Self>, n: i64) {
        let from = self.cursor_stop().map(|s| s.day).unwrap_or(self.st.borrow().anchor);
        let next = add_days(from, n);
        let same_page = {
            let st = self.st.borrow();
            match st.view {
                View::Week => same_day(week_start_of(next, st.settings.week_start), week_start_of(st.anchor, st.settings.week_start)),
                View::Year => next.year() == st.anchor.year(),
                _ => next.month() == st.anchor.month() && next.year() == st.anchor.year(),
            }
        };
        let view = {
            let mut st = self.st.borrow_mut();
            st.kcur = None;
            st.day_shown = true;
            st.anchor = next;
            st.view
        };
        if same_page {
            self.render(Scroll::Keep);
        } else {
            self.load(if view == View::Week { Scroll::Keep } else { Scroll::Top }, false);
        }
    }

    pub fn go_today(self: &Rc<Self>) {
        {
            let mut st = self.st.borrow_mut();
            st.kcur = None;
            st.day_shown = false;
            st.anchor = start_of_day(now());
            if st.view == View::List {
                st.cursor = 0;
            }
        }
        self.load(Scroll::Now, false);
    }

    pub fn set_view(self: &Rc<Self>, v: View, date: Option<Dt>) {
        {
            let mut st = self.st.borrow_mut();
            st.kcur = None;
            st.day_shown = false;
            if let Some(d) = date {
                st.anchor = start_of_day(d);
            }
            st.view = v;
            if v == View::List {
                st.cursor = 0;
                st.selected.clear();
            }
        }
        self.load(self.mode_for_nav(), false);
    }

    pub fn toggle_calendar(self: &Rc<Self>, id: &str) {
        {
            let mut st = self.st.borrow_mut();
            if !st.hidden.remove(id) {
                st.hidden.insert(id.to_string());
            }
            self.store.set_set(store::HIDDEN, &st.hidden);
        }
        self.render(Scroll::Keep);
    }

    pub fn show_all_calendars(self: &Rc<Self>) {
        self.st.borrow_mut().hidden.clear();
        self.store.set_set(store::HIDDEN, &HashSet::new());
        self.render(Scroll::Keep);
    }

    /// A day was picked (mini calendar, go to date): show it in the current view (list -> week).
    pub fn pick_date(self: &Rc<Self>, d: Dt) {
        {
            let mut st = self.st.borrow_mut();
            st.kcur = None;
            // the year view only shows which day was picked by its day cursor
            st.day_shown = st.view == View::Year;
            st.anchor = start_of_day(d);
            if st.view == View::List {
                st.view = View::Week;
            }
        }
        self.load(self.mode_for_nav(), false);
    }

    pub fn toggle_sidebar(self: &Rc<Self>) {
        let on = {
            let mut st = self.st.borrow_mut();
            st.sidebar = !st.sidebar;
            st.sidebar
        };
        self.store.save_sidebar(on);
        self.render(Scroll::Keep);
    }

    pub fn change_settings(self: &Rc<Self>, f: impl FnOnce(&mut Settings)) {
        let (week_moved, s) = {
            let mut st = self.st.borrow_mut();
            let before = st.settings.week_start;
            f(&mut st.settings);
            (before != st.settings.week_start, st.settings.clone())
        };
        self.store.save_settings(&s);
        set_hour24(s.hour24);
        self.apply_theme();
        if let Some(d) = self.desk.borrow().clone() {
            d.settings_changed(self);
        }
        if week_moved { self.load(Scroll::Keep, false) } else { self.render(Scroll::Keep) }
    }

    pub fn apply_theme(&self) {
        let pref = match self.st.borrow().settings.theme {
            store::Theme::Dark => 0,
            store::Theme::Light => 1,
            store::Theme::System => 2,
        };
        self.ui().global::<crate::Theme>().set_preference(pref);
    }

    // ---------- zoom (week / day) ----------

    pub fn fit_px(&self) -> f32 {
        let ui = self.ui();
        let s = ui.global::<S>();
        ((s.get_view_h() - s.get_strip_h()) / 24.0).floor().max(1.0)
    }
    pub fn hour_px(&self) -> f32 {
        self.st.borrow().zoom.max(self.fit_px())
    }

    /// Zoom the time grid, keeping the hour at the middle of the view where it is.
    pub fn zoom(self: &Rc<Self>, dir: i32) {
        if !matches!(self.st.borrow().view, View::Week | View::Day) {
            return;
        }
        let ui = self.ui();
        let s = ui.global::<S>();
        let (top, vh, strip) = (-s.get_scroll_y(), s.get_view_h(), s.get_strip_h());
        let shown = self.hour_px();
        let fit = self.fit_px();
        let zoom = self.st.borrow().zoom;
        let next = match dir {
            0 => {
                if zoom == DEFAULT_ZOOM || shown == DEFAULT_ZOOM.max(fit) {
                    return;
                }
                DEFAULT_ZOOM
            }
            1 => match ZOOM_LEVELS.iter().find(|&&z| z > shown) {
                Some(&z) => z,
                None => return,
            },
            _ => {
                // can't get smaller than the whole day
                let i = ZOOM_LEVELS.iter().position(|&z| z == zoom).unwrap_or(1);
                if zoom <= fit || i == 0 {
                    return;
                }
                ZOOM_LEVELS[i - 1]
            }
        };
        let center_hour = (top + vh / 2.0 - strip) / shown;
        self.st.borrow_mut().zoom = next;
        self.store.set(store::ZOOM, &next);
        self.render(Scroll::Keep);
        let hour = self.hour_px();
        self.set_scroll(strip + center_hour * hour - vh / 2.0);
    }

    /// Scroll the time grid so `top` px is at the top of the view (clamped).
    pub fn set_scroll(&self, top: f32) {
        let ui = self.ui();
        let s = ui.global::<S>();
        let max = (s.get_strip_h() + 24.0 * s.get_hour_px() - s.get_view_h()).max(0.0);
        s.set_scroll_y(-top.clamp(0.0, max));
    }
    fn scroll_by(&self, dy: f32) {
        let ui = self.ui();
        let s = ui.global::<S>();
        self.set_scroll(-s.get_scroll_y() + dy);
    }

    // ---------- list actions ----------

    fn dismiss_selection_or_cursor(self: &Rc<Self>) {
        {
            let mut st = self.st.borrow_mut();
            let keys: Vec<String> = if !st.selected.is_empty() {
                st.selected.iter().cloned().collect()
            } else {
                st.rows.get(st.cursor).filter(|r| r.ev.is_some()).map(|r| vec![r.key.clone()]).unwrap_or_default()
            };
            if keys.is_empty() {
                return;
            }
            for k in &keys {
                st.dismissed.insert(k.clone());
            }
            st.undo.push(keys);
            st.selected.clear();
            self.store.set_set(store::DISMISSED, &st.dismissed);
        }
        self.render(Scroll::Keep);
    }

    fn undo_dismiss(self: &Rc<Self>) {
        {
            let mut st = self.st.borrow_mut();
            let Some(keys) = st.undo.pop() else { return };
            for k in keys {
                st.dismissed.remove(&k);
            }
            self.store.set_set(store::DISMISSED, &st.dismissed);
        }
        self.render(Scroll::Keep);
    }

    fn open_row_in_google(&self) {
        let st = self.st.borrow();
        let Some(r) = st.rows.get(st.cursor) else { return };
        let url = format!("https://calendar.google.com/calendar/u/0/r/day/{}/{}/{}", r.date.year(), r.date.month(), r.date.day());
        let _ = open::that_detached(url);
    }

    fn toggle_select(self: &Rc<Self>) {
        {
            let mut st = self.st.borrow_mut();
            let Some(key) = st.rows.get(st.cursor).map(|r| r.key.clone()) else { return };
            if !st.selected.remove(&key) {
                st.selected.insert(key);
            }
            st.cursor = (st.cursor + 1).min(st.rows.len().saturating_sub(1));
        }
        self.render(Scroll::Keep);
    }

    // ---------- the Tab cursor ----------

    pub fn visible_days(&self) -> Vec<Dt> {
        let (view, anchor) = (self.st.borrow().view, self.st.borrow().anchor);
        match view {
            View::Week => self.week_days(),
            View::Day => vec![anchor],
            View::Month => self.month_cells(),
            // no event cursor in the year (it only marks busy days) or the list (it has its own)
            View::Year | View::List => vec![],
        }
    }

    pub fn stops(&self) -> (Vec<CalEvent>, Vec<NavItem>) {
        let shown = self.visible_events();
        let items = nav_items(&shown, &self.visible_days());
        (shown, items)
    }

    pub fn cursor_stop(&self) -> Option<NavItem> {
        let k = self.st.borrow().kcur.clone()?;
        self.stops().1.into_iter().find(|s| s.key == k)
    }

    /// The event the keyboard is on: the Tab cursor, or the highlighted row in the list view.
    pub fn cursor_event(&self) -> Option<CalEvent> {
        if self.st.borrow().view == View::List {
            let st = self.st.borrow();
            return st.rows.get(st.cursor).and_then(|r| r.ev).and_then(|i| st.shown.get(i).cloned());
        }
        let k = self.st.borrow().kcur.clone()?;
        let (shown, items) = self.stops();
        items.into_iter().find(|s| s.key == k).map(|s| shown[s.ev].clone())
    }

    /// Tab / Shift+Tab: next / previous event in reading order, wrapping around.
    fn move_cursor(self: &Rc<Self>, dir: i64) {
        let (_, all) = self.stops();
        if all.is_empty() {
            return;
        }
        let n = all.len() as i64;
        let (kcur, day_shown, anchor) = {
            let st = self.st.borrow();
            (st.kcur.clone(), st.day_shown, st.anchor)
        };
        let i = kcur.as_ref().and_then(|k| all.iter().position(|s| &s.key == k));
        let mut next = match i {
            None => if dir == 1 { 0 } else { n - 1 },
            Some(i) => (i as i64 + dir + n) % n,
        };
        // from the day cursor: Tab starts at that day's first event (or the next one after it),
        // Shift+Tab at its last (or the one before)
        if i.is_none() && day_shown {
            let from = if dir == 1 { all.iter().position(|s| s.day >= anchor).map(|x| x as i64).unwrap_or(-1) } else { all.iter().filter(|s| s.day <= anchor).count() as i64 - 1 };
            if from >= 0 {
                next = from;
            }
        }
        self.st.borrow_mut().kcur = Some(all[next as usize].key.clone());
        self.render(Scroll::Keep);
        self.reveal_cursor();
    }

    /// Esc: drop the event and day cursors; the hidden day goes back to today if it is on screen.
    fn hide_cursors(self: &Rc<Self>) {
        let t = self.today();
        let ws = self.week_start();
        {
            let mut st = self.st.borrow_mut();
            st.kcur = None;
            st.day_shown = false;
            let shows_now = match st.view {
                View::Week => same_day(week_start_of(t, st.settings.week_start), ws),
                View::Month => t.year() == st.anchor.year() && t.month() == st.anchor.month(),
                View::Year => t.year() == st.anchor.year(),
                _ => false,
            };
            if shows_now {
                st.anchor = t;
            }
        }
        self.render(Scroll::Keep);
    }

    fn sideways(self: &Rc<Self>, dir: i64) {
        if matches!(self.st.borrow().view, View::Week | View::Month | View::Year) {
            self.move_day(dir);
        }
    }

    fn vertical(self: &Rc<Self>, dir: i64) {
        let view = self.st.borrow().view;
        match view {
            View::Month | View::Year => self.move_day(7 * dir),
            View::List => {
                {
                    let mut st = self.st.borrow_mut();
                    st.cursor = (st.cursor as i64 + dir).clamp(0, st.rows.len().saturating_sub(1) as i64) as usize;
                }
                self.render(Scroll::Keep);
            }
            _ => self.scroll_by(60.0 * dir as f32),
        }
    }

    pub fn calendar_of(&self, ev: &CalEvent) -> Option<Calendar> {
        self.st.borrow().calendars.iter().find(|c| c.id == ev.calendar_id).cloned()
    }
    /// Not known to be writable (including while the calendar list is still unknown).
    pub fn is_read_only(&self, ev: &CalEvent) -> bool {
        !self.calendar_of(ev).is_some_and(|c| c.writable)
    }
    pub fn read_only_note(self: &Rc<Self>, ev: &CalEvent) {
        self.notify(if self.calendar_of(ev).is_some() { "That calendar is read-only" } else { "Your calendars are still loading - try again in a moment" });
    }

    /// A dialog or menu has the keyboard.
    pub fn modal_open(&self) -> bool {
        self.ov.borrow().any_open()
    }

    // ---------- keys of the main view ----------

    pub fn key(self: &Rc<Self>, text: &str, ctrl: bool, shift: bool, alt: bool) -> bool {
        self.st.borrow_mut().touched = true;
        if self.global_key(text, ctrl, shift) {
            return true;
        }
        if self.modal_open() || ctrl || alt {
            return false;
        }
        let view = self.st.borrow().view;
        let scrollable = matches!(view, View::Week | View::Day);
        let k = key_of(text, shift);
        match k.as_str() {
            "h" | LEFT => self.sideways(-1),
            "l" | RIGHT => self.sideways(1),
            "j" | DOWN => self.vertical(1),
            "k" | UP => self.vertical(-1),
            "H" => self.step(-1),
            "L" => self.step(1),
            "t" => self.go_today(),
            "0" => {
                if scrollable { self.zoom(0) } else { self.go_today() }
            }
            "-" | "_" => self.zoom(-1),
            "=" | "+" => self.zoom(1),
            "J" if scrollable => self.set_scroll(f32::MAX),
            "K" if scrollable => self.set_scroll(0.0),
            " " => {
                if view == View::List {
                    self.toggle_select();
                } else if let Some(ev) = self.cursor_event() {
                    self.details(ev, None);
                }
            }
            "x" => {
                // list view: hide the row; week / day / month: delete the selected event (asks first)
                if view == View::List {
                    self.dismiss_selection_or_cursor();
                } else if let Some(ev) = self.cursor_event() {
                    self.start_delete(ev);
                }
            }
            "u" if view == View::List => self.undo_dismiss(),
            ENTER => {
                if view == View::List {
                    self.open_row_in_google();
                } else if let Some(ev) = self.cursor_event() {
                    self.start_edit(ev);
                } else if matches!(view, View::Month | View::Week | View::Year) && self.st.borrow().day_shown {
                    let a = self.st.borrow().anchor;
                    self.set_view(View::Day, Some(a));
                }
            }
            TAB | BACKTAB => {
                if view == View::List {
                    return false;
                }
                self.move_cursor(if shift || k == BACKTAB { -1 } else { 1 });
            }
            ESC => {
                if self.st.borrow().kcur.is_none() && !self.st.borrow().day_shown {
                    return false;
                }
                self.hide_cursors();
            }
            "e" => {
                if let Some(ev) = self.cursor_event() {
                    self.start_edit(ev);
                }
            }
            "o" => {
                if let Some(ev) = self.cursor_event() {
                    self.details(ev, None);
                }
            }
            "y" => {
                if let Some(ev) = self.cursor_event() {
                    self.start_duplicate(ev);
                }
            }
            DEL => {
                if let Some(ev) = self.cursor_event() {
                    self.start_delete(ev);
                }
            }
            "d" => match view {
                View::List => self.dismiss_selection_or_cursor(),
                View::Day => self.set_view(View::Week, None),
                // the day of the selected event; in the month / year view otherwise the selected day
                _ => {
                    let d = self.cursor_stop().map(|s| s.day).unwrap_or(self.st.borrow().anchor);
                    self.set_view(View::Day, Some(d));
                }
            },
            "g" => self.open_goto(),
            "m" => self.set_view(if view == View::Month { View::Week } else { View::Month }, None),
            "Y" => self.set_view(if view == View::Year { View::Week } else { View::Year }, None),
            "w" => self.set_view(View::Week, None),
            "s" => self.set_view(if view == View::List { View::Week } else { View::List }, None),
            "v" => self.open_picker(),
            "b" => self.toggle_sidebar(),
            "a" => self.open_form_new(),
            "A" => self.open_quick(),
            "/" => self.open_search(),
            "r" => self.refresh_all(), // fetches even if the cache looks fresh
            _ => return false,
        }
        true
    }

    /// Ctrl+/ toggles the help and Ctrl+I the settings, wherever the keyboard is; Esc closes the help first.
    pub fn global_key(self: &Rc<Self>, text: &str, ctrl: bool, shift: bool) -> bool {
        let k = key_of(text, shift);
        if ctrl && (k == "i" || k == "I") {
            let ov = self.ov.borrow();
            if ov.form.is_some() || ov.picker.is_some() || ov.signin.is_some() || ov.goto {
                return false;
            }
            drop(ov);
            self.toggle_settings();
        } else if (ctrl && (k == "/" || k == "?")) || (self.ov.borrow().help && k == ESC) {
            self.toggle_help();
        } else {
            return false;
        }
        true
    }

    /// The header and sidebar buttons.
    pub fn act(self: &Rc<Self>, what: &str) {
        match what {
            "prev" => self.step(-1),
            "next" => self.step(1),
            "today" => self.go_today(),
            "add" => self.open_form_new(),
            "view-day" => self.set_view(View::Day, None),
            "view-week" => self.set_view(View::Week, None),
            "view-month" => self.set_view(View::Month, None),
            "view-year" => self.set_view(View::Year, None),
            "view-list" => self.set_view(View::List, None),
            "notice" => {
                self.st.borrow_mut().notice.clear();
                self.ui().global::<S>().set_notice("".into());
            }
            "mini-prev" | "mini-next" => {
                {
                    let mut st = self.st.borrow_mut();
                    st.mini = add_months(st.mini, if what == "mini-prev" { -1 } else { 1 });
                }
                self.render(Scroll::Keep);
            }
            "toggle-cals" => {
                {
                    let mut st = self.st.borrow_mut();
                    if !st.collapsed.remove("calendars") {
                        st.collapsed.insert("calendars".into());
                    }
                    self.store.set_set(store::COLLAPSED, &st.collapsed);
                }
                self.render(Scroll::Keep);
            }
            "sign-out" => self.sign_out_clicked(),
            _ => {}
        }
        self.focus_root();
    }

    /// Give the keyboard back to the main view.
    pub fn focus_root(&self) {
        let ui = self.ui();
        ui.set_focus_to("root".into());
        ui.set_focus_seq(ui.get_focus_seq() + 1);
    }

    pub fn desktop_refresh(self: &Rc<Self>) {
        if let Some(d) = self.desk.borrow().clone() {
            d.refresh(self);
        }
    }
}

/// The 42 cells of a month grid, from the week start on or before the 1st.
pub fn month_cells(anchor: Dt, ws: u32) -> Vec<Dt> {
    let start = week_start_of(local(anchor.year(), anchor.month(), 1, 0, 0), ws);
    (0..42).map(|i| add_days(start, i)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn persian_keys_read_as_us_letters() {
        assert_eq!(key_of("ا", false), "h");
        assert_eq!(key_of("ل", false), "g");
        assert_eq!(key_of("ش", true), "A");
        assert_eq!(key_of("۰", false), "0");
        assert_eq!(key_of("h", false), "h");
        assert_eq!(key_of(UP, false), UP);
        assert_eq!(key_of("é", false), "é");
    }
}
