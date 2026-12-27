//! calibre: a keyboard-first Google Calendar for the desktop.
//!
//!   calibre               open (or show the one already running)
//!   calibre --quick-add   open quick add (bind this to a key in your desktop's settings)
//!   calibre --demo        try it with made-up events, without an account
//!   calibre --screenshot out.png [--view week|day|month|list] [--theme light|dark] [--open search|quick|form|details|help|settings] [--size 1600x1000]
//!                         draw the demo into a PNG without opening a window

#![allow(clippy::too_many_arguments, clippy::large_enum_variant, clippy::type_complexity, clippy::if_same_then_else)]

#![cfg_attr(all(not(debug_assertions), target_os = "windows"), windows_subsystem = "windows")]

slint::include_modules!();

mod app;
mod colors;
mod dates;
mod desktop;
mod google_api;
mod jalali;
mod layout;
mod overlays;
mod provider;
mod quickadd;
mod recurrence;
mod reminders;
mod render;
mod store;
mod tasks;
mod types;

use app::{App, Scroll, A};
use provider::{DemoBackend, GoogleBackend, Provider};
use slint::ComponentHandle;
use std::rc::Rc;

fn has_flag(args: &[String], flag: &str) -> bool {
    args.iter().any(|a| a == flag)
}

fn arg_after(args: &[String], flag: &str) -> Option<String> {
    args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1).cloned())
}

/// Route every callback of the window to the app.
fn wire(ui: &AppWindow, app: &A) {
    let s = ui.global::<S>();
    macro_rules! on {
        ($name:ident, |$me:ident $(, $a:ident : $t:ty)*| $body:expr) => {{
            let w = Rc::downgrade(app);
            s.$name(move |$($a: $t),*| {
                let $me = w.upgrade().expect("app");
                $body
            });
        }};
    }
    on!(on_key, |me, t: slint::SharedString, c: bool, sh: bool, al: bool| me.key(&t, c, sh, al));
    on!(on_overlay_key, |me, n: slint::SharedString, t: slint::SharedString, c: bool, sh: bool| me.overlay_key(&n, &t, c, sh));
    on!(on_act, |me, w: slint::SharedString| me.act(&w));
    on!(on_mini_pick, |me, i: i32| {
        let mini = me.st.borrow().mini;
        let start = dates::week_start_of(mini, me.st.borrow().settings.week_start);
        me.pick_date(dates::add_days(start, i as i64));
        me.focus_root();
    });
    on!(on_cal_toggle, |me, i: i32| {
        let id = me.st.borrow().calendars.get(i as usize).map(|c| c.id.clone());
        if let Some(id) = id {
            me.toggle_calendar(&id);
        }
        me.focus_root();
    });
    on!(on_relayout, |me| me.relayout());
    on!(on_ev_click, |me, k: slint::SharedString, x: f32, y: f32, w: f32, h: f32| {
        me.st.borrow_mut().touched = true;
        me.ev_click(&k, (x, y, w, h))
    });
    on!(on_ev_menu, |me, k: slint::SharedString, x: f32, y: f32| me.ev_menu(&k, x, y));
    on!(on_more_click, |me, col: i32| {
        if me.st.borrow().view == dates::View::Week
            && let Some(&d) = me.visible_days().get(col as usize)
        {
            me.set_view(dates::View::Day, Some(d));
        }
    });
    on!(on_drag_create, |me, col: i32, y0: f32, y1: f32, ph: i32| {
        me.st.borrow_mut().touched = true;
        me.drag_create(col, y0, y1, ph)
    });
    on!(on_drag_allday, |me, a: i32, b: i32, ph: i32| me.drag_allday(a, b, ph));
    on!(on_drag_event, |me, k: slint::SharedString, dx: f32, dy: f32, col: i32, ph: i32, rs: bool| me.drag_event(&k, dx, dy, col, ph, rs));
    on!(on_cell_click, |me, i: i32| me.cell_click(i));
    on!(on_year_click, |me, m: i32, day: i32| {
        // a day opens that day, a month's name (day 0) that month
        let first = dates::local(chrono::Datelike::year(&me.st.borrow().anchor), m as u32 + 1, 1, 0, 0);
        if day > 0 { me.set_view(dates::View::Day, Some(dates::add_days(first, day as i64 - 1))) } else { me.set_view(dates::View::Month, Some(first)) }
        me.focus_root();
    });
    on!(on_list_click, |me, i: i32| {
        me.st.borrow_mut().cursor = i as usize;
        me.render(Scroll::Keep);
        if let Some(ev) = me.cursor_event() {
            me.details(ev, None);
        }
    });
    on!(on_list_menu, |me, i: i32, x: f32, y: f32| me.list_menu(i, x, y));
    on!(on_backdrop, |me, n: slint::SharedString| me.backdrop(&n));
    on!(on_form_edited, |me, f: slint::SharedString| me.form_edited(&f));
    on!(on_select_click, |me, w: i32, i: i32| me.select_click(w, i));
    on!(on_details_act, |me, k: slint::SharedString| {
        me.details_act(&k);
    });
    on!(on_search_edited, |me| me.search_edited());
    on!(on_search_choose, |me, i: i32| me.search_choose(i));
    on!(on_quick_edited, |me| me.quick_show());
    on!(on_setting_click, |me, i: i32| me.setting_click(i));
    on!(on_picker_click, |me, i: i32| me.picker_click(i));
    on!(on_confirm_choose, |me, ok: i32| me.confirm_finish((ok == 1).then_some(types::Scope::One)));
    on!(on_confirm_opt, |me, i: i32| me.confirm_opt(i));
    on!(on_signin_act, |me, w: slint::SharedString| me.signin_act(&w));
    on!(on_menu_pick, |me, i: i32| me.menu_pick(i));
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let has = |f: &str| args.iter().any(|a| a == f);

    if let Some(out) = arg_after(&args, "--screenshot") {
        if let Err(e) = screenshot(&out, &args) {
            eprintln!("calibre: {e}");
            std::process::exit(1);
        }
        return;
    }

    let demo = has("--demo");
    // one calibre at a time: a second start shows the first (or opens its quick add)
    if !demo && desktop::send_to_running(if has("--quick-add") { "quick-add" } else { "show" }) {
        return;
    }

    let ui = AppWindow::new().expect("window");
    let _ = slint::set_xdg_app_id("calibre"); // the window class Hyprland and launchers match on
    let app = make_app(&ui, demo);
    wire(&ui, &app);
    app.apply_theme();
    desktop::Desktop::start(&app);
    app.start();
    if has("--quick-add") {
        app.open_quick();
    }
    ui.show().expect("show");
    // closing the window may only hide it (tray): run until Quit
    slint::run_event_loop_until_quit().expect("event loop");
}

