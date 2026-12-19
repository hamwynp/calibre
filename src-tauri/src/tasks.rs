//! Taskwarrior integration (optional): lists pending tasks via `task export`. Finished tasks are
//! never read: they just disappear from the calendar.

use std::process::{Command, Stdio};

/// Where to look for `task`. Apps started from the macOS Dock or Finder get a minimal PATH that
/// leaves out Homebrew and MacPorts, so their usual places are tried after the PATH.
const CANDIDATES: &[&str] = &["task", "/opt/homebrew/bin/task", "/usr/local/bin/task", "/opt/local/bin/task"];

fn export(program: &str) -> Option<String> {
    let mut cmd = Command::new(program);
    cmd.args(["rc.confirmation=off", "rc.hooks=off", "status:pending", "export"])
        // never wait on a question (a first run asks whether to create ~/.taskrc)
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW); // no console window flashing up
    }
    let out = cmd.output().ok()?;
    (out.status.success() && !out.stdout.is_empty()).then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

#[tauri::command]
pub async fn tasks_pending() -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(|| {
        // Taskwarrior not installed / no tasks: just show none
        CANDIDATES.iter().find_map(|p| export(p)).unwrap_or_else(|| "[]".to_string())
    })
    .await
    .map_err(|e| e.to_string())
}
