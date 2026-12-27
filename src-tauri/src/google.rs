//! Google Calendar access (REST API v3) with a built-in sign-in.
//!
//! Sign-in is OAuth 2.0 for installed apps: the system browser opens Google's consent page,
//! Google redirects to a temporary `http://127.0.0.1:<port>` listener, and the code is exchanged
//! (with PKCE) for a refresh token that is kept in the OS keychain (or, where there is none,
//! owner-only in `google-token.json` in the app data dir). Access tokens are refreshed as needed.
//!
//! The OAuth *client* (id + secret) comes from, in order: `google-client.json` in the app data
//! dir, a client embedded at build time (`CALIBRE_GOOGLE_CLIENT_ID` / `_SECRET`), or the client of
//! an existing sign-in. See docs/GOOGLE_SETUP.md.

use futures::future::join_all;
use reqwest::Method;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::time::{Duration, Instant};
use base64::Engine;
use rand::{distributions::Alphanumeric, Rng};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{AppHandle, Manager, State};
use tauri_plugin_opener::OpenerExt;

const API: &str = "https://www.googleapis.com/calendar/v3/";

pub struct GoogleState {
    client: reqwest::Client,
    access: tokio::sync::Mutex<Option<(String, Instant)>>,
    /// Cancel flag of the sign-in that is waiting for the browser, if any.
    sign_in: std::sync::Mutex<Option<Arc<AtomicBool>>>,
}

impl GoogleState {
    pub fn new() -> Self {
        Self {
            client: reqwest::Client::builder()
                .timeout(Duration::from_secs(25))
                .build()
                .expect("http client"),
            access: tokio::sync::Mutex::new(None),
            sign_in: std::sync::Mutex::new(None),
        }
    }

    /// Stop the sign-in that is waiting, if there is one.
    fn cancel_sign_in(&self) {
        if let Some(flag) = self.sign_in.lock().unwrap_or_else(|e| e.into_inner()).take() {
            flag.store(true, Ordering::Relaxed);
        }
    }

    /// Start a sign-in (replacing any earlier one); returns its cancel flag.
    fn new_sign_in(&self) -> Arc<AtomicBool> {
        self.cancel_sign_in();
        let flag = Arc::new(AtomicBool::new(false));
        *self.sign_in.lock().unwrap_or_else(|e| e.into_inner()) = Some(flag.clone());
        flag
    }

    /// Drop the cached access token if it is still `token` (Google rejected it).
    async fn forget(&self, token: &str) {
        let mut guard = self.access.lock().await;
        if guard.as_ref().is_some_and(|(t, _)| t == token) {
            *guard = None;
        }
    }
}

#[derive(Serialize, Deserialize, Clone)]
struct StoredToken {
    client_id: String,
    client_secret: String,
    refresh_token: String,
    #[serde(default = "default_token_uri")]
    token_uri: String,
}

fn default_token_uri() -> String {
    "https://oauth2.googleapis.com/token".into()
}

/// Prefix on errors that mean "Google could not be reached": the change can wait in the offline queue.
const OFFLINE: &str = "OFFLINE: ";

fn friendly(e: reqwest::Error) -> String {
    if e.is_timeout() {
        format!("{OFFLINE}Google took too long to answer - check your internet connection")
    } else if e.is_connect() || e.is_request() {
        format!("{OFFLINE}Can't reach Google - check your internet connection")
    } else {
        e.to_string()
    }
}

fn token_path(app: &AppHandle) -> Result<std::path::PathBuf, String> {
    let dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir.join("google-token.json"))
}

/// Prefix on errors that mean "the user has to sign in (again)"; the UI shows the sign-in card.
const SIGN_IN: &str = "SIGN_IN: ";

fn write_private(path: &std::path::Path, text: &str) -> Result<(), String> {
    std::fs::write(path, text).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

fn client_path(app: &AppHandle) -> Result<std::path::PathBuf, String> {
    let dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir.join("google-client.json"))
}

#[derive(Serialize, Deserialize, Clone)]
struct ClientConfig {
    client_id: String,
    client_secret: String,
}

/// Where the OAuth client comes from (see the module docs).
fn client_config(app: &AppHandle) -> Result<ClientConfig, String> {
    if let Ok(txt) = std::fs::read_to_string(client_path(app)?)
        && let Ok(c) = serde_json::from_str::<ClientConfig>(&txt)
    {
        return Ok(c);
    }
    // (CI sets these from repository secrets; unset secrets come through as empty strings)
    if let (Some(id), Some(secret)) = (option_env!("CALIBRE_GOOGLE_CLIENT_ID"), option_env!("CALIBRE_GOOGLE_CLIENT_SECRET"))
        && !id.is_empty()
        && !secret.is_empty()
    {
        return Ok(ClientConfig { client_id: id.into(), client_secret: secret.into() });
    }
    if let Ok(t) = read_token(app) {
        return Ok(ClientConfig { client_id: t.client_id, client_secret: t.client_secret });
    }
    Err("No Google client configured. Create an OAuth client and put it in google-client.json (see docs/GOOGLE_SETUP.md).".into())
}

/// Remember the client so signing out and back in keeps working.
fn remember_client(app: &AppHandle, c: &ClientConfig) {
    if let Ok(p) = client_path(app)
        && !p.exists()
        && let Ok(txt) = serde_json::to_string(c)
    {
        let _ = write_private(&p, &txt);
    }
}

/// The sign-in's entry in the OS keychain (macOS Keychain, Windows Credential Manager, Secret
/// Service on Linux), when there is one.
fn keychain() -> Option<keyring::Entry> {
    keyring::Entry::new("dev.calibre.app", "google-sign-in").ok()
}

/// Keep the sign-in in the keychain if possible (and remove the file), else in the owner-only file.
fn write_token(app: &AppHandle, tok: &StoredToken) -> Result<(), String> {
    let txt = serde_json::to_string(tok).map_err(|e| e.to_string())?;
    if let Some(k) = keychain()
        && k.set_password(&txt).is_ok()
        && k.get_password().ok().as_deref() == Some(txt.as_str())
    {
        let _ = std::fs::remove_file(token_path(app)?);
        return Ok(());
    }
    write_private(&token_path(app)?, &txt)
}

