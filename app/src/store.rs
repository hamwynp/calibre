//! What calibre keeps between runs: small JSON values, one file per key, in the app data dir
//! (the same dir the Tauri version used, so the Google sign-in carries over). On first run the old
//! version's WebKit localStorage is copied in.

use crate::dates::View;
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::collections::HashSet;
use std::path::PathBuf;

/// The app data dir: ~/.local/share/dev.calibre.app on Linux (the Tauri identifier's).
pub fn data_dir() -> PathBuf {
    let dir = dirs::data_dir().unwrap_or_else(|| PathBuf::from(".")).join("dev.calibre.app");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

#[derive(Clone)]
pub struct Store {
    dir: PathBuf,
}

impl Store {
    pub fn open(dir: PathBuf) -> Self {
        let state = dir.join("state");
        let first = !state.exists();
        let _ = std::fs::create_dir_all(&state);
        let s = Store { dir: state };
        if first {
            s.migrate(&dir);
        }
        s
    }

    /// A store that keeps nothing on disk (demo / screenshots).
    pub fn temp() -> Self {
        // one folder per store: tests make several at once in the same process
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("calibre-demo-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::create_dir_all(&dir);
        Store { dir }
    }

    fn path(&self, key: &str) -> PathBuf {
        let safe: String = key.chars().map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '-' { c } else { '_' }).collect();
        self.dir.join(safe + ".json")
    }

    pub fn get_raw(&self, key: &str) -> Option<String> {
        std::fs::read_to_string(self.path(key)).ok()
    }
    pub fn set_raw(&self, key: &str, value: &str) {
        // write then rename, so a crash never leaves half a file
        let p = self.path(key);
        let tmp = p.with_extension("tmp");
        if std::fs::write(&tmp, value).is_ok() {
            let _ = std::fs::rename(&tmp, &p);
        }
    }
    pub fn remove(&self, key: &str) {
        let _ = std::fs::remove_file(self.path(key));
    }
    pub fn get<T: DeserializeOwned>(&self, key: &str) -> Option<T> {
        serde_json::from_str(&self.get_raw(key)?).ok()
    }
    pub fn set<T: Serialize>(&self, key: &str, v: &T) {
        if let Ok(s) = serde_json::to_string(v) {
            self.set_raw(key, &s);
        }
    }
    pub fn get_set(&self, key: &str) -> HashSet<String> {
        self.get::<Vec<String>>(key).unwrap_or_default().into_iter().collect()
    }
    pub fn set_set(&self, key: &str, s: &HashSet<String>) {
        let mut v: Vec<&String> = s.iter().collect();
        v.sort();
        self.set(key, &v);
    }

    /// Copy the Tauri version's localStorage (WebKit's SQLite file, UTF-16 values) into this store.
    fn migrate(&self, app_dir: &std::path::Path) {
        let db = app_dir.join("localstorage").join("tauri_localhost_0.localstorage");
        if !db.exists() {
            return;
        }
        let Ok(conn) = rusqlite::Connection::open_with_flags(&db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY) else { return };
        let Ok(mut stmt) = conn.prepare("SELECT key, value FROM ItemTable") else { return };
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Vec<u8>>(1)?)));
        let Ok(rows) = rows else { return };
        for (key, value) in rows.flatten() {
            if !key.starts_with("calibre.") {
                continue;
            }
            let units: Vec<u16> = value.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
            let text = String::from_utf16_lossy(&units);
            // the old app stored some values as bare strings ("1", "60"); keep everything as JSON
            let json = if serde_json::from_str::<serde_json::Value>(&text).is_ok() { text } else { serde_json::to_string(&text).unwrap_or_default() };
            self.set_raw(&key, &json);
        }
    }
}

pub const DISMISSED: &str = "calibre.dismissed";
pub const HIDDEN: &str = "calibre.hiddenCalendars";
pub const COLLAPSED: &str = "calibre.sideCollapsed";
pub const SIDEBAR: &str = "calibre.sidebar";
pub const ZOOM: &str = "calibre.zoom.px";
pub const LAST_CAL: &str = "calibre.lastCalendar";
pub const DRAFT: &str = "calibre.draft";
pub const FIRED: &str = "calibre.reminders.fired";
const SETTINGS: &str = "calibre.settings";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    Dark,
    Light,
    System,
}

pub const HOTKEYS: [&str; 4] = ["off", "CommandOrControl+Alt+C", "CommandOrControl+Alt+Space", "Super+Shift+C"];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// Show Shamsi (Jalali) dates next to the Gregorian ones.
    pub shamsi: bool,
    /// 6 = Saturday, 0 = Sunday, 1 = Monday.
    pub week_start: u32,
    pub hour24: bool,
    /// The view calibre starts with.
    pub default_view: View,
    pub theme: Theme,
    /// Desktop notifications for event reminders.
    pub notifications: bool,
    /// Closing the window keeps calibre in the tray.
    pub close_to_tray: bool,
    /// Global shortcut that shows calibre with quick add, or "off".
    pub hotkey: String,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { shamsi: true, week_start: 1, hour24: false, default_view: View::Week, theme: Theme::Dark, notifications: true, close_to_tray: true, hotkey: HOTKEYS[1].into() }
    }
}

impl Store {
    pub fn settings(&self) -> Settings {
        let mut s: Settings = self.get(SETTINGS).unwrap_or_default();
        if ![6, 0, 1].contains(&s.week_start) {
            s.week_start = 1;
        }
        if !HOTKEYS.contains(&s.hotkey.as_str()) {
            s.hotkey = HOTKEYS[1].into();
        }
        s
    }
    pub fn save_settings(&self, s: &Settings) {
        self.set(SETTINGS, s);
    }
    pub fn sidebar_shown(&self) -> bool {
        self.get::<String>(SIDEBAR).as_deref() != Some("0")
    }
    pub fn save_sidebar(&self, on: bool) {
        self.set(SIDEBAR, &if on { "1" } else { "0" });
    }
    /// A number the old app may have stored as a string.
    pub fn get_num(&self, key: &str) -> Option<f64> {
        let v: serde_json::Value = self.get(key)?;
        v.as_f64().or_else(|| v.as_str()?.parse().ok())
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Draft {
    pub title: String,
    pub date: String,
    pub start: String,
    pub len: String,
    pub until: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_settings_fall_back() {
        let s: Settings = serde_json::from_str(r#"{"weekStart":6,"theme":"light","extra":1}"#).unwrap();
        assert_eq!(s.week_start, 6);
        assert_eq!(s.theme, Theme::Light);
        assert!(s.shamsi);
        assert_eq!(s.default_view, View::Week); // settings saved before there was a choice
        let s: Settings = serde_json::from_str(r#"{"defaultView":"year"}"#).unwrap();
        assert_eq!(s.default_view, View::Year);
    }
}
