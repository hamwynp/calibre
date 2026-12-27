//! Turning the app's state into what the window shows.

use crate::app::{month_cells, App, Scroll};
use crate::colors::{event_color, mix, text_on, with_alpha, Palette};
use crate::dates::*;
use crate::jalali::{jalali_month_label, jalali_of};
use crate::layout::{build_rows, in_strip, nav_key, strip_items, timed_items};
use crate::tasks::{day_balls, tasks_by_day};
use crate::types::*;
use crate::{Ball, CalRow, DayHead, GridEvent, HourLabel, ListItem, MiniDay, MonthCell, MonthChip, StripChip, YearDay, YearMonth, S};
use chrono::Datelike;
use slint::{Color, ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::rc::Rc;

const STRIP_ROW: f32 = 19.0;
/// All-day rows before "+N more": the week view keeps the strip short, the day view shows more.
const STRIP_MAX: usize = 4;
const STRIP_MAX_DAY: usize = 10;
/// Month chip height + gap.
const CHIP_H: f32 = 15.0;

pub fn model<T: Clone + 'static>(v: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(v))
}
fn ss(s: impl AsRef<str>) -> SharedString {
    s.as_ref().into()
}

/// Task priority balls (main = highest, lower ones peek out; hollow = overdue), lowest first.
fn balls(b: Vec<crate::tasks::Ball>, pal: &Palette) -> ModelRc<Ball> {
    let n = b.len();
    model(
        b.into_iter()
            .rev()
            .enumerate()
            .map(|(i, b)| Ball { color: pal.task(b.priority), size: if i + 1 == n { 9.0 } else if i + 2 == n { 7.0 } else { 6.0 }, hollow: b.overdue })
            .collect(),
    )
}

impl App {
    pub fn palette(&self) -> Palette {
        Palette::new(self.ui().global::<crate::Theme>().get_dark())
    }

    fn title_for(&self) -> String {
        let (view, a) = (self.st.borrow().view, self.st.borrow().anchor);
        match view {
            View::Week => week_title(self.week_start()),
            View::Day => format!("{}, {} {}, {}", DAYS[weekday(a) as usize], month_name(month0(a)), a.day(), a.year()),
            View::Month => format!("{} {}", month_name(month0(a)), a.year()),
            View::Year => a.year().to_string(),
            View::List => "Upcoming".into(),
        }
    }

    /// Shamsi month name(s) and year the visible range covers.
    fn subtitle_for(&self) -> String {
        let (view, a) = (self.st.borrow().view, self.st.borrow().anchor);
        match view {
            View::Month => jalali_month_label(local(a.year(), a.month(), 1, 0, 0), add_days(add_months(local(a.year(), a.month(), 1, 0, 0), 1), -1), true),
            View::Week => jalali_month_label(self.week_start(), add_days(self.week_start(), 6), true),
            View::Day => jalali_month_label(a, a, true),
            View::Year => format!("{}–{}", jalali_of(local(a.year(), 1, 1, 0, 0)).0, jalali_of(local(a.year(), 12, 31, 0, 0)).0),
            View::List => String::new(),
        }
    }

    /// How far (in the view's own unit) the anchor is from now: shown in the header pill.
    fn offset_label(&self) -> String {
        let t = self.today();
        let st = self.st.borrow();
        let (n, unit) = match st.view {
            View::Week => (((ms(week_start_of(st.anchor, st.settings.week_start)) - ms(week_start_of(t, st.settings.week_start))) as f64 / (7.0 * DAY_MS as f64)).round() as i64, "w"),
            View::Day => (((ms(st.anchor) - ms(t)) as f64 / DAY_MS as f64).round() as i64, "d"),
            View::Month => ((st.anchor.year() - t.year()) as i64 * 12 + st.anchor.month() as i64 - t.month() as i64, "mo"),
            View::Year => ((st.anchor.year() - t.year()) as i64, "y"),
            View::List => (0, ""),
        };
        if n == 0 { String::new() } else { format!("{}{n}{unit}", if n > 0 { "+" } else { "" }) }
    }