fn read_token(app: &AppHandle) -> Result<StoredToken, String> {
    let not_signed_in = || format!("{SIGN_IN}Not signed in to Google");
    if let Some(Ok(txt)) = keychain().map(|k| k.get_password())
        && let Ok(t) = serde_json::from_str::<StoredToken>(&txt)
    {
        return Ok(t);
    }
    let txt = std::fs::read_to_string(token_path(app)?).map_err(|_| not_signed_in())?;
    let tok = serde_json::from_str::<StoredToken>(&txt).map_err(|_| not_signed_in())?;
    // a sign-in from before the keychain was used: move it there
    let _ = write_token(app, &tok);
    Ok(tok)
}

fn forget_token(app: &AppHandle) -> Result<(), String> {
    if let Some(k) = keychain() {
        let _ = k.delete_credential();
    }
    let _ = std::fs::remove_file(token_path(app)?);
    Ok(())
}

async fn access_token(app: &AppHandle, st: &GoogleState) -> Result<String, String> {
    let mut guard = st.access.lock().await;
    if let Some((t, exp)) = guard.as_ref()
        && Instant::now() < *exp
    {
        return Ok(t.clone());
    }
    let tok = read_token(app)?;
    let resp = st
        .client
        .post(&tok.token_uri)
        .form(&[
            ("client_id", tok.client_id.as_str()),
            ("client_secret", tok.client_secret.as_str()),
            ("refresh_token", tok.refresh_token.as_str()),
            ("grant_type", "refresh_token"),
        ])
        .send()
        .await
        .map_err(friendly)?;
    let ok = resp.status().is_success();
    let body: Value = resp.json().await.map_err(|e| e.to_string())?;
    if !ok {
        return Err(if body["error"] == "invalid_grant" {
            format!("{SIGN_IN}Google sign-in expired - please sign in again")
        } else {
            format!("Google sign-in failed: {}", body["error_description"].as_str().unwrap_or("unknown error"))
        });
    }
    let access = body["access_token"].as_str().ok_or("no access token in response")?.to_string();
    let ttl = body["expires_in"].as_u64().unwrap_or(3000).saturating_sub(60);
    *guard = Some((access.clone(), Instant::now() + Duration::from_secs(ttl)));
    Ok(access)
}

/// A failed API call: the HTTP status (if Google answered) and a message for the user.
#[derive(Debug)]
struct ApiError {
    status: Option<u16>,
    message: String,
}

impl From<ApiError> for String {
    fn from(e: ApiError) -> String {
        e.message
    }
}

impl From<String> for ApiError {
    fn from(message: String) -> Self {
        ApiError { status: None, message }
    }
}

fn is_rate_limit(status: u16, reason: &str) -> bool {
    status == 429 || (status == 403 && matches!(reason, "rateLimitExceeded" | "userRateLimitExceeded"))
}

/// How long to wait before trying a failed request again, or `None` to give up. Rate limits are
/// always retried (Google did nothing); server errors only when repeating the request is harmless.
fn retry_delay(method: &Method, status: u16, reason: &str, attempt: u32) -> Option<Duration> {
    const RETRIES: u32 = 3;
    let repeatable = [Method::GET, Method::PATCH, Method::DELETE].contains(method);
    let transient = is_rate_limit(status, reason) || (repeatable && matches!(status, 500 | 502 | 503 | 504));
    (transient && attempt < RETRIES).then(|| Duration::from_millis(500 << attempt))
}

fn error_message(status: u16, reason: &str, detail: &str) -> String {
    match status {
        _ if is_rate_limit(status, reason) => "Google is limiting requests - try again in a minute".into(),
        403 => format!("Google didn't allow that: {detail}"),
        404 | 410 => "Google can't find that - it may already have been deleted".into(),
        500..=599 => format!("Google is having trouble right now (error {status}) - try again shortly"),
        _ => format!("Google error {status}: {detail}"),
    }
}

/// Send an API request with the current access token. A rejected token is dropped and replaced
/// once; transient failures are retried (see `retry_delay`).
async fn send(app: &AppHandle, st: &GoogleState, req: reqwest::RequestBuilder) -> Result<reqwest::Response, ApiError> {
    let mut attempt = 0;
    let mut replaced_token = false;
    loop {
        let token = access_token(app, st).await?;
        let request = req
            .try_clone()
            .ok_or_else(|| "request can't be repeated".to_string())?
            .bearer_auth(&token)
            .build()
            .map_err(|e| e.to_string())?;
        let method = request.method().clone();
        let resp = st.client.execute(request).await.map_err(friendly)?;
        let status = resp.status().as_u16();
        if resp.status().is_success() {
            return Ok(resp);
        }
        let body: Value = resp.json().await.unwrap_or(Value::Null);
        if status == 401 {
            st.forget(&token).await;
            if !replaced_token {
                replaced_token = true;
                continue;
            }
            return Err(ApiError { status: Some(status), message: format!("{SIGN_IN}Google rejected the sign-in - please sign in again") });
        }
        let reason = body["error"]["errors"][0]["reason"].as_str().unwrap_or("");
        match retry_delay(&method, status, reason, attempt) {
            Some(wait) => {
                tokio::time::sleep(wait).await;
                attempt += 1;
            }
            None => {
                let detail = body["error"]["message"].as_str().unwrap_or("request failed");
                return Err(ApiError { status: Some(status), message: error_message(status, reason, detail) });
            }
        }
    }
}

async fn read_json(resp: reqwest::Response) -> Result<Value, String> {
    resp.json().await.map_err(|e| e.to_string())
}

