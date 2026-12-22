//! Update checks against the project's GitHub releases.
//!
//! The app never phones home with usage data. This is a single unauthenticated
//! GET for the latest public release, every six hours, and only when the user
//! leaves "Check for updates" on. Downloads come from the same repository and
//! are never executed silently: the app asks before opening the installer.

use crate::api::{App, WindowAction};
use serde_json::Value;
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

pub const REPO: &str = "qa5u/tokglass";
const API_URL: &str = "https://api.github.com/repos/qa5u/tokglass/releases/latest";
const USER_AGENT: &str = "TokGlass-updater";

#[derive(Default, Clone, Debug)]
pub struct State {
    pub checking: bool,
    pub checked_at: i64,
    pub error: String,
    pub available: bool,
    pub version: String,
    pub url: String,
    pub notes: String,
    pub downloaded: String,
    pub download_error: String,
}

pub fn json(state: &std::sync::Mutex<State>) -> Value {
    let state = state.lock().map(|s| s.clone()).unwrap_or_default();
    serde_json::json!({
        "checking": state.checking,
        "checked_at": state.checked_at,
        "error": state.error,
        "available": state.available,
        "version": state.version,
        "notes": state.notes,
        "downloaded": !state.downloaded.is_empty() && PathBuf::from(&state.downloaded).is_file(),
        "download_error": state.download_error,
    })
}

#[derive(Clone, Debug)]
struct Release {
    version: String,
    url: String,
    notes: String,
}

fn curl(args: &[String]) -> Result<Vec<u8>, String> {
    let mut command = Command::new("curl.exe");
    command.args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    let out = command
        .output()
        .map_err(|e| format!("curl.exe could not start: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(if err.is_empty() {
            format!("update request failed ({})", out.status)
        } else {
            err
        });
    }
    Ok(out.stdout)
}

fn get(url: &str) -> Result<Vec<u8>, String> {
    curl(&[
        "--silent".into(),
        "--show-error".into(),
        "--location".into(),
        "--max-time".into(),
        "15".into(),
        "--header".into(),
        format!("User-Agent: {USER_AGENT}"),
        "--header".into(),
        "Accept: application/vnd.github+json".into(),
        url.into(),
    ])
}

fn parse_version(text: &str) -> Option<(u64, u64, u64)> {
    let clean = text.trim().trim_start_matches(['v', 'V']);
    let core = clean.split(['-', '+']).next().unwrap_or("");
    let mut parts = core.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    let patch = parts.next().unwrap_or("0").parse().ok()?;
    Some((major, minor, patch))
}

fn is_newer(remote: &str, current: &str) -> bool {
    match (parse_version(remote), parse_version(current)) {
        (Some(r), Some(c)) => r > c,
        _ => false,
    }
}

fn parse_release(value: &Value) -> Option<Release> {
    let tag = value.get("tag_name")?.as_str()?;
    let version = parse_version(tag)?;
    let assets = value.get("assets")?.as_array()?;
    let mut fallback: Option<&str> = None;
    let mut install: Option<&str> = None;
    for asset in assets {
        let name = asset
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if !name.ends_with(".exe") {
            continue;
        }
        let url = asset.get("browser_download_url").and_then(|v| v.as_str())?;
        if fallback.is_none() {
            fallback = Some(url);
        }
        if name.contains("setup") {
            install = Some(url);
        }
    }
    let url = install.or(fallback)?.to_string();
    let prefix = format!("https://github.com/{REPO}/releases/download/");
    if !url.starts_with(&prefix) {
        return None;
    }
    let notes = value
        .get("body")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .chars()
        .take(4000)
        .collect::<String>();
    Some(Release {
        version: format!("{}.{}.{}", version.0, version.1, version.2),
        url,
        notes,
    })
}

fn download_path(version: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "TokGlass-{}-setup.exe",
        version
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() || c == '.' { c } else { '_' })
            .collect::<String>()
    ))
}

fn download(version: &str, url: &str) -> Result<PathBuf, String> {
    let dest = download_path(version);
    let args = [
        "--silent".into(),
        "--show-error".into(),
        "--location".into(),
        "--fail".into(),
        "--max-time".into(),
        "600".into(),
        "--header".into(),
        format!("User-Agent: {USER_AGENT}"),
        "--output".into(),
        dest.to_string_lossy().to_string(),
        url.into(),
    ];
    curl(&args)?;
    let bytes = std::fs::read(&dest).map_err(|e| e.to_string())?;
    if bytes.len() < 1_000_000 || bytes.first() != Some(&b'M') || bytes.get(1) != Some(&b'Z') {
        let _ = std::fs::remove_file(&dest);
        return Err("The downloaded file is not a Windows installer.".into());
    }
    Ok(dest)
}