    /// The header line: what is happening, or how fresh the events are.
    pub fn render_status(&self) {
        let s = self.p.sync_status();
        let when = s.synced_at.map(|t| fmt_when(from_ms(t), now())).unwrap_or_default();
        let st = self.st.borrow();
        let (text, kind) = if !st.busy.is_empty() || !st.saves.is_empty() || st.syncing > 0 {
            (if !st.busy.is_empty() { st.busy.clone() } else { st.saves.first().map(|x| x.1.clone()).unwrap_or("Syncing…".into()) }, 1)
        } else if s.error.as_deref().is_some_and(crate::provider::is_sign_in) {
            ("⚠ Not signed in - press r to sign in".into(), 2)
        } else if let Some(e) = &s.error {
            (format!("⚠ {e}{}", if when.is_empty() { String::new() } else { format!(" · showing events from {when}") }), 2)
        } else if !s.failed.is_empty() {
            (format!("⚠ Couldn't load {}", s.failed.join(", ")), 2)
        } else if !when.is_empty() {
            (format!("Updated {when}"), 0)
        } else {
            (String::new(), 0)
        };
        let ui = self.ui();
        let g = ui.global::<S>();
        g.set_sync_text(text.into());
        g.set_sync_kind(kind);
        g.set_loading(st.loading && st.syncing > 0 && st.events.is_empty());
    }

    pub fn render(self: &Rc<Self>, mode: Scroll) {
        if mode != Scroll::Keep {
            self.close_details();
        }
        self.render_status();
        if self.st.borrow().dragging {
            return; // redrawing would cut off the drag
        }
        let shown = self.visible_events();
        self.st.borrow_mut().shown = shown.clone();
        let ui = self.ui();
        let g = ui.global::<S>();
        let view = self.st.borrow().view;
        let shamsi = self.st.borrow().settings.shamsi;
        g.set_view(match view {
            View::Week => 0,
            View::Day => 1,
            View::Month => 2,
            View::List => 3,
            View::Year => 4,
        });
        g.set_title(self.title_for().into());
        g.set_subtitle(if shamsi { self.subtitle_for().into() } else { "".into() });
        g.set_offset(self.offset_label().into());
        g.set_wide(ui.window().size().width as f32 / ui.window().scale_factor() > 1000.0);

        // sidebar: the mini calendar follows the main view's month unless you browsed it yourself
        {
            let mut st = self.st.borrow_mut();
            let am = (st.anchor.year(), st.anchor.month());
            if am != st.last_anchor_month {
                st.last_anchor_month = am;
                st.mini = local(am.0, am.1, 1, 0, 0);
            }
        }
        g.set_sidebar(self.st.borrow().sidebar);
        if self.st.borrow().sidebar {
            self.render_sidebar();
        }
        self.refresh_picker();

        match view {
            View::Week | View::Day => {
                let top = -g.get_scroll_y();
                let strip_h = self.render_grid(&shown);
                let hour = g.get_hour_px();
                let vh = g.get_view_h();
                match mode {
                    Scroll::Top => self.set_scroll(0.0),
                    Scroll::Now => self.set_scroll(strip_h + hours_of(now()) as f32 * hour - vh / 2.0),
                    Scroll::Keep => self.set_scroll(top),
                }
            }
            View::Month => self.render_month(&shown),
            View::Year => self.render_year(&shown),
            View::List => self.render_list(&shown),
        }
    }

    fn render_sidebar(&self) {
        let st = self.st.borrow();
        let ui = self.ui();
        let g = ui.global::<S>();
        let mini = st.mini;
        g.set_mini_title(format!("{} {}", month_name(month0(mini)), mini.year()).into());
        let last = add_days(add_months(mini, 1), -1);
        g.set_mini_sham(if st.settings.shamsi { jalali_month_label(mini, last, false).into() } else { "".into() });
        g.set_mini_dows(model(week_day_names(st.settings.week_start).iter().map(|d| ss(&d[..1])).collect()));
        let start = week_start_of(mini, st.settings.week_start);
        let today = now();
        let days = (0..42)
            .map(|i| {
                let d = add_days(start, i);
                MiniDay {
                    num: ss(d.day().to_string()),
                    sham: if st.settings.shamsi { ss(jalali_of(d).2.to_string()) } else { ss("") },
                    out: d.month() != mini.month(),
                    today: same_day(d, today),
                    sel: !same_day(d, today) && matches!(st.view, View::Week | View::Day) && same_day(d, st.anchor),
                }
            })
            .collect();
        g.set_mini_days(model(days));
        g.set_cal_rows(model(st.calendars.iter().map(|c| CalRow { name: ss(&c.name), color: crate::colors::hex(&c.color), on: !st.hidden.contains(&c.id), cur: false }).collect()));
        g.set_cals_collapsed(st.collapsed.contains("calendars"));
        g.set_can_sign_out(self.p.has_auth);
        g.set_account(ss(self.p.name));
        g.set_confirm_sign_out(st.confirm_sign_out);
    }

