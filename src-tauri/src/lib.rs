// calibre - Tauri shell. Google Calendar sync lives in `google`, Taskwarrior in `tasks`,
// the tray icon (next event, show, new event, quit) and close-to-tray here.

mod google;
mod tasks;

use std::sync::atomic::{AtomicBool, Ordering};
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, State, Wry};

/// Desktop state: whether closing the window keeps calibre running in the tray, and the tray's
/// "next event" line.
struct Desktop {
    close_to_tray: AtomicBool,
    /// False when the desktop has no tray (closing then quits, or the app would be unreachable).
    tray_ok: AtomicBool,
    next: std::sync::Mutex<Option<MenuItem<Wry>>>,
}

fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

/// Closing the window hides it to the tray (so reminders keep coming) when this is on.
#[tauri::command]
fn set_close_to_tray(st: State<'_, Desktop>, on: bool) {
    st.close_to_tray.store(on, Ordering::Relaxed);
}

/// The tray's first line and tooltip, e.g. "Next: Standup · 9:30am".
#[tauri::command]
fn set_tray_next(app: AppHandle, st: State<'_, Desktop>, text: String) {
    if let Some(item) = st.next.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        let _ = item.set_text(&text);
    }
    if let Some(tray) = app.tray_by_id("main") {
        let _ = tray.set_tooltip(Some(format!("calibre\n{text}")));
    }
}

fn build_tray(app: &AppHandle) -> tauri::Result<()> {
    let next = MenuItem::with_id(app, "next", "calibre", false, None::<&str>)?;
    let show = MenuItem::with_id(app, "show", "Show calibre", true, None::<&str>)?;
    let add = MenuItem::with_id(app, "add", "Quick add…", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let sep = PredefinedMenuItem::separator(app)?;
    let menu = Menu::with_items(app, &[&next, &sep, &show, &add, &quit])?;
    let icon = app.default_window_icon().cloned().ok_or(tauri::Error::InvalidIcon(std::io::Error::other("no icon")))?;
    TrayIconBuilder::with_id("main")
        .icon(icon)
        .tooltip("calibre")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, e| match e.id().as_ref() {
            "show" => show_main(app),
            "add" => {
                show_main(app);
                let _ = app.emit("quick-add", ());
            }
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, e| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                let app = tray.app_handle();
                match app.get_webview_window("main") {
                    Some(w) if w.is_visible().unwrap_or(false) && w.is_focused().unwrap_or(false) => {
                        let _ = w.hide();
                    }
                    _ => show_main(app),
                }
            }
        })
        .build(app)?;
    *app.state::<Desktop>().next.lock().unwrap_or_else(|e| e.into_inner()) = Some(next);
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // WebKitGTK's DMABUF renderer hands every frame to GTK3, which reads it back through the CPU:
    // at a 2x buffer on an integrated GPU (worse in power-saver mode) that caps the window at ~10 fps.
    // The older path is several times faster. Set the variable yourself (e.g. to 0) to override.
    #[cfg(target_os = "linux")]
    if std::env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER").is_none() {
        // SAFETY: first thing in the process, before any other thread exists
        unsafe { std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1") };
    }
    let mut builder = tauri::Builder::default();
    #[cfg(desktop)]
    {
        // a second launch shows the running calibre instead of starting another
        builder = builder
            .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| show_main(app)))
            .plugin(tauri_plugin_global_shortcut::Builder::new().build())
            .plugin(tauri_plugin_updater::Builder::new().build());
    }
    builder
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_process::init())
        .manage(google::GoogleState::new())
        .manage(Desktop { close_to_tray: AtomicBool::new(true), tray_ok: AtomicBool::new(false), next: std::sync::Mutex::new(None) })
        .setup(|app| {
            match build_tray(app.handle()) {
                Ok(()) => app.state::<Desktop>().tray_ok.store(true, Ordering::Relaxed),
                Err(e) => eprintln!("calibre: no tray icon ({e}); closing the window will quit"),
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                let st = window.state::<Desktop>();
                if st.close_to_tray.load(Ordering::Relaxed) && st.tray_ok.load(Ordering::Relaxed) {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            google::google_signed_in,
            google::google_sign_in,
            google::google_sign_in_cancel,
            google::google_sign_out,
            google::google_calendars,
            google::google_events,
            google::google_create,
            google::google_event_detail,
            google::google_update,
            google::google_move,
            google::google_delete,
            google::google_rsvp,
            google::google_search,
            tasks::tasks_pending,
            set_close_to_tray,
            set_tray_next
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