fn make_app(ui: &AppWindow, demo: bool) -> A {
    let now: Box<dyn Fn() -> i64> = Box::new(|| chrono::Utc::now().timestamp_millis());
    if demo {
        let store = store::Store::temp();
        let p = Provider::new("Demo", false, Box::new(DemoBackend::new(dates::now())), store.clone(), now);
        return App::new(ui, p, store, true);
    }
    let dir = store::data_dir();
    let store = store::Store::open(dir.clone());
    let p = Provider::new("Google Calendar", true, Box::new(GoogleBackend { dir, st: google_api::GoogleState::new() }), store.clone(), now);
    App::new(ui, p, store, false)
}

/// Draw the demo into a PNG with the software renderer (no window, no GPU): for checking the
/// look of a change, and for the README.
fn screenshot(out: &str, args: &[String]) -> Result<(), String> {
    use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
    use slint::Rgb8Pixel;
    use slint::platform::{Platform, WindowAdapter};

    struct Plat(Rc<MinimalSoftwareWindow>);
    impl Platform for Plat {
        fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
            Ok(self.0.clone())
        }
    }
    let (w, h) = arg_after(args, "--size").and_then(|s| s.split_once('x').and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?)))).unwrap_or((1600u32, 1000u32));
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Plat(window.clone()))).map_err(|e| e.to_string())?;
    provider::set_sync_mode(true); // no event loop: run the (demo) futures right away
    let ui = AppWindow::new().map_err(|e| e.to_string())?;
    window.set_size(slint::PhysicalSize::new(w, h));
    let app = make_app(&ui, true);
    wire(&ui, &app);
    {
        let mut st = app.st.borrow_mut();
        st.settings.theme = match arg_after(args, "--theme").as_deref() {
            Some("light") => store::Theme::Light,
            _ => store::Theme::Dark,
        };
        st.view = match arg_after(args, "--view").as_deref() {
            Some("day") => dates::View::Day,
            Some("month") => dates::View::Month,
            Some("year") => dates::View::Year,
            Some("list") => dates::View::List,
            _ => dates::View::Week,
        };
    }
    app.apply_theme();
    ui.show().map_err(|e| e.to_string())?;
    app.start();
    // lay out, let the views report their sizes, then draw again with them
    let draw = || {
        slint::platform::update_timers_and_animations();
        let mut buf = vec![Rgb8Pixel::default(); (w * h) as usize];
        window.request_redraw();
        window.draw_if_needed(|r| {
            r.render(&mut buf, w as usize);
        });
        buf
    };
    draw();
    app.relayout();
    if has_flag(args, "--signed-in") {
        // how the sidebar looks with an account (the demo has none)
        let g = ui.global::<S>();
        g.set_can_sign_out(true);
        g.set_account("Google".into());
    }
    draw();
    match arg_after(args, "--open").as_deref() {
        Some("search") => {
            app.open_search();
            ui.global::<S>().set_s_query("re".into());
            app.search_edited();
        }
        Some("quick") => {
            app.open_quick();
            ui.global::<S>().set_q_text("lunch with Sam fri 1pm for 2h #personal".into());
            app.quick_show();
        }
        Some("form") => app.open_form_new(),
        Some("help") => app.toggle_help(),
        Some("settings") => app.toggle_settings(),
        Some("details") => {
            if let Some(ev) = app.p.cached_events().into_iter().find(|e| e.title.contains("sync")) {
                app.details(ev, None);
            }
        }
        _ => {}
    }
    draw();
    // --keys "a,T,e,s,t,Enter": press keys as the keyboard would (named: Tab S-Tab Esc Enter Up Down Left Right Space Del)
    if let Some(keys) = arg_after(args, "--keys") {
        use slint::platform::WindowEvent;
        for k in keys.split(',') {
            let text: String = match k {
                "Tab" => "\t".into(),
                "S-Tab" => "\u{19}".into(),
                "Esc" => "\u{1b}".into(),
                "Enter" => "\n".into(),
                "Up" => "\u{F700}".into(),
                "Down" => "\u{F701}".into(),
                "Left" => "\u{F702}".into(),
                "Right" => "\u{F703}".into(),
                "Space" => " ".into(),
                "Del" => "\u{7f}".into(),
                "Comma" => ",".into(),
                other => other.into(),
            };
            let shift = text.chars().all(|c| c.is_ascii_uppercase()) || text == "\u{19}";
            if shift {
                window.dispatch_event(WindowEvent::KeyPressed { text: slint::platform::Key::Shift.into() });
            }
            window.dispatch_event(WindowEvent::KeyPressed { text: text.clone().into() });
            window.dispatch_event(WindowEvent::KeyReleased { text: text.into() });
            if shift {
                window.dispatch_event(WindowEvent::KeyReleased { text: slint::platform::Key::Shift.into() });
            }
            draw();
        }
    }
    // --drag "x1,y1,x2,y2": press the left button at one point, move, release at the other
    if let Some(d) = arg_after(args, "--drag") {
        use slint::platform::{PointerEventButton, WindowEvent};
        let v: Vec<f32> = d.split(',').filter_map(|x| x.parse().ok()).collect();
        if v.len() == 4 {
            let at = |x: f32, y: f32| slint::LogicalPosition::new(x, y);
            window.dispatch_event(WindowEvent::PointerMoved { position: at(v[0], v[1]) });
            window.dispatch_event(WindowEvent::PointerPressed { position: at(v[0], v[1]), button: PointerEventButton::Left });
            for i in 1..=8 {
                let t = i as f32 / 8.0;
                window.dispatch_event(WindowEvent::PointerMoved { position: at(v[0] + (v[2] - v[0]) * t, v[1] + (v[3] - v[1]) * t) });
                draw();
            }
            if !has_flag(args, "--hold") {
                window.dispatch_event(WindowEvent::PointerReleased { position: at(v[2], v[3]), button: PointerEventButton::Left });
            }
            draw();
        }
    }
    let buf = draw();
    let bytes: Vec<u8> = buf.iter().flat_map(|p| [p.r, p.g, p.b]).collect();
    image::save_buffer(out, &bytes, w, h, image::ColorType::Rgb8).map_err(|e| e.to_string())?;
    Ok(())
}