    /// The week / day grid. Returns the all-day strip's height.
    fn render_grid(&self, shown: &[CalEvent]) -> f32 {
        let days = self.visible_days();
        let ui = self.ui();
        let g = ui.global::<S>();
        let pal = self.palette();
        let st = self.st.borrow();
        let now = now();
        let cursor = st.kcur.clone();
        let picked = (st.view == View::Week && st.day_shown && cursor.is_none()).then_some(st.anchor);
        let shamsi = st.settings.shamsi;
        let color_of = |ev: &CalEvent| event_color(ev, &st.calendars);

        g.set_cols(days.len() as i32);
        g.set_day_heads(model(
            days.iter()
                .map(|&d| DayHead {
                    name: ss(DAYS[weekday(d) as usize]),
                    num: ss(d.day().to_string()),
                    sham: if shamsi { ss(jalali_of(d).2.to_string()) } else { ss("") },
                    today: same_day(d, now),
                    picked: picked.is_some_and(|p| same_day(p, d)),
                })
                .collect(),
        ));
        let col_of = |d: Dt| days.iter().position(|&x| same_day(x, d)).map(|i| i as i32).unwrap_or(-1);
        g.set_today_col(col_of(now));
        g.set_picked_col(picked.map(col_of).unwrap_or(-1));

        // ---- the all-day strip ----
        let strips: Vec<_> = days.iter().map(|&d| strip_items(shown, &st.tasks, d)).collect();
        let max = if days.len() == 1 { STRIP_MAX_DAY } else { STRIP_MAX };
        // always at least one row: it is where you click to add an all-day event
        let rows = strips.iter().map(|s| s.len()).max().unwrap_or(0).clamp(1, max);
        let strip_h = rows as f32 * STRIP_ROW + 8.0;
        g.set_strip_rows(rows as i32);
        let mut chips = vec![];
        for (di, list) in strips.iter().enumerate() {
            let day = days[di];
            let over = list.len() > max;
            let mut vis: Vec<usize> = (0..if over { max - 1 } else { list.len() }).collect();
            // the cursor's chip must never hide behind "+N more"
            if over
                && let Some(c) = &cursor
                && let Some(sel) = list.iter().position(|it| it.ev.is_some_and(|i| &nav_key(&shown[i], day) == c))
                && !vis.contains(&sel)
            {
                vis.pop();
                vis.push(sel);
            }
            for (row, &i) in vis.iter().enumerate() {
                let it = &list[i];
                let (key, text, bg, fg, border, recurring) = match (it.ev, it.task) {
                    (Some(e), _) => {
                        let ev = &shown[e];
                        let c = color_of(ev);
                        (nav_key(ev, day), format!("{}{}", if ev.recurring { "↻ " } else { "" }, it.title), c, text_on(c), c, ev.recurring)
                    }
                    (None, Some(p)) => {
                        let c = pal.task(p);
                        (String::new(), it.title.clone(), Color::from_argb_u8(0, 0, 0, 0), pal.text, c, false)
                    }
                    _ => continue,
                };
                chips.push(StripChip { cursor: cursor.as_deref() == Some(key.as_str()) && !key.is_empty(), key: ss(key), col: di as i32, row: row as i32, text: ss(text), bg, fg, border, task: it.task.is_some(), more: false, link: false, recurring });
            }
            if over {
                chips.push(StripChip {
                    key: ss(""),
                    col: di as i32,
                    row: (max - 1) as i32,
                    text: ss(format!("+{} more", list.len() - (max - 1))),
                    bg: Color::default(),
                    fg: pal.text,
                    border: Color::default(),
                    task: false,
                    cursor: false,
                    more: true,
                    link: st.view == View::Week,
                    recurring: false,
                });
            }
        }
        g.set_strip_chips(model(chips));

        // px per hour: whichever is bigger of the zoom and what fills the view
        let fit = ((g.get_view_h() - strip_h) / 24.0).floor().max(1.0);
        let hour = st.zoom.max(fit);
        g.set_hour_px(hour);
        g.set_zoom_px(st.zoom);
        let h24 = hour24();
        g.set_hour_labels(model(
            (1..24)
                .map(|h| HourLabel { h, text: ss(if h24 { format!("{h:02}:00") } else { format!("{}{}", if h % 12 == 0 { 12 } else { h % 12 }, if h < 12 { "am" } else { "pm" }) }) })
                .collect(),
        ));
        let now_col = col_of(now);
        g.set_now_col(now_col);
        g.set_now_h(hours_of(now) as f32);
        g.set_now_label(ss(fmt_time(now)));

        // ---- the timed events ----
        let mut evs = vec![];
        for (di, &d) in days.iter().enumerate() {
            for it in timed_items(shown, &st.tasks, d, 22.0 / hour as f64) {
                match (it.ev, it.task) {
                    (Some(e), _) => {
                        let ev = &shown[e];
                        let c = color_of(ev);
                        let key = nav_key(ev, d);
                        evs.push(GridEvent {
                            cursor: cursor.as_deref() == Some(key.as_str()),
                            key: ss(key),
                            col: di as i32,
                            lane: it.lane as i32,
                            lanes: it.lanes as i32,
                            s: it.s as f32,
                            e: it.e as f32,
                            title: ss(format!("{}{}", if ev.recurring { "↻ " } else { "" }, it.title)),
                            sub: ss(it.sub),
                            // opaque, so overlapping events and the hour lines don't show through
                            bg: mix(c, 24.0, pal.bg),
                            fg: mix(c, 28.0, pal.text),
                            border: c,
                            task: false,
                            free: ev.transparent,
                            pending: ev.pending,
                            movable: st.calendars.iter().any(|c| c.id == ev.calendar_id && c.writable),
                            dragging: false,
                        });
                    }
                    (None, Some(p)) => {
                        let c = pal.task(p);
                        evs.push(GridEvent {
                            key: ss(""),
                            col: di as i32,
                            lane: it.lane as i32,
                            lanes: it.lanes as i32,
                            s: it.s as f32,
                            e: it.e as f32,
                            title: ss(it.title),
                            sub: ss(""),
                            bg: mix(c, 14.0, pal.bg),
                            fg: pal.text,
                            border: c,
                            task: true,
                            free: false,
                            pending: false,
                            cursor: false,
                            movable: false,
                            dragging: false,
                        });
                    }
                    _ => {}
                }
            }
        }
        self.grid_model.set_vec(evs);
        strip_h
    }

