//! Floating widgets: one small always-on-top window per widget, remembered
//! across launches. The window itself is just the loopback page `/widget?id=…`,
//! so a widget costs one webview and nothing else.

use crate::api::App;
use std::sync::Arc;
use tauri::{Manager, WebviewUrl, WebviewWindowBuilder};

/// Every widget kind, with the size its card wants. Keep these in sync with
/// `ui/widget.js`.
pub const KINDS: &[(&str, f64, f64)] = &[
    ("today", 252.0, 132.0),
    ("month", 252.0, 132.0),
    ("rank", 252.0, 168.0),
    ("trend", 336.0, 168.0),
    ("models", 292.0, 196.0),
    ("calendar", 308.0, 216.0),
];

pub fn size(id: &str) -> Option<(f64, f64)> {
    KINDS.iter().find(|(kind, _, _)| *kind == id).map(|(_, w, h)| (*w, *h))
}

fn label(id: &str) -> String {
    format!("w-{id}")
}

/// Where a widget lands the first time it is opened: stacked down the right side
/// of the primary monitor, away from the main window.
fn default_position(id: &str) -> (i32, i32) {
    let index = KINDS.iter().position(|(kind, _, _)| *kind == id).unwrap_or(0) as i32;
    (1120, 120 + index * 108)
}

pub fn is_open(app: &Arc<App>, id: &str) -> bool {
    let Some(handle) = app.handle() else { return false };
    handle.get_webview_window(&label(id)).is_some()
}

/// Open (or focus) one widget window. Position comes from settings, falling back
/// to a tidy default so a fresh widget is never off screen.
pub fn open(app: &Arc<App>, id: &str) -> Result<(), String> {
    let Some((width, height)) = size(id) else {
        return Err(format!("unknown widget '{id}'"));
    };
    let Some(handle) = app.handle() else {
        return Err("the window system is not ready yet".into());
    };
    let name = label(id);

    if let Some(window) = handle.get_webview_window(&name) {
        let _ = window.show();
        let _ = window.set_focus();
        return Ok(());
    }

    let base = crate::instance::read_url()
        .ok_or_else(|| "the local server has no address yet".to_string())?;
    let url = format!("{base}widget?id={id}");
    let url = url
        .parse()
        .map_err(|e| format!("widget url could not be parsed: {e}"))?;

    let position = app
        .settings
        .read()
        .ok()
        .and_then(|s| s.widget_pos.get(id).copied())
        .unwrap_or_else(|| default_position(id));

    let window = WebviewWindowBuilder::new(&handle, &name, WebviewUrl::External(url))
        .title(format!("TokGlass · {id}"))
        .inner_size(width, height)
        .position(position.0 as f64, position.1 as f64)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .resizable(false)
        .maximizable(false)
        .minimizable(false)
        .focused(false)
        .visible(false)
        .on_page_load(|window, _| {
            let _ = window.show();
        })
        .build()
        .map_err(|e| format!("widget window could not open: {e}"))?;

    let _ = window.set_always_on_top(true);
    Ok(())
}

pub fn close(app: &Arc<App>, id: &str) -> Result<(), String> {
    let Some(handle) = app.handle() else { return Ok(()) };
    if let Some(window) = handle.get_webview_window(&label(id)) {
        window.close().map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Start a native drag from the widget's own card, so the whole card acts as a
/// titlebar.
pub fn drag(app: &Arc<App>, id: &str) -> Result<(), String> {
    let Some(handle) = app.handle() else { return Ok(()) };
    if let Some(window) = handle.get_webview_window(&label(id)) {
        window.start_dragging().map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Reopen every widget the user had enabled last time.
pub fn restore(app: &Arc<App>) {
    let wanted = app
        .settings
        .read()
        .map(|s| s.widgets.clone())
        .unwrap_or_default();
    for id in wanted {
        if size(&id).is_some() {
            let _ = open(app, &id);
        }
    }
}

/// Called for every window move: remember where a widget was left so the next
/// launch puts it back there.
pub fn remember_position(app: &Arc<App>, window_label: &str, x: i32, y: i32) {
    let Some(id) = window_label.strip_prefix("w-") else { return };
    if size(id).is_none() {
        return;
    }
    let mut next = match app.settings.read() {
        Ok(guard) => guard.clone(),
        Err(_) => return,
    };
    if next.widget_pos.get(id) == Some(&(x, y)) {
        return;
    }
    next.widget_pos.insert(id.to_string(), (x, y));
    if let Err(e) = next.save(&crate::paths::settings_file()) {
        let _ = e;
        return;
    }
    if let Ok(mut guard) = app.settings.write() {
        *guard = next;
    }
}

/// Turn a widget on or off, and keep the remembered list in step.
pub fn set_enabled(app: &Arc<App>, id: &str, enabled: bool) -> Result<(), String> {
    if size(id).is_none() {
        return Err(format!("unknown widget '{id}'"));
    }
    if enabled {
        open(app, id)?;
    } else {
        close(app, id)?;
    }
    let mut next = match app.settings.read() {
        Ok(guard) => guard.clone(),
        Err(_) => return Ok(()),
    };
    next.widgets.retain(|kind| kind != id);
    if enabled {
        next.widgets.push(id.to_string());
    }
    if let Err(e) = next.save(&crate::paths::settings_file()) {
        return Err(e);
    }
    if let Ok(mut guard) = app.settings.write() {
        *guard = next;
    }
    Ok(())
}