/// One check + download. Safe to call from a background thread.
pub fn refresh(app: &App) {
    {
        let Ok(mut state) = app.update.lock() else { return };
        if state.checking {
            return;
        }
        state.checking = true;
        state.error.clear();
        state.download_error.clear();
    }

    let mut next = State::default();
    match get(API_URL)
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).map_err(|e| e.to_string()))
        .ok()
        .and_then(|value| parse_release(&value))
    {
        Some(release) => {
            next.checked_at = crate::time::now_ms();
            if is_newer(&release.version, crate::api::VERSION) {
                next.available = true;
                next.version = release.version.clone();
                next.url = release.url.clone();
                next.notes = release.notes.clone();
                match download(&release.version, &release.url) {
                    Ok(path) => next.downloaded = path.to_string_lossy().to_string(),
                    Err(error) => next.download_error = error,
                }
            }
        }
        None => {
            next.error = "Could not read the latest release on GitHub.".into();
        }
    }

    if let Ok(mut state) = app.update.lock() {
        next.checking = false;
        *state = next;
    }
}

/// The wait-and-open script handed to cmd.exe. Kept deliberately dull: the
/// installer path is the only quoted thing, so there is nothing for cmd to
/// re-interpret.
fn launcher_script(path: &std::path::Path) -> String {
    format!(
        "@echo off\r\ntimeout /t 2 /nobreak >nul\r\nstart \"\" \"{}\"\r\n",
        path.display()
    )
}

/// Launch the downloaded installer and quit so it can replace the running exe.
pub fn install(app: &App) -> Result<(), String> {
    let path = {
        let Ok(state) = app.update.lock() else {
            return Err("Update state is unavailable.".into());
        };
        if state.downloaded.is_empty() {
            return Err("The update has not been downloaded yet.".into());
        }
        PathBuf::from(&state.downloaded)
    };
    if !path.is_file() {
        return Err("The downloaded installer is missing.".into());
    }

    // cmd.exe mangles a quoted compound command: "timeout ... & start "" "C:\..."
    // arrives with its quotes collapsed and Windows goes looking for "\\". Write
    // the wait-and-open step to a small script and run that instead, so the only
    // thing cmd ever sees is a plain path.
    let script = std::env::temp_dir().join("TokGlass-update.cmd");
    let body = launcher_script(&path);
    if let Err(e) = std::fs::write(&script, body) {
        return Err(format!("Could not write the update launcher: {e}"));
    }

    let mut cmd = Command::new("cmd.exe");
    cmd.arg("/C").arg(&script);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd.spawn().map_err(|e| e.to_string())?;
    app.window_action(WindowAction::Quit);
    std::thread::sleep(Duration::from_millis(250));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_semantically() {        assert!(is_newer("v2.1.0", "2.0.0"));
        assert!(is_newer("2.10.0", "2.9.9"));
        assert!(!is_newer("2.0.0", "2.0.0"));
        assert!(!is_newer("2.0.0", "2.1.0"));
        assert!(!is_newer("nonsense", "2.0.0"));
    }

    #[test]
    fn launcher_script_quotes_only_the_path() {
        let script = launcher_script(std::path::Path::new(
            r"C:\Users\hi\AppData\Local\Temp\TokGlass-2.1.5-setup.exe",
        ));
        assert!(script.contains(r#"start "" "C:\Users\hi\AppData\Local\Temp\TokGlass-2.1.5-setup.exe""#));
        // Two pairs of quotes: the empty window title and the path. Any more and
        // cmd starts folding them together again.
        assert_eq!(script.matches('"').count(), 4);
    }

    #[test]
    fn release_picker_prefers_the_setup_exe() {
        let value: Value = serde_json::from_str(
            r#"{
              "tag_name": "v2.1.0",
              "body": "Calendar and updates.",
              "assets": [
                {"name": "notes.txt", "browser_download_url": "https://example.com/notes.txt"},
                {"name": "TokGlass_2.1.0_x64-setup.exe", "browser_download_url": "https://github.com/qa5u/tokglass/releases/download/v2.1.0/TokGlass_2.1.0_x64-setup.exe"}
              ]
            }"#,
        )
        .unwrap();
        let release = parse_release(&value).expect("release");
        assert_eq!(release.version, "2.1.0");
        assert!(release.url.ends_with("TokGlass_2.1.0_x64-setup.exe"));
    }

    #[test]
    fn foreign_download_hosts_are_rejected() {
        let value: Value = serde_json::from_str(
            r#"{
              "tag_name": "v9.9.9",
              "assets": [
                {"name": "TokGlass_x64-setup.exe", "browser_download_url": "https://evil.example/TokGlass_x64-setup.exe"}
              ]
            }"#,
        )
        .unwrap();
        assert!(parse_release(&value).is_none());
    }
}