    /// Twelve small months; days with events get a dot.
    fn render_year(&self, shown: &[CalEvent]) {
        let ui = self.ui();
        let g = ui.global::<S>();
        let st = self.st.borrow();
        let year = st.anchor.year();
        let (today, ws) = (now(), st.settings.week_start);
        let busy = busy_days(shown, local(year, 1, 1, 0, 0), local(year + 1, 1, 1, 0, 0));
        g.set_year_dows(model(week_day_names(ws).iter().map(|d| ss(&d[..1])).collect()));
        let months = (1..=12)
            .map(|m| {
                let first = local(year, m, 1, 0, 0);
                let days = month_cells(first, ws)
                    .into_iter()
                    .map(|d| {
                        if d.month() != m {
                            return YearDay::default(); // a blank cell
                        }
                        YearDay {
                            num: d.day() as i32,
                            today: same_day(d, today),
                            picked: st.day_shown && same_day(d, st.anchor),
                            busy: busy.contains(&fmt_key(d)),
                        }
                    })
                    .collect();
                YearMonth {
                    name: ss(month_name(month0(first))),
                    sham: if st.settings.shamsi { jalali_month_label(first, add_days(add_months(first, 1), -1), false).into() } else { ss("") },
                    current: today.year() == year && today.month() == m,
                    days: model(days),
                }
            })
            .collect();
        g.set_year_months(model(months));
    }

