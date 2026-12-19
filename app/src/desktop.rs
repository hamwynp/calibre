//! The desktop side of calibre: the tray icon (next event, show, quick add, quit), close-to-tray,
//! reminder notifications, the system-wide quick-add shortcut, and one instance at a time
//! (a second `calibre` shows the first; `calibre --quick-add` opens its quick add).

use crate::app::{App, A};
use crate::reminders::{due_reminders, next_line, reminder_body};
use crate::store;
use slint::ComponentHandle;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::mpsc;
use std::time::Duration;

const TICK_MS: u64 = 30_000;
/// A reminder missed by up to this much (asleep, closed) still shows; older ones don't.
const LATE_MS: i64 = 10 * 60_000;

/// What the tray, the shortcut or a second instance asks of the app.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Cmd {
    Show,
    QuickAdd,
    Quit,
}

pub struct Desktop {
    cmds: mpsc::Receiver<Cmd>,
    pub cmd_tx: mpsc::Sender<Cmd>,
    /// Sends the "Next: …" line to the tray.
    tray_next: Option<mpsc::Sender<String>>,
    pub tray_ok: Cell<bool>,
    fired: RefCell<HashMap<String, i64>>,
    last: Cell<i64>,
    hotkey: RefCell<Option<(global_hotkey::GlobalHotKeyManager, global_hotkey::hotkey::HotKey)>>,
    hotkey_name: RefCell<String>,
    timers: RefCell<Vec<slint::Timer>>,
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn tray_icon_image() -> Option<(Vec<u8>, u32, u32)> {
    let img = image::load_from_memory(include_bytes!("../assets/tray.png")).ok()?.into_rgba8();
    let (w, h) = img.dimensions();
    Some((img.into_raw(), w, h))
}

/// Build the tray menu; its clicks become `Cmd`s. Returns the "next event" line's item.
fn build_tray(tx: mpsc::Sender<Cmd>) -> Result<(tray_icon::TrayIcon, tray_icon::menu::MenuItem), String> {
    use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
    let next = MenuItem::with_id("next", "calibre", false, None);
    let show = MenuItem::with_id("show", "Show calibre", true, None);
    let add = MenuItem::with_id("add", "Quick add…", true, None);
    let quit = MenuItem::with_id("quit", "Quit", true, None);
    let menu = Menu::with_items(&[&next, &PredefinedMenuItem::separator(), &show, &add, &quit]).map_err(|e| e.to_string())?;
    let (rgba, w, h) = tray_icon_image().ok_or("no icon")?;
    let tray = tray_icon::TrayIconBuilder::new()
        .with_id("main")
        .with_menu(Box::new(menu))
        .with_tooltip("calibre")
        .with_icon(tray_icon::Icon::from_rgba(rgba, w, h).map_err(|e| e.to_string())?)
        .with_menu_on_left_click(false)
        .build()
        .map_err(|e| e.to_string())?;
    let mtx = std::sync::Mutex::new(tx.clone());
    MenuEvent::set_event_handler(Some(move |e: MenuEvent| {
        let cmd = match e.id().as_ref() {
            "show" => Cmd::Show,
            "add" => Cmd::QuickAdd,
            "quit" => Cmd::Quit,
            _ => return,
        };
        let _ = mtx.lock().map(|t| t.send(cmd));
    }));
    let ttx = std::sync::Mutex::new(tx);
    tray_icon::TrayIconEvent::set_event_handler(Some(move |e: tray_icon::TrayIconEvent| {
        if let tray_icon::TrayIconEvent::Click { button: tray_icon::MouseButton::Left, button_state: tray_icon::MouseButtonState::Up, .. } = e {
            let _ = ttx.lock().map(|t| t.send(Cmd::Show));
        }
    }));
    Ok((tray, next))
}

/// The tray lives on its own GTK thread on Linux (tray-icon needs GTK's loop there).
#[cfg(target_os = "linux")]
fn start_tray(tx: mpsc::Sender<Cmd>) -> Option<mpsc::Sender<String>> {
    let (next_tx, next_rx) = mpsc::channel::<String>();
    let (ok_tx, ok_rx) = mpsc::channel::<bool>();
    std::thread::spawn(move || {
        if gtk::init().is_err() {
            let _ = ok_tx.send(false);
            return;
        }
        match build_tray(tx) {
            Ok((tray, next)) => {
                let _ = ok_tx.send(true);
                gtk::glib::timeout_add_local(Duration::from_millis(500), move || {
                    while let Ok(text) = next_rx.try_recv() {
                        next.set_text(&text);
                        let _ = tray.set_tooltip(Some(format!("calibre\n{text}")));
                    }
                    gtk::glib::ControlFlow::Continue
                });
                gtk::main();
            }
            Err(e) => {
                eprintln!("calibre: no tray icon ({e}); closing the window will quit");
                let _ = ok_tx.send(false);
            }
        }
    });
    ok_rx.recv_timeout(Duration::from_secs(5)).ok().filter(|ok| *ok).map(|_| next_tx)
}

/// On macOS and Windows the tray lives on the main thread, with the window's event loop.
#[cfg(not(target_os = "linux"))]
fn start_tray(tx: mpsc::Sender<Cmd>) -> Option<mpsc::Sender<String>> {
    let (next_tx, next_rx) = mpsc::channel::<String>();
    match build_tray(tx) {
        Ok((tray, next)) => {
            let t = slint::Timer::default();
            t.start(slint::TimerMode::Repeated, Duration::from_millis(500), move || {
                while let Ok(text) = next_rx.try_recv() {
                    next.set_text(&text);
                    let _ = tray.set_tooltip(Some(format!("calibre\n{text}")));
                }
            });
            std::mem::forget(t); // lives as long as the app
            Some(next_tx)
        }
        Err(e) => {
            eprintln!("calibre: no tray icon ({e}); closing the window will quit");
            None
        }
    }
}

// ---------- one instance at a time ----------

fn socket_name() -> std::io::Result<interprocess::local_socket::Name<'static>> {
    use interprocess::local_socket::{GenericFilePath, GenericNamespaced, ToFsName, ToNsName};
    #[cfg(unix)]
    if let Some(dir) = dirs::runtime_dir() {
        return dir.join("calibre.sock").to_fs_name::<GenericFilePath>().map(|n| n.into_owned());
    }
    let user = std::env::var("USER").or_else(|_| std::env::var("USERNAME")).unwrap_or_default();
    format!("calibre-{user}.sock").to_ns_name::<GenericNamespaced>().map(|n| n.into_owned())
}

