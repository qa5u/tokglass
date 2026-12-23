//! Persisted user settings. Stored next to the database so a portable copy of the
//! folder keeps everything.

use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Settings {
    pub start_with_windows: bool,
    pub close_to_tray: bool,
    pub auto_scan_minutes: u32,
    /// Check GitHub for a newer release, and download it in the background.
    pub auto_update: bool,
    pub accent: String,
    pub glass: bool,
    pub reduce_motion: bool,
    pub show_seconds: bool,
    pub export_dir: String,
    /// Window background: "none", "color", "image" or "video".
    pub bg_kind: String,
    pub bg_color: String,
    pub bg_dim: f64,
    /// File name inside the data folder, e.g. "background.png".
    pub bg_file: String,
    /// Changes on every upload so the webview drops its cached copy.
    pub bg_rev: i64,
    /// Floating widgets that should be on screen. Restored on every launch.
    pub widgets: Vec<String>,
    /// Last dragged position of each widget, in screen coordinates.
    pub widget_pos: std::collections::BTreeMap<String, (i32, i32)>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            start_with_windows: false,
            close_to_tray: true,
            auto_scan_minutes: 3,
            auto_update: true,
            accent: "violet".into(),
            glass: true,
            reduce_motion: false,
            show_seconds: false,
            export_dir: String::new(),
            bg_kind: "none".into(),
            bg_color: "#0a0a0e".into(),
            bg_dim: 0.30,
            bg_file: String::new(),
            bg_rev: 0,
            widgets: Vec::new(),
            widget_pos: std::collections::BTreeMap::new(),
        }
    }
}

impl Settings {
    pub fn load(path: &Path) -> Self {
        let Ok(text) = std::fs::read_to_string(path) else { return Self::default() };
        serde_json::from_str(&text).unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(path, text).map_err(|e| e.to_string())
    }

    /// Per-user Run key: no admin prompt, easily removed.
    pub fn apply_autostart(&self) -> Result<(), String> {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let exe = exe.to_string_lossy().to_string();
        let key = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
        if self.start_with_windows {
            run_cmd("reg", &["add", key, "/v", "TokGlass", "/t", "REG_SZ", "/d", &exe, "/f"])
        } else {
            run_cmd("reg", &["delete", key, "/v", "TokGlass", "/f"])
        }
    }
}

fn run_cmd(cmd: &str, args: &[&str]) -> Result<(), String> {
    let out = std::process::Command::new(cmd)
        .args(args)
        .creation_flags_hidden()
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(())
    } else {
        // Deleting a value that does not exist is not an error we care about.
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

trait Hidden {
    fn creation_flags_hidden(&mut self) -> &mut Self;
}

#[cfg(windows)]
impl Hidden for std::process::Command {
    fn creation_flags_hidden(&mut self) -> &mut Self {
        use std::os::windows::process::CommandExt;
        self.creation_flags(0x0800_0000)
    }
}

#[cfg(not(windows))]
impl Hidden for std::process::Command {
    fn creation_flags_hidden(&mut self) -> &mut Self {
        self
    }
}
