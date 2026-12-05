// calibre - Tauri shell. Google Calendar sync lives in `google`, Taskwarrior in `tasks`.

mod google;
mod tasks;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .manage(google::GoogleState::new())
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
            tasks::tasks_pending
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