/// Hand `msg` to a calibre that is already running. True if one took it.
pub fn send_to_running(msg: &str) -> bool {
    use interprocess::local_socket::{traits::Stream as _, Stream};
    use std::io::Write;
    let Ok(name) = socket_name() else { return false };
    match Stream::connect(name) {
        Ok(mut s) => s.write_all(format!("{msg}\n").as_bytes()).is_ok(),
        Err(_) => false,
    }
}

/// Listen for later `calibre` / `calibre --quick-add` starts.
fn listen(tx: mpsc::Sender<Cmd>) {
    use interprocess::local_socket::{traits::ListenerExt, ListenerOptions};
    use std::io::BufRead;
    let Ok(name) = socket_name() else { return };
    #[cfg(unix)]
    if let Some(dir) = dirs::runtime_dir() {
        let _ = std::fs::remove_file(dir.join("calibre.sock")); // left behind by a crash
    }
    let listener = match ListenerOptions::new().name(name).create_sync() {
        Ok(l) => l,
        Err(e) => return eprintln!("calibre: can't listen for other starts ({e})"),
    };
    std::thread::spawn(move || {
        for conn in listener.incoming().flatten() {
            let mut line = String::new();
            let _ = std::io::BufReader::new(conn).read_line(&mut line);
            let cmd = if line.trim() == "quick-add" { Cmd::QuickAdd } else { Cmd::Show };
            if tx.send(cmd).is_err() {
                break;
            }
        }
    });
}

impl Desktop {
    pub fn start(app: &A) -> Rc<Desktop> {
        let (tx, rx) = mpsc::channel();
        listen(tx.clone());
        let tray_next = if app.demo { None } else { start_tray(tx.clone()) };
        let fired: Vec<(String, i64)> = app.store.get(store::FIRED).unwrap_or_default();
        let d = Rc::new(Desktop {
            cmds: rx,
            cmd_tx: tx,
            tray_ok: Cell::new(tray_next.is_some()),
            tray_next,
            fired: RefCell::new(fired.into_iter().collect()),
            last: Cell::new(now_ms() - LATE_MS),
            hotkey: RefCell::new(None),
            hotkey_name: RefCell::new("off".into()),
            timers: RefCell::new(vec![]),
        });
        *app.desk.borrow_mut() = Some(d.clone());

        // commands from the tray, the shortcut and later starts
        let poll = slint::Timer::default();
        let (wd, wa) = (Rc::downgrade(&d), Rc::downgrade(app));
        poll.start(slint::TimerMode::Repeated, Duration::from_millis(150), move || {
            let (Some(d), Some(app)) = (wd.upgrade(), wa.upgrade()) else { return };
            let hot = d.hotkey.borrow().as_ref().map(|(_, h)| h.id());
            while let Ok(e) = global_hotkey::GlobalHotKeyEvent::receiver().try_recv() {
                if Some(e.id()) == hot && e.state() == global_hotkey::HotKeyState::Pressed {
                    let _ = d.cmd_tx.send(Cmd::QuickAdd);
                }
            }
            while let Ok(cmd) = d.cmds.try_recv() {
                d.run(&app, cmd);
            }
        });
        // reminders and the tray line
        let tick = slint::Timer::default();
        let (wd, wa) = (Rc::downgrade(&d), Rc::downgrade(app));
        tick.start(slint::TimerMode::Repeated, Duration::from_millis(TICK_MS), move || {
            if let (Some(d), Some(app)) = (wd.upgrade(), wa.upgrade()) {
                d.tick(&app);
                d.refresh(&app);
            }
        });
        let first = slint::Timer::default();
        let (wd, wa) = (Rc::downgrade(&d), Rc::downgrade(app));
        first.start(slint::TimerMode::SingleShot, Duration::from_secs(3), move || {
            if let (Some(d), Some(app)) = (wd.upgrade(), wa.upgrade()) {
                d.tick(&app);
            }
        });
        d.timers.borrow_mut().extend([poll, tick, first]);

        // closing the window keeps calibre in the tray (when there is one and it's wanted)
        let (wd, wa) = (Rc::downgrade(&d), Rc::downgrade(app));
        app.ui().window().on_close_requested(move || {
            let keep = match (wd.upgrade(), wa.upgrade()) {
                (Some(d), Some(app)) => d.tray_ok.get() && app.st.borrow().settings.close_to_tray,
                _ => false,
            };
            if !keep {
                let _ = slint::quit_event_loop();
            }
            slint::CloseRequestResponse::HideWindow
        });
        d.settings_changed(app);
        d
    }