    fn render_month(&self, shown: &[CalEvent]) {
        let ui = self.ui();
        let g = ui.global::<S>();
        let pal = self.palette();
        let st = self.st.borrow();
        let now = now();
        let by_day = tasks_by_day(&st.tasks);
        let cursor = st.kcur.clone();
        let shamsi = st.settings.shamsi;
        g.set_month_dows(model(week_day_names(st.settings.week_start).iter().map(|d| ss(&d[..2])).collect()));
        let ch = g.get_month_cell_h();
        let mut cells = vec![];
        for d in month_cells(st.anchor, st.settings.week_start) {
            let day = start_of_day(d);
            let next = add_days(day, 1);
            let b = day_balls(by_day.get(&fmt_key(d)), now);
            let has_balls = !b.is_empty();
            let mut todays: Vec<&CalEvent> = shown.iter().filter(|ev| ev.end > day && ev.start < next).collect();
            todays.sort_by(|a, b| in_strip(b).cmp(&in_strip(a)).then(a.start.cmp(&b.start)));
            // what fits under the date (and the balls); the rest becomes "+N more"
            let room = ch - 6.0 - 20.0 - if shamsi { 13.0 } else { 0.0 } - if has_balls { 14.0 } else { 0.0 };
            let cap = ((room / CHIP_H).floor() as usize).max(1);
            let mut vis: Vec<usize> = (0..todays.len()).collect();
            let over = todays.len() > cap;
            if over {
                vis = (0..cap - 1).collect();
                if let Some(c) = &cursor
                    && let Some(sel) = todays.iter().position(|ev| &nav_key(ev, day) == c)
                    && !vis.contains(&sel)
                {
                    vis.pop();
                    vis.push(sel);
                }
            }
            let mut chips: Vec<MonthChip> = vis
                .iter()
                .map(|&i| {
                    let ev = todays[i];
                    let c = event_color(ev, &st.calendars);
                    let long = in_strip(ev);
                    let key = nav_key(ev, day);
                    MonthChip {
                        cursor: cursor.as_deref() == Some(key.as_str()),
                        key: ss(key),
                        text: ss(format!("{}{}", if ev.recurring { "↻ " } else { "" }, ev.title)),
                        time: if long { ss("") } else { ss(fmt_time(ev.start)) },
                        bg: if long { c } else { with_alpha(c, 24.0) },
                        fg: if long { text_on(c) } else { pal.text },
                        border: c,
                        allday: long,
                        more: false,
                    }
                })
                .collect();
            if over {
                chips.push(MonthChip { key: ss(""), text: ss(format!("+{} more", todays.len() - vis.len())), time: ss(""), bg: Color::default(), fg: pal.text, border: Color::default(), allday: false, cursor: false, more: true });
            }
            cells.push(MonthCell {
                num: ss(d.day().to_string()),
                sham: if shamsi { ss(jalali_of(d).2.to_string()) } else { ss("") },
                today: same_day(d, now),
                out: d.month() != st.anchor.month(),
                picked: st.day_shown && cursor.is_none() && same_day(d, st.anchor),
                balls: balls(b, &pal),
                chips: model(chips),
            });
        }
        g.set_month_cells(model(cells));
    }

    fn render_list(&self, shown: &[CalEvent]) {
        let pal = self.palette();
        let now = now();
        let rows = {
            let st = self.st.borrow();
            build_rows(shown, &st.tasks, &st.dismissed, now)
        };
        let mut st = self.st.borrow_mut();
        st.cursor = st.cursor.min(rows.len().saturating_sub(1));
        let today = start_of_day(now);
        let by_day = tasks_by_day(&st.tasks);
        let mut items = vec![];
        let mut cur_y = 0.0f32;
        let mut y = 0.0f32;
        for (i, r) in rows.iter().enumerate() {
            let first = i == 0 || rows[i - 1].day_key != r.day_key;
            let n = ((ms(r.date) - ms(today)) as f64 / DAY_MS as f64).round() as i64;
            let color = match (r.ev, r.task_priority) {
                (Some(e), _) => event_color(&shown[e], &st.calendars),
                (None, Some(p)) => pal.task(p),
                _ => pal.accent,
            };
            if first {
                y += 30.0;
            }
            if i == st.cursor {
                cur_y = y;
            }
            y += 64.0;
            items.push(ListItem {
                heading: if first { ss(if n == 0 { "TODAY".into() } else if n == 1 { "TOMORROW".into() } else { WEEKDAYS_LONG[weekday(r.date) as usize].to_uppercase() }) } else { ss("") },
                heading_sub: ss(format!("{} {}", month_short(month0(r.date)), r.date.day())),
                heading_today: n == 0,
                color,
                mon: ss(month_short(month0(r.date)).to_uppercase()),
                day: ss(r.date.day().to_string()),
                title: ss(&r.title),
                sub: ss(&r.sub),
                cur: i == st.cursor,
                sel: st.selected.contains(&r.key),
                balls: if first { balls(day_balls(by_day.get(&r.day_key), now), &pal) } else { model(vec![]) },
                clickable: r.ev.is_some(),
            });
        }
        st.rows = rows;
        drop(st);
        let ui = self.ui();
        let g = ui.global::<S>();
        g.set_list_items(model(items));
        // keep the cursor's row on screen
        let top = -g.get_list_scroll_y();
        let vh = g.get_list_view_h();
        let row_top = cur_y - 30.0;
        if row_top < top {
            g.set_list_scroll_y(-row_top.max(0.0));
        } else if cur_y + 64.0 > top + vh {
            g.set_list_scroll_y(-(cur_y + 64.0 - vh).max(0.0));
        }
    }