/// GET every page of a list, returning all of its `items`.
async fn list_all(app: &AppHandle, st: &GoogleState, url: reqwest::Url, query: &[(&str, &str)]) -> Result<Vec<Value>, String> {
    let mut items = vec![];
    let mut page: Option<String> = None;
    loop {
        let mut req = st.client.get(url.clone()).query(query);
        if let Some(p) = &page {
            req = req.query(&[("pageToken", p)]);
        }
        let mut body = read_json(send(app, st, req).await?).await?;
        if let Value::Array(more) = body["items"].take() {
            items.extend(more);
        }
        match body["nextPageToken"].as_str() {
            Some(p) => page = Some(p.to_string()),
            None => return Ok(items),
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CalendarDto {
    id: String,
    name: String,
    color: String,
    writable: bool,
    primary: bool,
    /// Minutes before the start of the calendar's default popup reminders.
    default_reminders: Vec<u32>,
}

/// Minutes of the popup reminders in a list like `[{ "method": "popup", "minutes": 10 }]`.
fn popup_minutes(list: &Value) -> Vec<u32> {
    let mut out: Vec<u32> = list
        .as_array()
        .map(|a| a.iter().filter(|r| r["method"] == "popup").filter_map(|r| r["minutes"].as_u64()).map(|m| m as u32).collect())
        .unwrap_or_default();
    out.sort_unstable();
    out.dedup();
    out
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct AttendeeDto {
    email: String,
    name: Option<String>,
    /// accepted, declined, tentative or needsAction
    response: String,
    #[serde(rename = "self")]
    is_self: bool,
    organizer: bool,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct EventDto {
    id: String,
    title: String,
    calendar_id: String,
    /// RFC 3339 date-time, or `YYYY-MM-DD` for all-day events.
    start: String,
    end: String,
    all_day: bool,
    recurring: bool,
    /// For an occurrence of a repeating event: the id of the whole series.
    recurring_event_id: Option<String>,
    /// Set (with only the id) for an event deleted since an incremental fetch's `updatedMin`.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    cancelled: bool,
    location: Option<String>,
    description: Option<String>,
    /// A video call link (Google Meet or another conference).
    meet_url: Option<String>,
    html_link: Option<String>,
    /// Google's event color ("1".."11"); None = the calendar's color.
    color_id: Option<String>,
    /// "Show as free".
    transparent: bool,
    /// Popup reminders (minutes before); None = the calendar's defaults.
    reminders: Option<Vec<u32>>,
    attendees: Vec<AttendeeDto>,
    /// Your own answer to the invitation, when you are a guest.
    my_response: Option<String>,
    /// Whether you organize the event (only the organizer can change guests' details).
    organizer_self: bool,
}

/// The API reports Google's old "classic" calendar colors; calendar.google.com draws the
/// "modern" set. Custom colors are passed through.
fn web_color(api: &str) -> String {
    let hex = api.to_ascii_lowercase();
    match hex.as_str() {
        "#ac725e" => "#795548", "#d06b64" => "#e67c73", "#f83a22" => "#d50000", "#fa573c" => "#f4511e",
        "#ff7537" => "#ef6c00", "#ffad46" => "#f09300", "#42d692" => "#009688", "#16a765" => "#0b8043",
        "#7bd148" => "#7cb342", "#b3dc6c" => "#c0ca33", "#fbe983" => "#e4c441", "#fad165" => "#f6bf26",
        "#92e1c0" => "#33b679", "#9fe1e7" => "#039be5", "#9fc6e7" => "#4285f4", "#4986e7" => "#3f51b5",
        "#9a9cff" => "#7986cb", "#b99aff" => "#b39ddb", "#c2c2c2" => "#616161", "#cabdbf" => "#a79b8e",
        "#cca6ac" => "#ad1457", "#f691b2" => "#d81b60", "#cd74e6" => "#8e24aa", "#a47ae2" => "#9e69af",
        other => other,
    }
    .to_string()
}

#[tauri::command]
pub async fn google_calendars(app: AppHandle, st: State<'_, GoogleState>) -> Result<Vec<CalendarDto>, String> {
    let url = reqwest::Url::parse(&format!("{API}users/me/calendarList")).map_err(|e| e.to_string())?;
    let mut out = vec![];
    for c in list_all(&app, &st, url, &[("maxResults", "250")]).await? {
        if c["hidden"] == true || c["selected"] == false {
            continue;
        }
        let role = c["accessRole"].as_str().unwrap_or("reader");
        out.push(CalendarDto {
            id: c["id"].as_str().unwrap_or_default().to_string(),
            name: c["summaryOverride"].as_str().or(c["summary"].as_str()).unwrap_or("Calendar").to_string(),
            color: web_color(c["backgroundColor"].as_str().unwrap_or("#8b93a7")),
            writable: role == "owner" || role == "writer",
            primary: c["primary"] == true,
            default_reminders: popup_minutes(&c["defaultReminders"]),
        });
    }
    Ok(out)
}

fn meet_url(e: &Value) -> Option<String> {
    if let Some(l) = e["hangoutLink"].as_str() {
        return Some(l.to_string());
    }
    e["conferenceData"]["entryPoints"]
        .as_array()?
        .iter()
        .find(|p| p["entryPointType"] == "video")
        .and_then(|p| p["uri"].as_str())
        .map(str::to_string)
}

fn attendees_of(e: &Value) -> Vec<AttendeeDto> {
    e["attendees"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter(|p| p["resource"] != true)
                .map(|p| AttendeeDto {
                    email: p["email"].as_str().unwrap_or_default().to_string(),
                    name: p["displayName"].as_str().map(str::to_string),
                    response: p["responseStatus"].as_str().unwrap_or("needsAction").to_string(),
                    is_self: p["self"] == true,
                    organizer: p["organizer"] == true,
                })
                .collect()
        })
        .unwrap_or_default()
}

fn cancelled_event(id: &str, calendar_id: &str) -> EventDto {
    EventDto {
        id: id.to_string(),
        title: String::new(),
        calendar_id: calendar_id.to_string(),
        start: String::new(),
        end: String::new(),
        all_day: false,
        recurring: false,
        recurring_event_id: None,
        cancelled: true,
        location: None,
        description: None,
        meet_url: None,
        html_link: None,
        color_id: None,
        transparent: false,
        reminders: None,
        attendees: vec![],
        my_response: None,
        organizer_self: false,
    }
}

fn map_event(e: &Value, calendar_id: &str) -> Option<EventDto> {
    if e["status"] == "cancelled" {
        return None;
    }
    let text = |k: &str| e[k].as_str().filter(|s| !s.trim().is_empty()).map(str::to_string);
    let attendees = attendees_of(e);
    let (start, all_day) = match e["start"]["dateTime"].as_str() {
        Some(s) => (s.to_string(), false),
        None => (e["start"]["date"].as_str()?.to_string(), true),
    };
    let end = e["end"]["dateTime"].as_str().or(e["end"]["date"].as_str())?.to_string();
    Some(EventDto {
        id: e["id"].as_str()?.to_string(),
        title: e["summary"].as_str().unwrap_or("(no title)").to_string(),
        calendar_id: calendar_id.to_string(),
        start,
        end,
        all_day,
        recurring: e.get("recurringEventId").is_some(),
        recurring_event_id: e["recurringEventId"].as_str().map(str::to_string),
        cancelled: false,
        location: text("location"),
        description: text("description"),
        meet_url: meet_url(e),
        html_link: text("htmlLink"),
        color_id: text("colorId"),
        transparent: e["transparency"] == "transparent",
        reminders: if e["reminders"]["useDefault"] == false { Some(popup_minutes(&e["reminders"]["overrides"])) } else { None },
        my_response: attendees.iter().find(|a| a.is_self).map(|a| a.response.clone()),
        organizer_self: e["organizer"]["self"] == true || e["organizer"].is_null(),
        attendees,
    })
}

fn events_url(calendar_id: &str) -> Result<reqwest::Url, String> {
    let mut url = reqwest::Url::parse(&format!("{API}calendars/")).map_err(|e| e.to_string())?;
    url.path_segments_mut()
        .map_err(|_| "bad url".to_string())?
        .pop_if_empty()
        .push(calendar_id)
        .push("events");
    Ok(url)
}

async fn calendar_events(
    app: &AppHandle,
    st: &GoogleState,
    calendar_id: &str,
    time_min: &str,
    time_max: &str,
    updated_min: Option<&str>,
) -> Result<Vec<EventDto>, String> {
    let mut query = vec![
        ("timeMin", time_min),
        ("timeMax", time_max),
        ("singleEvents", "true"),
        ("orderBy", "startTime"),
        ("maxResults", "2500"),
    ];
    // incremental: only what changed since then, deletions included
    if let Some(u) = updated_min {
        query.extend([("updatedMin", u), ("showDeleted", "true")]);
    }
    let items = list_all(app, st, events_url(calendar_id)?, &query).await?;
    Ok(items
        .iter()
        .filter_map(|e| match (e["status"] == "cancelled", e["id"].as_str()) {
            (true, Some(id)) if updated_min.is_some() => Some(cancelled_event(id, calendar_id)),
            _ => map_event(e, calendar_id),
        })
        .collect())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FailedDto {
    calendar_id: String,
    message: String,
}

#[derive(Serialize)]
pub struct EventsDto {
    events: Vec<EventDto>,
    /// Calendars that could not be read; the UI keeps what it had for them.
    failed: Vec<FailedDto>,
}

/// Combine the per-calendar results. It is an error only if every calendar failed.
fn collect_events(calendar_ids: &[String], results: Vec<Result<Vec<EventDto>, String>>) -> Result<EventsDto, String> {
    let mut out = EventsDto { events: vec![], failed: vec![] };
    for (id, r) in calendar_ids.iter().zip(results) {
        match r {
            Ok(mut v) => out.events.append(&mut v),
            Err(message) => out.failed.push(FailedDto { calendar_id: id.clone(), message }),
        }
    }
    match out.failed.first() {
        Some(f) if out.failed.len() == calendar_ids.len() => Err(f.message.clone()),
        _ => Ok(out),
    }
}

#[tauri::command]
pub async fn google_events(
    app: AppHandle,
    st: State<'_, GoogleState>,
    time_min: String,
    time_max: String,
    calendar_ids: Vec<String>,
    updated_min: Option<String>,
) -> Result<EventsDto, String> {
    // fail once, up front, when offline or signed out
    access_token(&app, &st).await?;
    let results = join_all(calendar_ids.iter().map(|id| calendar_events(&app, &st, id, &time_min, &time_max, updated_min.as_deref()))).await;
    collect_events(&calendar_ids, results)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewEventArgs {
    /// Chosen by the UI and reused when a create is retried, so it can't make two events.
    id: String,
    calendar_id: String,
    title: String,
    all_day: bool,
    /// `YYYY-MM-DD` (all-day) or local `YYYY-MM-DDTHH:MM:SS` (timed).
    start: String,
    end: String,
    time_zone: String,
    /// e.g. `RRULE:FREQ=WEEKLY;COUNT=10`
    recurrence: Option<String>,
    #[serde(flatten)]
    extra: Extras,
}

/// Details beyond the times, shared by create and update. `None` leaves a field alone (update)
/// or unset (create); an empty string / list clears it.
#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Extras {
    location: Option<String>,
    description: Option<String>,
    /// "1".."11", or "" for the calendar's color.
    color_id: Option<String>,
    /// true = show as free.
    transparent: Option<bool>,
    /// Popup reminders in minutes; `use_default_reminders` wins when true.
    reminders: Option<Vec<u32>>,
    use_default_reminders: Option<bool>,
}

fn apply_extras(body: &mut Value, x: &Extras) {
    if let Some(v) = &x.location {
        body["location"] = json!(v);
    }
    if let Some(v) = &x.description {
        body["description"] = json!(v);
    }
    if let Some(v) = &x.color_id {
        body["colorId"] = if v.is_empty() { Value::Null } else { json!(v) };
    }
    if let Some(v) = x.transparent {
        body["transparency"] = json!(if v { "transparent" } else { "opaque" });
    }
    if x.use_default_reminders == Some(true) {
        body["reminders"] = json!({ "useDefault": true });
    } else if let Some(r) = &x.reminders {
        let overrides: Vec<Value> = r.iter().map(|m| json!({ "method": "popup", "minutes": m })).collect();
        body["reminders"] = json!({ "useDefault": false, "overrides": overrides });
    }
}

fn create_body(args: &NewEventArgs) -> Value {
    let mut body = if args.all_day {
        json!({ "id": args.id, "summary": args.title, "start": { "date": args.start }, "end": { "date": args.end } })
    } else {
        json!({
            "id": args.id,
            "summary": args.title,
            "start": { "dateTime": args.start, "timeZone": args.time_zone },
            "end": { "dateTime": args.end, "timeZone": args.time_zone },
        })
    };
    if let Some(r) = args.recurrence.as_deref().filter(|r| !r.is_empty()) {
        body["recurrence"] = json!([r]);
    }
    apply_extras(&mut body, &args.extra);
    body
}

#[tauri::command]
pub async fn google_create(app: AppHandle, st: State<'_, GoogleState>, args: NewEventArgs) -> Result<EventDto, String> {
    let url = events_url(&args.calendar_id)?;
    let mut body = create_body(&args);
    let created = match send(&app, &st, st.client.post(url.clone()).json(&body)).await {
        Ok(resp) => read_json(resp).await?,
        // an earlier attempt got through after all
        Err(e) if e.status == Some(409) => {
            let existing = fetch_event(&app, &st, &args.calendar_id, &args.id).await?;
            if existing["status"] == "cancelled" {
                // ...but it was deleted since: add a fresh one under a new id
                body.as_object_mut().map(|b| b.remove("id"));
                read_json(send(&app, &st, st.client.post(url).json(&body)).await?).await?
            } else {
                existing
            }
        }
        Err(e) => return Err(e.into()),
    };
    map_event(&created, &args.calendar_id).ok_or_else(|| "unexpected response from Google".to_string())
}

fn event_url(calendar_id: &str, event_id: &str) -> Result<reqwest::Url, String> {
    let mut url = events_url(calendar_id)?;
    url.path_segments_mut().map_err(|_| "bad url".to_string())?.push(event_id);
    Ok(url)
}

async fn fetch_event(app: &AppHandle, st: &GoogleState, calendar_id: &str, event_id: &str) -> Result<Value, String> {
    read_json(send(app, st, st.client.get(event_url(calendar_id, event_id)?)).await?).await
}

/// When an event starts and ends, as the edit form needs it.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TimesDto {
    /// RFC 3339 date-time, or `YYYY-MM-DD` for all-day events.
    start: String,
    end: String,
    all_day: bool,
    start_time_zone: Option<String>,
    end_time_zone: Option<String>,
}

fn times_of(e: &Value) -> Option<TimesDto> {
    let (start, all_day) = match e["start"]["dateTime"].as_str() {
        Some(s) => (s.to_string(), false),
        None => (e["start"]["date"].as_str()?.to_string(), true),
    };
    let end = e["end"]["dateTime"].as_str().or(e["end"]["date"].as_str())?.to_string();
    let zone = |side: &str| e[side]["timeZone"].as_str().map(str::to_string);
    Some(TimesDto { start, end, all_day, start_time_zone: zone("start"), end_time_zone: zone("end") })
}

/// The first `RRULE:` line of an event, if it has one.
fn rule_of(e: &Value) -> Option<String> {
    e["recurrence"].as_array()?.iter().filter_map(|r| r.as_str()).find(|r| r.starts_with("RRULE:")).map(str::to_string)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SeriesDto {
    id: String,
    #[serde(flatten)]
    times: TimesDto,
    recurrence: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DetailDto {
    #[serde(flatten)]
    times: TimesDto,
    /// Set when this event is an occurrence of a repeating event: the whole series.
    series: Option<SeriesDto>,
}

/// What the edit form needs: this event's times and, for repeating events, the series.
#[tauri::command]
pub async fn google_event_detail(app: AppHandle, st: State<'_, GoogleState>, calendar_id: String, event_id: String) -> Result<DetailDto, String> {
    let unexpected = || "unexpected response from Google".to_string();
    let e = fetch_event(&app, &st, &calendar_id, &event_id).await?;
    let times = times_of(&e).ok_or_else(unexpected)?;
    let series = match e["recurringEventId"].as_str() {
        Some(sid) => {
            let m = fetch_event(&app, &st, &calendar_id, sid).await?;
            Some(SeriesDto { id: sid.to_string(), times: times_of(&m).ok_or_else(unexpected)?, recurrence: rule_of(&m) })
        }
        None => None,
    };
    Ok(DetailDto { times, series })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewTimes {
    all_day: bool,
    /// `YYYY-MM-DD` (all-day) or an RFC 3339 instant (timed).
    start: String,
    end: String,
    /// The zones the event keeps (timed events).
    start_time_zone: String,
    end_time_zone: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateEventArgs {
    calendar_id: String,
    /// The event to change: an occurrence's id, or a series' id to change every occurrence.
    event_id: String,
    /// `None` leaves the title alone.
    title: Option<String>,
    /// `None` leaves start and end alone.
    times: Option<NewTimes>,
    /// When false the repeat rule is left alone.
    set_recurrence: bool,
    /// New rule, e.g. `RRULE:FREQ=WEEKLY`; empty/None with `set_recurrence` stops it repeating.
    recurrence: Option<String>,
    #[serde(flatten, default)]
    extra: Extras,
}

/// The PATCH body: only the fields being changed.
fn update_body(args: &UpdateEventArgs) -> Value {
    let mut body = json!({});
    if let Some(title) = &args.title {
        body["summary"] = json!(title);
    }
    if let Some(t) = &args.times {
        // the other of date / dateTime is nulled so an all-day event can become timed and back
        let side = |value: &str, zone: &str| {
            if t.all_day {
                json!({ "date": value, "dateTime": null, "timeZone": null })
            } else {
                json!({ "dateTime": value, "timeZone": zone, "date": null })
            }
        };
        body["start"] = side(&t.start, &t.start_time_zone);
        body["end"] = side(&t.end, &t.end_time_zone);
    }
    if args.set_recurrence {
        body["recurrence"] = match args.recurrence.as_deref().filter(|r| !r.is_empty()) {
            Some(r) => json!([r]),
            None => Value::Null,
        };
    }
    apply_extras(&mut body, &args.extra);
    body
}

#[tauri::command]
pub async fn google_update(app: AppHandle, st: State<'_, GoogleState>, args: UpdateEventArgs) -> Result<(), String> {
    let url = event_url(&args.calendar_id, &args.event_id)?;
    send(&app, &st, st.client.patch(url).json(&update_body(&args))).await?;
    Ok(())
}

/// Google refuses a POST without a Content-Length (error 411), and reqwest leaves it out when
/// there is no body.
fn move_request(client: &reqwest::Client, url: reqwest::Url, destination: &str) -> reqwest::RequestBuilder {
    client.post(url).query(&[("destination", destination)]).header(reqwest::header::CONTENT_LENGTH, 0)
}

/// Move an event (or a whole series, by its series id) to another calendar. Its id stays the same.
#[tauri::command]
pub async fn google_move(app: AppHandle, st: State<'_, GoogleState>, calendar_id: String, event_id: String, destination: String) -> Result<(), String> {
    let mut url = event_url(&calendar_id, &event_id)?;
    url.path_segments_mut().map_err(|_| "bad url".to_string())?.push("move");
    send(&app, &st, move_request(&st.client, url, &destination)).await?;
    Ok(())
}

/// Answer an invitation: "accepted", "declined" or "tentative". Google needs the whole guest list
/// back, so the event is read first and only your own answer is changed.
#[tauri::command]
pub async fn google_rsvp(app: AppHandle, st: State<'_, GoogleState>, calendar_id: String, event_id: String, response: String) -> Result<(), String> {
    if !matches!(response.as_str(), "accepted" | "declined" | "tentative") {
        return Err("unknown answer".into());
    }
    let e = fetch_event(&app, &st, &calendar_id, &event_id).await?;
    let mut attendees = e["attendees"].as_array().cloned().unwrap_or_default();
    let me = attendees.iter_mut().find(|a| a["self"] == true).ok_or("You are not a guest of this event")?;
    me["responseStatus"] = json!(response);
    let url = event_url(&calendar_id, &event_id)?;
    send(&app, &st, st.client.patch(url).json(&json!({ "attendees": attendees }))).await?;
    Ok(())
}

/// Search events (title, description, location, guests) in the given calendars, from a year ago
/// to two years ahead; at most 50 per calendar.
#[tauri::command]
pub async fn google_search(app: AppHandle, st: State<'_, GoogleState>, query: String, time_min: String, time_max: String, calendar_ids: Vec<String>) -> Result<Vec<EventDto>, String> {
    access_token(&app, &st).await?;
    let one = |id: String| {
        let (app, st, query, time_min, time_max) = (&app, &st, &query, &time_min, &time_max);
        async move {
            let q = [
                ("q", query.as_str()),
                ("timeMin", time_min.as_str()),
                ("timeMax", time_max.as_str()),
                ("singleEvents", "true"),
                ("orderBy", "startTime"),
                ("maxResults", "50"),
            ];
            let resp = send(app, st, st.client.get(events_url(&id)?).query(&q)).await?;
            let body = read_json(resp).await?;
            Ok::<_, String>(body["items"].as_array().map(|a| a.iter().filter_map(|e| map_event(e, &id)).collect::<Vec<_>>()).unwrap_or_default())
        }
    };
    let results = join_all(calendar_ids.into_iter().map(one)).await;
    let mut out = vec![];
    let mut first_err = None;
    for r in results {
        match r {
            Ok(mut v) => out.append(&mut v),
            Err(e) => first_err = first_err.or(Some(e)),
        }
    }
    match first_err {
        Some(e) if out.is_empty() => Err(e),
        _ => Ok(out),
    }
}

/// Delete an event, or a whole series when given the series id. Already gone (410) counts as done.
#[tauri::command]
pub async fn google_delete(app: AppHandle, st: State<'_, GoogleState>, calendar_id: String, event_id: String) -> Result<(), String> {
    match send(&app, &st, st.client.delete(event_url(&calendar_id, &event_id)?)).await {
        Ok(_) => Ok(()),
        Err(e) if e.status == Some(410) => Ok(()),
        Err(e) => Err(e.into()),
    }
}

// ---------------------------------------------------------------------------------------------
// Sign-in (OAuth 2.0 for installed apps: loopback redirect + PKCE)
// ---------------------------------------------------------------------------------------------

/// Is there a saved sign-in? (No network.)
#[tauri::command]
pub fn google_signed_in(app: AppHandle) -> bool {
    read_token(&app).is_ok()
}

fn random_string(n: usize) -> String {
    rand::thread_rng().sample_iter(&Alphanumeric).take(n).map(char::from).collect()
}

const DONE_PAGE: &str = "<!doctype html><meta charset=utf-8><title>calibre</title>\
<body style=\"font:16px system-ui;background:#11131a;color:#e8ebf3;display:grid;place-items:center;height:100vh;margin:0\">\
<div style=\"text-align:center\"><h2 style=\"margin:0 0 8px\">You're signed in</h2>\
<p style=\"color:#8b93a7;margin:0\">You can close this tab and go back to calibre.</p></div>";

const CANCELLED: &str = "Sign-in was cancelled";

/// Wait for Google's redirect on `listener`; returns the authorization code.
fn wait_for_code(listener: TcpListener, expected_state: &str, cancel: &AtomicBool) -> Result<String, String> {
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    let deadline = Instant::now() + Duration::from_secs(300);
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(CANCELLED.into());
        }
        if Instant::now() > deadline {
            return Err("Sign-in timed out - please try again".into());
        }
        let mut stream = match listener.accept() {
            Ok((s, _)) => s,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(100));
                continue;
            }
            Err(e) => return Err(e.to_string()),
        };
        stream.set_nonblocking(false).ok();
        stream.set_read_timeout(Some(Duration::from_secs(5))).ok();
        let mut buf = [0u8; 4096];
        let n = stream.read(&mut buf).unwrap_or(0);
        let req = String::from_utf8_lossy(&buf[..n]);
        let path = req.lines().next().and_then(|l| l.split_whitespace().nth(1)).unwrap_or("/");
        let url = match reqwest::Url::parse(&format!("http://127.0.0.1{path}")) {
            Ok(u) => u,
            Err(_) => continue,
        };
        let params: std::collections::HashMap<String, String> = url.query_pairs().map(|(k, v)| (k.into_owned(), v.into_owned())).collect();
        let respond = |stream: &mut std::net::TcpStream, body: &str| {
            let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{}", body.len(), body);
        };
        // browsers also poke /favicon.ico and open idle connections: ignore anything without a result.
        // A result without this sign-in's state didn't come from Google for this attempt (another
        // program, an old tab): it can neither finish nor cancel the sign-in, so keep waiting.
        let has_result = params.contains_key("error") || params.contains_key("code");
        if has_result && params.get("state").map(String::as_str) != Some(expected_state) {
            respond(&mut stream, "<!doctype html><body>This sign-in link is not the current one. Go back to calibre and try again.");
            continue;
        }
        if let Some(err) = params.get("error") {
            respond(&mut stream, "<!doctype html><meta charset=utf-8><body style=\"font:16px system-ui\">Sign-in was cancelled. You can close this tab.");
            return Err(if err == "access_denied" { CANCELLED.into() } else { format!("Google sign-in failed: {err}") });
        }
        if let Some(code) = params.get("code") {
            respond(&mut stream, DONE_PAGE);
            return Ok(code.clone());
        }
        respond(&mut stream, "<!doctype html><body>calibre is waiting for Google...");
    }
}

#[tauri::command]
pub async fn google_sign_in(app: AppHandle, st: State<'_, GoogleState>) -> Result<(), String> {
    let client = client_config(&app)?;

    let cancel = st.new_sign_in();

    // PKCE + CSRF state
    let verifier = random_string(64);
    let challenge = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    let state = random_string(24);

    let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| format!("Couldn't start the sign-in listener: {e}"))?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let redirect = format!("http://127.0.0.1:{port}");

    let auth_url = reqwest::Url::parse_with_params(
        "https://accounts.google.com/o/oauth2/v2/auth",
        &[
            ("client_id", client.client_id.as_str()),
            ("redirect_uri", redirect.as_str()),
            ("response_type", "code"),
            ("scope", "https://www.googleapis.com/auth/calendar"),
            ("code_challenge", challenge.as_str()),
            ("code_challenge_method", "S256"),
            ("state", state.as_str()),
            ("access_type", "offline"),
            ("prompt", "consent"),
        ],
    )
    .map_err(|e| e.to_string())?;

    app.opener()
        .open_url(auth_url.as_str(), None::<&str>)
        .map_err(|e| format!("Couldn't open your browser ({e}). Open this link yourself: {auth_url}"))?;

    let expected = state.clone();
    let waiting = cancel.clone();
    let code = tauri::async_runtime::spawn_blocking(move || wait_for_code(listener, &expected, &waiting))
        .await
        .map_err(|e| e.to_string())??;

    let resp = st
        .client
        .post("https://oauth2.googleapis.com/token")
        .form(&[
            ("code", code.as_str()),
            ("client_id", client.client_id.as_str()),
            ("client_secret", client.client_secret.as_str()),
            ("redirect_uri", redirect.as_str()),
            ("grant_type", "authorization_code"),
            ("code_verifier", verifier.as_str()),
        ])
        .send()
        .await
        .map_err(friendly)?;
    let ok = resp.status().is_success();
    let body: Value = resp.json().await.map_err(|e| e.to_string())?;
    if !ok {
        return Err(format!("Google sign-in failed: {}", body["error_description"].as_str().unwrap_or("token exchange failed")));
    }
    let refresh = body["refresh_token"].as_str().ok_or("Google didn't return a refresh token - please try again")?.to_string();
    let access = body["access_token"].as_str().ok_or("no access token in response")?.to_string();
    let ttl = body["expires_in"].as_u64().unwrap_or(3000).saturating_sub(60);

    if cancel.load(Ordering::Relaxed) {
        return Err(CANCELLED.into());
    }

    let tok = StoredToken {
        client_id: client.client_id.clone(),
        client_secret: client.client_secret.clone(),
        refresh_token: refresh,
        token_uri: default_token_uri(),
    };
    write_token(&app, &tok)?;
    remember_client(&app, &client);
    *st.access.lock().await = Some((access, Instant::now() + Duration::from_secs(ttl)));
    Ok(())
}

/// Give up on the sign-in that is waiting for the browser.
#[tauri::command]
pub fn google_sign_in_cancel(st: State<'_, GoogleState>) {
    st.cancel_sign_in();
}

#[tauri::command]
pub async fn google_sign_out(app: AppHandle, st: State<'_, GoogleState>) -> Result<(), String> {
    if let Ok(tok) = read_token(&app) {
        remember_client(&app, &ClientConfig { client_id: tok.client_id.clone(), client_secret: tok.client_secret.clone() });
        // best effort: tell Google to forget this grant
        let _ = st.client.post("https://oauth2.googleapis.com/revoke").form(&[("token", tok.refresh_token.as_str())]).send().await;
    }
    forget_token(&app)?;
    *st.access.lock().await = None;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpStream;

    /// Send one raw HTTP request to `port`, return the response text.
    fn request(port: u16, line: &str) -> String {
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        // one write: the listener reads once, and closing with bytes unread would reset the socket
        s.write_all(format!("{line}\r\nHost: x\r\n\r\n").as_bytes()).unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).unwrap();
        out
    }

    fn run(requests: Vec<&'static str>, state: &'static str) -> (Result<String, String>, Vec<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let waiter = std::thread::spawn(move || wait_for_code(listener, state, &AtomicBool::new(false)));
        let replies: Vec<String> = requests.into_iter().map(|r| request(port, r)).collect();
        (waiter.join().unwrap(), replies)
    }

    #[test]
    fn returns_the_code_and_ignores_favicon_requests() {
        let (res, replies) = run(vec!["GET /favicon.ico HTTP/1.1", "GET /?code=abc123&state=xyz HTTP/1.1"], "xyz");
        assert_eq!(res.unwrap(), "abc123");
        assert!(replies[1].contains("You're signed in"));
    }

    #[test]
    fn ignores_answers_with_a_mismatched_state() {
        let (res, _) = run(
            vec!["GET /?code=abc&state=evil HTTP/1.1", "GET /?error=access_denied&state=evil HTTP/1.1", "GET /?code=good&state=xyz HTTP/1.1"],
            "xyz",
        );
        assert_eq!(res.unwrap(), "good");
    }

    #[test]
    fn reports_a_cancelled_sign_in() {
        let (res, _) = run(vec!["GET /?error=access_denied&state=xyz HTTP/1.1"], "xyz");
        assert_eq!(res.unwrap_err(), "Sign-in was cancelled");
    }

    #[test]
    fn pkce_challenge_matches_the_rfc_example() {
        // RFC 7636 appendix B
        let c = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(Sha256::digest(b"dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"));
        assert_eq!(c, "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
    }

    #[test]
    fn stops_waiting_when_cancelled() {
        let st = GoogleState::new();
        let first = st.new_sign_in();
        let second = st.new_sign_in();
        assert!(first.load(Ordering::Relaxed), "a new sign-in cancels the earlier one");
        st.cancel_sign_in();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        assert_eq!(wait_for_code(listener, "x", &second).unwrap_err(), CANCELLED);
    }

    #[test]
    fn retries_rate_limits_always_and_server_errors_only_when_repeatable() {
        assert!(retry_delay(&Method::POST, 429, "", 0).is_some());
        assert!(retry_delay(&Method::POST, 403, "userRateLimitExceeded", 0).is_some());
        assert!(retry_delay(&Method::GET, 503, "", 0).is_some());
        assert!(retry_delay(&Method::POST, 503, "", 0).is_none());
        assert!(retry_delay(&Method::GET, 403, "forbidden", 0).is_none());
        assert!(retry_delay(&Method::GET, 404, "", 0).is_none());
        assert!(retry_delay(&Method::GET, 503, "", 3).is_none());
        assert!(retry_delay(&Method::GET, 503, "", 2) > retry_delay(&Method::GET, 503, "", 0));
    }

    fn event(id: &str) -> EventDto {
        map_event(&json!({ "id": id, "start": { "date": "2026-01-01" }, "end": { "date": "2026-01-02" } }), "c").unwrap()
    }

    #[test]
    fn one_failing_calendar_is_reported_not_dropped_silently() {
        let ids = ["a".to_string(), "b".to_string()];
        let out = collect_events(&ids, vec![Ok(vec![event("1")]), Err("boom".into())]).unwrap();
        assert_eq!(out.events.len(), 1);
        assert_eq!(out.failed.len(), 1);
        assert_eq!(out.failed[0].calendar_id, "b");
    }

    #[test]
    fn it_is_an_error_when_every_calendar_fails() {
        let ids = ["a".to_string()];
        assert_eq!(collect_events(&ids, vec![Err("boom".into())]).err().unwrap(), "boom");
        assert!(collect_events(&[], vec![]).is_ok());
    }

    fn update(title: Option<&str>, times: Option<NewTimes>, set_recurrence: bool) -> Value {
        update_body(&UpdateEventArgs {
            calendar_id: "c".into(),
            event_id: "e".into(),
            title: title.map(str::to_string),
            times,
            set_recurrence,
            recurrence: None,
            extra: Extras::default(),
        })
    }

    #[test]
    fn a_title_edit_sends_only_the_title() {
        assert_eq!(update(Some("New"), None, false), json!({ "summary": "New" }));
    }

    #[test]
    fn new_times_keep_their_zones_and_clear_the_other_kind() {
        let t = NewTimes {
            all_day: false,
            start: "2026-01-01T09:00:00Z".into(),
            end: "2026-01-01T10:00:00Z".into(),
            start_time_zone: "Europe/London".into(),
            end_time_zone: "Asia/Tehran".into(),
        };
        let body = update(None, Some(t), true);
        assert_eq!(body["start"], json!({ "dateTime": "2026-01-01T09:00:00Z", "timeZone": "Europe/London", "date": null }));
        assert_eq!(body["end"]["timeZone"], "Asia/Tehran");
        assert!(body.get("summary").is_none());
        assert!(body["recurrence"].is_null() && body.get("recurrence").is_some());
    }

    #[test]
    fn reads_details_reminders_and_your_answer() {
        let e = map_event(
            &json!({
                "id": "x", "summary": "Sync", "location": "Room 4", "description": "  ",
                "start": { "dateTime": "2026-01-01T09:00:00Z" }, "end": { "dateTime": "2026-01-01T10:00:00Z" },
                "conferenceData": { "entryPoints": [{ "entryPointType": "phone", "uri": "tel:1" }, { "entryPointType": "video", "uri": "https://meet.example/abc" }] },
                "colorId": "5", "transparency": "transparent",
                "reminders": { "useDefault": false, "overrides": [{ "method": "email", "minutes": 60 }, { "method": "popup", "minutes": 10 }] },
                "organizer": { "email": "boss@x" },
                "attendees": [{ "email": "boss@x", "organizer": true, "responseStatus": "accepted" }, { "email": "me@x", "self": true }, { "email": "room@x", "resource": true }],
            }),
            "c",
        )
        .unwrap();
        assert_eq!(e.location.as_deref(), Some("Room 4"));
        assert!(e.description.is_none(), "blank text is no description");
        assert_eq!(e.meet_url.as_deref(), Some("https://meet.example/abc"));
        assert_eq!(e.reminders, Some(vec![10]));
        assert!(e.transparent && e.color_id.as_deref() == Some("5"));
        assert_eq!(e.attendees.len(), 2, "rooms are not guests");
        assert_eq!(e.my_response.as_deref(), Some("needsAction"));
        assert!(!e.organizer_self);
    }

    #[test]
    fn extras_set_and_clear_fields() {
        let mut body = json!({});
        apply_extras(&mut body, &Extras { color_id: Some(String::new()), reminders: Some(vec![0, 30]), transparent: Some(false), ..Default::default() });
        assert!(body["colorId"].is_null() && body.get("colorId").is_some());
        assert_eq!(body["reminders"]["overrides"][1]["minutes"], 30);
        assert_eq!(body["transparency"], "opaque");
        assert!(body.get("location").is_none());
        let mut body = json!({});
        apply_extras(&mut body, &Extras { use_default_reminders: Some(true), reminders: Some(vec![5]), ..Default::default() });
        assert_eq!(body["reminders"], json!({ "useDefault": true }));
    }

    #[test]
    fn detail_reports_the_time_zones() {
        let t = times_of(&json!({
            "start": { "dateTime": "2026-01-01T09:00:00Z", "timeZone": "Europe/London" },
            "end": { "dateTime": "2026-01-01T10:00:00Z" },
        }))
        .unwrap();
        assert_eq!(serde_json::to_value(&t).unwrap()["startTimeZone"], "Europe/London");
        assert!(t.end_time_zone.is_none() && !t.all_day);
    }

    #[test]
    fn a_move_says_its_body_is_empty() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = reqwest::Url::parse(&format!("http://{}/move", listener.local_addr().unwrap())).unwrap();
        let server = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let mut got = vec![];
            let mut buf = [0u8; 1024];
            while !got.ends_with(b"\r\n\r\n") {
                let n = s.read(&mut buf).unwrap();
                assert!(n > 0, "connection closed early");
                got.extend_from_slice(&buf[..n]);
            }
            s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
            String::from_utf8(got).unwrap().to_lowercase()
        });
        let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
        rt.block_on(move_request(&reqwest::Client::new(), url, "work@x").send()).unwrap();
        let sent = server.join().unwrap();
        assert!(sent.starts_with("post /move?destination=work%40x "), "{sent}");
        assert_eq!(sent.matches("content-length: 0\r\n").count(), 1, "{sent}");
    }
}