    fn run(&self, app: &A, cmd: Cmd) {
        match cmd {
            Cmd::Quit => {
                let _ = slint::quit_event_loop();
            }
            Cmd::Show | Cmd::QuickAdd => {
                let ui = app.ui();
                let _ = ui.show();
                ui.window().set_minimized(false);
                if cmd == Cmd::QuickAdd {
                    app.close_details();
                    app.open_quick();
                }
            }
        }
    }

    /// Show the reminders that came due since the last tick.
    fn tick(&self, app: &App) {
        let now = now_ms();
        let from = self.last.replace(now);
        if !app.st.borrow().settings.notifications {
            return;
        }
        let events = app.p.cached_events();
        let (cals, hidden) = {
            let st = app.st.borrow();
            (st.calendars.clone(), st.hidden.clone())
        };
        let due: Vec<_> = due_reminders(&events, &cals, &hidden, from, now).into_iter().filter(|r| !self.fired.borrow().contains_key(&r.key)).collect();
        if due.is_empty() {
            return;
        }
        {
            let mut fired = self.fired.borrow_mut();
            for r in &due {
                fired.insert(r.key.clone(), now);
            }
            let cutoff = now - 2 * 86_400_000;
            fired.retain(|_, t| *t >= cutoff);
            app.store.set(store::FIRED, &fired.iter().map(|(k, v)| (k.clone(), *v)).collect::<Vec<_>>());
        }
        // several at once (after sleep): only the latest for each event
        let mut by_event: HashMap<String, (String, String)> = HashMap::new();
        for r in due {
            by_event.insert(format!("{}{}", r.ev.id, r.ev.start.timestamp_millis()), (if r.ev.title.is_empty() { "(no title)".into() } else { r.ev.title.clone() }, reminder_body(r.ev, now)));
        }
        for (_, (title, body)) in by_event {
            std::thread::spawn(move || {
                let _ = notify_rust::Notification::new().appname("calibre").summary(&title).body(&body).show();
            });
        }
    }

    /// The tray's first line and tooltip, e.g. "Next: Standup · 9:30am".
    pub fn refresh(&self, app: &App) {
        let Some(tx) = &self.tray_next else { return };
        let hidden = app.st.borrow().hidden.clone();
        let _ = tx.send(next_line(&app.p.cached_events(), &hidden, crate::dates::now()));
    }

    /// The quick-add shortcut follows the settings.
    pub fn settings_changed(&self, app: &A) {
        let want = app.st.borrow().settings.hotkey.clone();
        if *self.hotkey_name.borrow() == want {
            return;
        }
        if let Some((m, h)) = self.hotkey.borrow_mut().take() {
            let _ = m.unregister(h);
        }
        *self.hotkey_name.borrow_mut() = want.clone();
        if want == "off" || app.demo {
            return;
        }
        let r = (|| -> Result<_, String> {
            let hk: global_hotkey::hotkey::HotKey = want.parse().map_err(|e| format!("{e:?}"))?;
            let m = global_hotkey::GlobalHotKeyManager::new().map_err(|e| e.to_string())?;
            m.register(hk).map_err(|e| e.to_string())?;
            Ok((m, hk))
        })();
        match r {
            Ok(x) => *self.hotkey.borrow_mut() = Some(x),
            Err(_) => {
                *self.hotkey_name.borrow_mut() = "off".into();
                if std::env::var_os("WAYLAND_DISPLAY").is_none() {
                    app.notify(&format!("Couldn't use {} system-wide (taken, or not supported on this desktop)", want.replace("CommandOrControl", "Ctrl")));
                }
            }
        }
    }
}
