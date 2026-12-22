//! All on-disk locations, kept identical to the original tracker so existing
//! history and export folders are reused.

use std::path::PathBuf;

pub fn home() -> PathBuf {
    PathBuf::from(std::env::var("USERPROFILE").unwrap_or_else(|_| ".".into()))
}

pub fn local_app_data() -> PathBuf {
    PathBuf::from(std::env::var("LOCALAPPDATA").unwrap_or_else(|_| ".".into()))
}

pub fn app_data() -> PathBuf {
    let dir = local_app_data().join("TokGlass");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

pub fn cache_db() -> PathBuf {
    app_data().join("cache.db")
}

pub fn settings_file() -> PathBuf {
    app_data().join("settings.json")
}

pub fn pricing_file() -> PathBuf {
    app_data().join("pricing.json")
}

pub fn export_dir() -> PathBuf {
    let dir = home().join("Pictures").join("TokGlass");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

/// `~`, `%USERPROFILE%`, `%APPDATA%`, `%LOCALAPPDATA%`.
pub fn expand(raw: &str) -> String {
    if raw.trim().is_empty() {
        return String::new();
    }
    let appdata = std::env::var("APPDATA").unwrap_or_default();
    let mut p = raw
        .replace("%USERPROFILE%", &home().to_string_lossy())
        .replace("%LOCALAPPDATA%", &local_app_data().to_string_lossy())
        .replace("%APPDATA%", &appdata);
    if (p.starts_with("~/") || p.starts_with("~\\")) && p.len() > 2 {
        p = home().join(&p[2..]).to_string_lossy().to_string();
    }
    p
}