    /// Scroll the grid so the Tab cursor's event is in view.
    pub fn reveal_cursor(&self) {
        let ui = self.ui();
        let g = ui.global::<S>();
        let Some(k) = self.st.borrow().kcur.clone() else { return };
        let hour = g.get_hour_px();
        let strip = g.get_strip_h();
        let top = -g.get_scroll_y();
        let vh = g.get_view_h();
        let found = (0..self.grid_model.row_count()).filter_map(|i| self.grid_model.row_data(i)).find(|e| e.key.as_str() == k);
        match found {
            Some(e) => {
                let (a, b) = (strip + e.s * hour, strip + e.e * hour);
                if a < top {
                    self.set_scroll(a - 8.0);
                } else if b > top + vh {
                    self.set_scroll((b - vh + 8.0).min(a - 8.0));
                }
            }
            // an all-day chip: the strip is at the very top
            None if g.get_strip_chips().iter().any(|c| c.key.as_str() == k) => self.set_scroll(0.0),
            None => {}
        }
    }

    /// The window or the grid changed size.
    pub fn relayout(self: &Rc<Self>) {
        if self.st.borrow().dragging {
            return;
        }
        // right after launch the window may not have its real size yet: keep "now" centred
        // until you scroll or press a key yourself
        let st = self.st.borrow();
        let recentre = !st.touched && matches!(st.view, View::Week | View::Day);
        drop(st);
        self.render(if recentre && !self.modal_open() && self.shows_today() { Scroll::Now } else { Scroll::Keep });
    }
}

/// The days in `from..to` (as yyyy-mm-dd) that have an event.
fn busy_days(events: &[CalEvent], from: Dt, to: Dt) -> std::collections::HashSet<String> {
    let mut out = std::collections::HashSet::new();
    for ev in events {
        let mut d = start_of_day(ev.start).max(from);
        // an event without a length still marks its day
        while d < to && (d < ev.end || same_day(d, ev.start)) {
            out.insert(fmt_key(d));
            d = add_days(d, 1);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn busy_days_cover_every_day_of_an_event() {
        let d = |y, m, day, h| local(y, m, day, h, 0);
        let evs = [
            CalEvent::simple("a", "all day", "c", d(2026, 3, 1, 0), d(2026, 3, 3, 0), true), // its end is exclusive
            CalEvent::simple("b", "past midnight", "c", d(2026, 5, 9, 22), d(2026, 5, 10, 1), false),
            CalEvent::simple("c", "no length", "c", d(2026, 6, 1, 0), d(2026, 6, 1, 0), false),
            CalEvent::simple("d", "over new year", "c", d(2025, 12, 30, 0), d(2026, 1, 2, 0), true),
            CalEvent::simple("e", "next year", "c", d(2027, 1, 1, 9), d(2027, 1, 1, 10), false),
        ];
        let mut got: Vec<String> = busy_days(&evs, d(2026, 1, 1, 0), d(2027, 1, 1, 0)).into_iter().collect();
        got.sort();
        assert_eq!(got, ["2026-01-01", "2026-03-01", "2026-03-02", "2026-05-09", "2026-05-10", "2026-06-01"]);
    }
}
