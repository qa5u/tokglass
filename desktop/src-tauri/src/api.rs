//! The application state and every HTTP route it serves.

use crate::agents;
use crate::http::{Request, Response};
use crate::model::{Query, Totals};
use crate::paths;
use crate::pricing::Pricing;
use crate::scan;
use crate::settings::Settings;
use crate::store::{AgentState, Store};
use crate::time;
use serde_json::{json, Value};
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Mutex, RwLock};

#[derive(Clone, Copy, Debug)]
pub enum WindowAction {
    Minimize,
    ToggleMaximize,
    Close,
    Drag,
    Quit,
    Show,
    Hide,
}

pub struct ExportState {
    pub dir: Option<PathBuf>,
    pub frames: i64,
}

pub struct App {
    pub store: Store,
    pub pricing: RwLock<Pricing>,
    pub settings: RwLock<Settings>,
    pub ui_dir: PathBuf,
    pub legacy_html: &'static str,
    pub started: std::time::Instant,
    pub scanning: AtomicBool,
    pub last_scan_ms: AtomicI64,
    pub last_scan_at: AtomicI64,
    pub last_error: Mutex<String>,
    pub export: Mutex<ExportState>,
    pub window: Mutex<Option<Box<dyn Fn(WindowAction) + Send + Sync>>>,
    pub me: Mutex<std::sync::Weak<App>>,
    /// Set once Tauri has created the window system, so widgets can open windows.
    pub handle: Mutex<Option<tauri::AppHandle>>,
    pub update: Mutex<crate::update::State>,
}

pub const VERSION: &str = "2.2.1";

impl App {
    pub fn new(store: Store, pricing: Pricing, settings: Settings) -> Self {
        let ui_dir = resolve_ui_dir();
        // A fresh launch has no in-memory scan yet, but the last scan from a
        // previous run is persisted. Showing that is honest; showing 0 ms is not.
        let previous = store.last_scans(1).into_iter().next();
        let previous_ms = previous.as_ref().map(|row| row.1).unwrap_or(0);
        let previous_at = previous
            .as_ref()
            .map(|row| row.0)
            .filter(|at| *at > 0)
            .or_else(|| {
                store
                    .meta_get("last_scan")
                    .and_then(|v| v.parse::<i64>().ok())
                    .map(|secs| secs * 1000)
            })
            .unwrap_or(0);
        Self {
            store,
            pricing: RwLock::new(pricing),
            settings: RwLock::new(settings),
            ui_dir,
            legacy_html: include_str!("../../../src/TokGlass/Card/tokglass.html"),
            started: std::time::Instant::now(),
            scanning: AtomicBool::new(false),
            last_scan_ms: AtomicI64::new(previous_ms),
            last_scan_at: AtomicI64::new(previous_at),
            last_error: Mutex::new(String::new()),
            export: Mutex::new(ExportState { dir: None, frames: 0 }),
            window: Mutex::new(None),
            me: Mutex::new(std::sync::Weak::new()),
            handle: Mutex::new(None),
            update: Mutex::new(crate::update::State::default()),
        }
    }

    /// Kick a GitHub release check onto its own thread. Curl can take a while,
    /// so no route ever waits on the network.
    pub fn start_update_check(&self) {
        if self.update.lock().map(|s| s.checking).unwrap_or(true) {
            return;
        }
        let Some(app) = self.me.lock().ok().and_then(|slot| slot.upgrade()) else {
            return;
        };
        std::thread::Builder::new()
            .name("tokglass-update".into())
            .spawn(move || crate::update::refresh(&app))
            .ok();
    }

    /// Launch the downloaded installer, then quit so it can replace this exe.
    pub fn install_update(&self) -> Result<(), String> {
        crate::update::install(self)
    }

    /// Hand the app its own weak handle so a scan thread can outlive the caller.
    pub fn bind(self: &std::sync::Arc<Self>) {
        if let Ok(mut slot) = self.me.lock() {
            *slot = std::sync::Arc::downgrade(self);
        }
    }

    /// The window system handle, available once Tauri has started.
    pub fn handle(&self) -> Option<tauri::AppHandle> {
        self.handle.lock().ok().and_then(|slot| slot.clone())
    }

    pub fn set_handle(&self, handle: tauri::AppHandle) {
        if let Ok(mut slot) = self.handle.lock() {
            *slot = Some(handle);
        }
    }

    pub fn window_action(&self, action: WindowAction) {
        if let Ok(guard) = self.window.lock() {
            if let Some(f) = guard.as_ref() {
                f(action);
            }
        }
    }

    pub fn start_scan(&self, force: bool) {
        if self.scanning.swap(true, Ordering::SeqCst) {
            return;
        }
        let app = match self.me.lock().ok().and_then(|slot| slot.upgrade()) {
            Some(app) => app,
            None => {
                self.scanning.store(false, Ordering::SeqCst);
                return;
            }
        };
        std::thread::Builder::new()
            .name("tokglass-scan".into())
            .spawn(move || {
                let pricing = app.pricing.read().map(|p| p.clone()).unwrap_or_else(|_| Pricing::new());
                let report = scan::scan_all(&app.store, &pricing, force);
                app.finish_scan(report.ms, &report.sources);
            })
            .ok();
    }

    /// Import one agent only, for the per-card rescan button.
    pub fn start_agent_scan(&self, id: &str, force: bool) {
        let Some(agent) = agents::get(id) else { return };
        if self.scanning.swap(true, Ordering::SeqCst) {
            return;
        }
        let app = match self.me.lock().ok().and_then(|slot| slot.upgrade()) {
            Some(app) => app,
            None => {
                self.scanning.store(false, Ordering::SeqCst);
                return;
            }
        };
        std::thread::Builder::new()
            .name("tokglass-scan-one".into())
            .spawn(move || {
                let started = std::time::Instant::now();
                let pricing = app.pricing.read().map(|p| p.clone()).unwrap_or_else(|_| Pricing::new());
                let result = scan::scan_agent(&app.store, &pricing, agent, force);
                app.finish_scan(started.elapsed().as_millis() as i64, std::slice::from_ref(&result));
            })
            .ok();
    }

    fn finish_scan(&self, ms: i64, sources: &[scan::SourceResult]) {
        self.last_scan_ms.store(ms, Ordering::SeqCst);
        self.last_scan_at.store(time::now_ms(), Ordering::SeqCst);
        if let Ok(mut err) = self.last_error.lock() {
            *err = sources
                .iter()
                .find(|s| !s.error.is_empty())
                .map(|s| format!("{}: {}", s.name, s.error))
                .unwrap_or_default();
        }
        self.scanning.store(false, Ordering::SeqCst);
    }
}

impl Pricing {
    // reserved for future pricing sources
}

/// The dashboard ships inside the binary: six files, no bundler, no runtime
/// asset lookup needed. Disk copies still win when present (development).
const EMBEDDED_UI: &[(&str, &str)] = &[
    ("index.html", include_str!("../../ui/index.html")),
    ("style.css", include_str!("../../ui/style.css")),
    ("app.js", include_str!("../../ui/app.js")),
    ("backdrop.js", include_str!("../../ui/backdrop.js")),
    ("charts.js", include_str!("../../ui/charts.js")),
    ("icons.js", include_str!("../../ui/icons.js")),
    ("widget.html", include_str!("../../ui/widget.html")),
    ("widget.css", include_str!("../../ui/widget.css")),
    ("widget.js", include_str!("../../ui/widget.js")),
    ("rankup.html", include_str!("../../ui/rankup.html")),
];

/// Binary UI assets: the app mark in the titlebar.
const EMBEDDED_ASSETS: &[(&str, &[u8])] = &[("logo.png", include_bytes!("../../ui/logo.png"))];

fn resolve_ui_dir() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let candidate = dir.join("ui");
            if candidate.join("index.html").exists() {
                return candidate;
            }
        }
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("ui")
}

// ---------------------------------------------------------------- range logic

pub struct Range {
    pub from: String,
    pub to: String,
    pub label: String,
}

pub fn resolve_range(app: &App, req: &Request) -> Range {
    let today = time::today();
    let preset = req.q("range");
    let pair = |from: String, to: String, label: &str| Range { from, to, label: label.to_string() };

    match preset.as_str() {
        "today" => pair(today.clone(), today.clone(), "Today"),
        "yesterday" => {
            let y = time::add_days(&today, -1);
            pair(y.clone(), y, "Yesterday")
        }
        "7d" => pair(time::add_days(&today, -6), today, "Last 7 days"),
        "90d" => pair(time::add_days(&today, -89), today, "Last 90 days"),
        "week" => pair(time::week_start(&today), today, "This week"),
        "month" => pair(time::month_start(&today), today, "This month"),
        "year" => pair(time::year_start(&today), today, "This year"),
        "all" => {
            let (first, last) = app.store.range();
            pair(
                first.unwrap_or_else(|| "2000-01-01".into()),
                last.unwrap_or_else(|| today.clone()),
                "All time",
            )
        }
        "custom" => {
            let from = req.q("from");
            let to = req.q("to");
            if from.is_empty() || to.is_empty() {
                pair(time::add_days(&today, -29), today, "Custom")
            } else {
                let label = format!("{from} to {to}");
                Range { from, to, label }
            }
        }
        _ => pair(time::add_days(&today, -29), today, "Last 30 days"),
    }
}
pub fn query_from(req: &Request, range: &Range) -> Query {
    Query {
        from: range.from.clone(),
        to: range.to.clone(),
        source: req.q("agent"),
        provider: req.q("provider"),
        model: req.q("model"),
        project: req.q("project"),
        session: req.q("session"),
    }
}

// ------------------------------------------------------------------- routing

pub fn route(app: &App, req: &Request) -> Response {
    let path = req.path.as_str();

    // ---- legacy card pages: byte identical, served from the same origin so the
    // page's own relative /api calls keep working untouched.
    if path == "/legacy/card" || path == "/legacy/card/" {
        return Response::html(app.legacy_html.to_string());
    }
    if path == "/legacy" {
        return Response::html(
            "<!doctype html><meta charset=\"utf-8\"><title>TokGlass card</title>\
             <script>location.replace('/legacy/card')</script>"
                .into(),
        );
    }

    // ---- legacy JSON + export API, unchanged contract
    match path {
        "/api/usage" => {
            let days = req.q_i64("days", 30).clamp(1, 400);
            let today = time::today();
            let from = time::add_days(&today, -(days - 1));
            let q = Query { from, to: today.clone(), ..Default::default() };
            let stats = app.store.days(&q);
            let mut out = Vec::with_capacity(days as usize);
            for i in 0..days {
                let day = time::add_days(&time::add_days(&today, -(days - 1)), i);
                let tokens = stats.iter().find(|d| d.day == day).map(|d| d.total()).unwrap_or(0);
                out.push(json!({ "date": day, "tokens": tokens }));
            }
            return Response::json(json!({ "updated": time::now_ms(), "days": out }));
        }
        "/api/health" => {
            return Response::json(json!({
                "ok": true,
                "rows": app.store.count(),
                "scan": app.last_scan_ms.load(Ordering::SeqCst),
            }))
        }
        "/api/export/start" if req.method == "POST" => {
            let ok = match app.export.lock() {
                Ok(mut state) => {
                    let dir = std::env::temp_dir().join(format!("tokglass-frames-{:x}", time::now_ms()));
                    match std::fs::create_dir_all(&dir) {
                        Ok(_) => {
                            state.dir = Some(dir);
                            state.frames = 0;
                            true
                        }
                        Err(_) => false,
                    }
                }
                Err(_) => false,
            };
            return Response::json(json!({ "ok": ok }));
        }
        "/api/export/frame" if req.method == "POST" => {
            let index = req.q_i64("i", -1);
            let ok = index >= 0 && req.body.len() > 100 && req.body.len() < 8_000_000 && {
                match app.export.lock() {
                    Ok(mut state) => match state.dir.clone() {
                        Some(dir) => {
                            let written = write_frame(&dir, index, &req.body);
                            if written {
                                // The encoder needs to know how many frames exist.
                                state.frames = state.frames.max(index + 1);
                            }
                            written
                        }
                        None => false,
                    },
                    Err(_) => false,
                }
            };
            return Response::json(json!({ "ok": ok }));
        }
        "/api/export/finish" if req.method == "POST" => {
            let format = if req.q("format").eq_ignore_ascii_case("gif") { "gif" } else { "mp4" };
            let fps = {
                let n = req.q_i64("fps", if format == "gif" { 20 } else { 60 });
                if (10..=60).contains(&n) { n } else if format == "gif" { 20 } else { 60 }
            };
            let kind = if req.q("kind").eq_ignore_ascii_case("rank") { "rank" } else { "usage" };
            let (dir, frames) = match app.export.lock() {
                Ok(state) => (state.dir.clone(), state.frames),
                Err(_) => (None, 0),
            };
            let Some(dir) = dir else {
                return Response::json_status(500, json!({ "error": "no export in progress" }));
            };
            if frames == 0 {
                return Response::json_status(500, json!({ "error": "no frames were received" }));
            }
            return match crate::export::encode(&dir, frames, format, fps, kind) {
                Ok(v) => {
                    let _ = std::fs::remove_dir_all(&dir);
                    if let Ok(mut state) = app.export.lock() {
                        state.dir = None;
                        state.frames = 0;
                    }
                    Response::json(v)
                }
                Err(e) => Response::json_status(500, json!({ "error": e })),
            };
        }
        "/api/export/file" => {
            let name = req.q("name");
            if !safe_export_name(&name) {
                return Response::text(404, "not found");
            }
            let file = paths::export_dir().join(&name);
            let Ok(bytes) = std::fs::read(&file) else {
                return Response::text(404, "not found");
            };
            let ext = std::path::Path::new(&name)
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let ct = match ext.as_str() {
                "gif" => "image/gif",
                "png" => "image/png",
                _ => "video/mp4",
            };
            let mut res = Response::new(200, ct, bytes);
            res.headers
                .push(("Content-Disposition".into(), format!("attachment; filename=\"{name}\"")));
            return res;
        }
        "/api/bg/animated" if req.method == "POST" => {
            return match crate::export::convert_animated(&req.body) {
                Ok(bytes) => Response::new(200, "video/mp4", bytes),
                Err(e) => Response::json_status(500, json!({ "error": e })),
            };
        }
        _ => {}
    }

    // ---- new dashboard API
    match path {
        "/api/v1/bootstrap" => bootstrap(app),
        "/api/v1/overview" => overview(app, req),
        "/api/v1/analytics" => analytics(app, req),
        "/api/v1/sessions" => sessions(app, req),
        "/api/v1/session" => session_detail(app, req),
        "/api/v1/models" => grouped(app, req, "model"),
        "/api/v1/projects" => grouped(app, req, "project"),
        "/api/v1/providers" => providers(app, req),
        "/api/v1/agents" => agents_payload(app),
        "/api/v1/detection" => detection(app),
        "/api/v1/calendar" => calendar(app, req),
        "/api/v1/update" => Response::json(crate::update::json(&app.update)),
        "/api/v1/update/check" if req.method == "POST" => {
            app.start_update_check();
            Response::json(json!({ "started": true }))
        }
        "/api/v1/update/install" if req.method == "POST" => match app.install_update() {
            Ok(()) => Response::json(json!({ "started": true })),
            Err(error) => Response::json_status(400, json!({ "error": error })),
        },
        "/api/v1/status" => Response::json(json!({
            "scanning": app.scanning.load(Ordering::SeqCst),
            "last_ms": app.last_scan_ms.load(Ordering::SeqCst),
            "last_at": app.last_scan_at.load(Ordering::SeqCst),
            "rows": app.store.count(),
            "error": app.last_error.lock().map(|e| e.clone()).unwrap_or_default(),
            "perf": perf_payload(app),
        })),
        "/api/v1/scan" => {
            app.start_scan(req.q_bool("force", false));
            Response::json(json!({ "started": true }))
        }
        "/api/v1/agents/rescan" => {
            let id = req.q("id");
            if id.is_empty() {
                app.start_scan(req.q_bool("force", true));
            } else if agents::get(&id).is_some() {
                app.start_agent_scan(&id, true);
            } else {
                return Response::json_status(400, json!({ "error": "unknown agent" }));
            }
            Response::json(json!({ "started": true }))
        }
        "/api/v1/agents/enable" => {
            let id = req.q("id");
            let enabled = req.q_bool("enabled", true);
            if agents::get(&id).is_some() {
                app.store.set_agent_enabled(&id, enabled);
            }
            agents_payload(app)
        }
        "/api/v1/settings" if req.method == "POST" => save_settings(app, req),
        "/api/v1/settings" => {
            let s = app.settings.read().map(|s| s.clone()).unwrap_or_default();
            Response::json(json!(s))
        }
        "/api/v1/widgets" => widgets_payload(app),
        "/api/v1/widget/data" => widget_data(app),
        "/api/v1/widget" if req.method == "POST" => {
            let id = req.q("id");
            let action = req.q("action");
            if crate::widgets::size(&id).is_none() {
                return Response::json_status(400, json!({ "error": "unknown widget" }));
            }
            let busy = app
                .me
                .lock()
                .ok()
                .and_then(|slot| slot.upgrade())
                .ok_or_else(|| "app is shutting down".to_string());
            let busy = match busy {
                Ok(app) => app,
                Err(e) => return Response::json_status(500, json!({ "error": e })),
            };
            let result = match action.as_str() {
                "open" => crate::widgets::set_enabled(&busy, &id, true),
                "close" => crate::widgets::set_enabled(&busy, &id, false),
                "drag" => crate::widgets::drag(&busy, &id),
                _ => Err(format!("unknown widget action '{action}'")),
            };
            match result {
                Ok(()) => Response::json(json!({ "ok": true })),
                Err(e) => Response::json_status(500, json!({ "error": e })),
            }
        }
        "/api/v1/background" if req.method == "POST" => upload_background(app, req),
        "/api/v1/background" => serve_background(app, req),
        "/api/v1/background/clear" if req.method == "POST" => clear_background(app),
        "/api/v1/pricing" => pricing_payload(app),
        "/api/v1/exports" => exports_payload(),
        "/api/v1/open" => {
            let what = req.q("what");
            let target = match what.as_str() {
                "exports" => paths::export_dir(),
                "pricing" => paths::pricing_file(),
                _ => paths::app_data(),
            };
            if target.is_file() {
                let _ = std::process::Command::new("explorer")
                    .arg(format!("/select,{}", target.to_string_lossy()))
                    .creation_flags_hidden()
                    .spawn();
            } else {
                let _ = std::process::Command::new("explorer")
                    .arg(target.to_string_lossy().to_string())
                    .creation_flags_hidden()
                    .spawn();
            }
            Response::json(json!({ "ok": true }))
        }
        "/api/v1/window" => {
            let action = match req.q("action").as_str() {
                "minimize" => WindowAction::Minimize,
                "maximize" => WindowAction::ToggleMaximize,
                "close" => WindowAction::Close,
                "drag" => WindowAction::Drag,
                "quit" => WindowAction::Quit,
                "show" => WindowAction::Show,
                "hide" => WindowAction::Hide,
                _ => WindowAction::Minimize,
            };
            app.window_action(action);
            Response::json(json!({ "ok": true }))
        }
        _ => {
            if path == "/" || path == "/index.html" {
                return static_file(app, "index.html");
            }
            if path == "/widget" || path == "/widget/" {
                return static_file(app, "widget.html");
            }
            if path == "/rankup" || path == "/rankup/" {
                return static_file(app, "rankup.html");
            }
            if let Some(rest) = path.strip_prefix("/ui/") {
                return static_file(app, rest);
            }
            if path.starts_with("/api/") {
                return Response::json_status(404, json!({ "error": "no such endpoint" }));
            }
            // SPA fallback
            static_file(app, "index.html")
        }
    }
}

trait HiddenCmd {
    fn creation_flags_hidden(&mut self) -> &mut Self;
}

#[cfg(windows)]
impl HiddenCmd for std::process::Command {
    fn creation_flags_hidden(&mut self) -> &mut Self {
        use std::os::windows::process::CommandExt;
        self.creation_flags(0x0800_0000)
    }
}

#[cfg(not(windows))]
impl HiddenCmd for std::process::Command {
    fn creation_flags_hidden(&mut self) -> &mut Self {
        self
    }
}

fn write_frame(dir: &PathBuf, index: i64, png: &[u8]) -> bool {
    let file = dir.join(format!("f-{index:05}.png"));
    std::fs::write(file, png).is_ok()
}

fn safe_export_name(name: &str) -> bool {
    if name.is_empty() || name.len() > 120 {
        return false;
    }
    let lower = name.to_ascii_lowercase();
    if !(lower.ends_with(".mp4") || lower.ends_with(".gif") || lower.ends_with(".png")) {
        return false;
    }
    name.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-')
}

fn static_file(app: &App, rel: &str) -> Response {
    if rel.contains("..") || rel.starts_with('/') {
        return Response::text(404, "not found");
    }
    let ext = std::path::Path::new(rel)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let ct = match ext.as_str() {
        "html" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "webp" => "image/webp",
        "woff2" => "font/woff2",
        "json" => "application/json",
        _ => "application/octet-stream",
    };
    // Files on disk win, so editing the UI during development is immediate.
    let file = app.ui_dir.join(rel);
    if let Ok(bytes) = std::fs::read(&file) {
        return Response::new(200, ct, bytes);
    }
    // Installed builds have no ui folder: the same files are compiled in, so a
    // single copied exe is a working app.
    if let Some((_, body)) = EMBEDDED_UI.iter().find(|(name, _)| *name == rel) {
        return Response::new(200, ct, body.as_bytes().to_vec());
    }
    if let Some((_, bytes)) = EMBEDDED_ASSETS.iter().find(|(name, _)| *name == rel) {
        return Response::new(200, ct, bytes.to_vec());
    }
    Response::text(404, "not found")
}

// ------------------------------------------------------------------ payloads

fn bootstrap(app: &App) -> Response {
    let rows = app.store.count();
    let (first, last) = app.store.range();
    let settings = app.settings.read().map(|s| s.clone()).unwrap_or_default();
    let pricing = app.pricing.read().map(|p| (p.model_count(), p.override_count())).unwrap_or((0, 0));
    let source_stats = app.store.source_stats();
    let states = app.store.agent_states();
    let now = time::now_ms();

    let mut list = Vec::new();
    let mut active = 0;
    for a in agents::AGENTS {
        let stat = source_stats.iter().find(|s| s.id == a.id);
        let state = states.iter().find(|s| s.id == a.id);
        let enabled = state.map(|s| s.enabled).unwrap_or(true);
        let tokens = stat.map(|s| s.total).unwrap_or(0);
        let status = agent_status(a, enabled, tokens, state);
        if status == "tracking" {
            active += 1;
        }
        list.push(json!({
            "id": a.id,
            "name": a.name,
            "vendor": a.vendor,
            "accent": a.accent,
            "glyph": a.glyph,
            "method": a.method,
            "note": a.note,
            "priority": a.priority,
            "supported": a.parser != agents::Parser::Unsupported,
            "status": status,
            "enabled": enabled,
            "tokens": tokens,
            "cost": stat.map(|s| s.cost).unwrap_or(0.0),
            "messages": stat.map(|s| s.messages).unwrap_or(0),
            "sessions": stat.map(|s| s.sessions).unwrap_or(0),
            "rows": stat.map(|s| s.messages).unwrap_or(0),
            "last_ts": stat.map(|s| s.last_ts).unwrap_or(0),
            "last_scan": state.map(|s| s.last_scan).unwrap_or(0),
            "last_rows": state.map(|s| s.last_rows).unwrap_or(0),
            "error": state.map(|s| s.last_error.clone()).unwrap_or_default(),
            "location": first_location(a),
        }));
    }

    Response::json(json!({
        "version": VERSION,
        "now": now,
        "started_ms": app.started.elapsed().as_millis() as i64,
        "empty": rows == 0,
        "rows": rows,
        "db_bytes": app.store.db_bytes(),
        "first_day": first,
        "last_day": last,
        "settings": settings,
        "pricing": { "models": pricing.0, "overrides": pricing.1 },
        "scan": {
            "last_ms": app.last_scan_ms.load(Ordering::SeqCst),
            "last_at": app.last_scan_at.load(Ordering::SeqCst),
            "scanning": app.scanning.load(Ordering::SeqCst),
            "cold": app.store.meta_get("cursor:opencode").is_none(),
            "error": app.last_error.lock().map(|e| e.clone()).unwrap_or_default(),
        },
        "counts": {
            "sessions": app.store.session_count(&all_query(), ""),
            "models": app.store.distinct("model").len(),
            "projects": app.store.distinct("project").len(),
            "agents": active,
        },
        "agents": list,
        "facets": {
            "agents": source_stats.iter().map(|s| s.id.clone()).collect::<Vec<_>>(),
            "providers": app.store.distinct("provider"),
            "models": app.store.distinct("model"),
            "projects": app.store.distinct("project"),
            "sessions": app
                .store
                .sessions(&all_query(), "", 200, 0)
                .into_iter()
                .map(|s| s.id)
                .collect::<Vec<_>>(),
        },
        "perf": perf_payload(app),
        "update": crate::update::json(&app.update),
    }))
}

fn all_query() -> Query {
    Query { from: "2000-01-01".into(), to: "2999-12-31".into(), ..Default::default() }
}

fn first_location(a: &agents::Agent) -> String {
    crate::scan::first_root(a)
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default()
}

fn agent_status(a: &agents::Agent, enabled: bool, tokens: i64, state: Option<&AgentState>) -> &'static str {
    if a.parser == agents::Parser::Unsupported {
        return "unsupported";
    }
    if !enabled {
        return "paused";
    }
    if state.map(|s| !s.last_error.is_empty()).unwrap_or(false) {
        return "attention";
    }
    if tokens > 0 {
        return "tracking";
    }
    if crate::scan::first_root(a).is_some() {
        return "empty";
    }
    "not-installed"
}

fn perf_payload(app: &App) -> Value {
    let (ws, peak) = crate::perf::process_memory();
    json!({
        "rss_mb": crate::perf::mb(ws),
        "peak_mb": crate::perf::mb(peak),
        "uptime_s": app.started.elapsed().as_secs(),
        "db_mb": (app.store.db_bytes() as f64 / 1_048_576.0 * 10.0).round() / 10.0,
    })
}

fn overview(app: &App, req: &Request) -> Response {
    let range = resolve_range(app, req);
    let q = query_from(req, &range);
    let totals = app.store.totals(&q);
    let days = app.store.days(&q);
    let hours = app.store.hours(&q);

    // previous window of the same length
    let span = time::days_between(&range.from, &range.to).max(1);
    let prev_to = time::add_days(&range.from, -1);
    let prev_from = time::add_days(&prev_to, -(span - 1));
    let prev_q = Query { from: prev_from, to: prev_to, ..q.clone() };
    let prev = app.store.totals(&prev_q);

    let top_model = app.store.group_by(&q, "model", 1).into_iter().next();
    let peak_hour = hours
        .iter()
        .enumerate()
        .max_by_key(|(_, v)| **v)
        .map(|(i, _)| i as i64)
        .unwrap_or(0);
    let peak_day = app.store.peak_day(&q);
    let recent = app.store.recent(12);
    let sources = app.store.group_by(&q, "source", 12);

    Response::json(json!({
        "range": { "from": range.from, "to": range.to, "label": range.label, "days": span },
        "totals": totals_json(&totals),
        "prev": totals_json(&prev),
        "days": days.iter().map(day_json).collect::<Vec<_>>(),
        "hours": hours,
        "peak_hour": peak_hour,
        "peak_day": { "day": peak_day.0, "count": peak_day.1 },
        "top_model": top_model.map(|m| json!({ "key": m.key, "total": m.total(), "cost": m.cost })),
        "recent": recent.iter().map(|r| json!({
            "ts": r.ts, "source": r.source, "model": r.model, "project": r.project,
            "total": r.total, "cost": r.cost
        })).collect::<Vec<_>>(),
        "sources": sources.iter().map(|s| json!({
            "id": s.key, "total": s.total(), "cost": s.cost, "messages": s.messages
        })).collect::<Vec<_>>(),
        "perf": perf_payload(app),
    }))
}

/// The line between "an ordinary day" and "a day worth calling green" on the
/// calendar. Kept in the payload so the UI legend never drifts from it.
const GREEN_DAY: i64 = 25_000_000;

/// One month of daily totals, shaped for the calendar heatmap.
fn calendar(app: &App, req: &Request) -> Response {
    let today = time::today();
    let month = valid_month(&req.q("month"))
        .unwrap_or_else(|| time::month_start(&today)[..7].to_string());
    let from = format!("{month}-01");
    let to = time::month_end(&from);
    let q = Query { from: from.clone(), to: to.clone(), ..Default::default() };
    let stats = app.store.days(&q);
    let totals = app.store.totals(&q);

    let previous_from = time::month_start(&time::add_days(&from, -1));
    let previous_to = time::month_end(&previous_from);
    let previous = app.store.totals(&Query {
        from: previous_from,
        to: previous_to,
        ..Default::default()
    });

    let mut days = Vec::new();
    let mut peak = (String::new(), 0i64);
    let mut active = 0i64;
    let mut green_days = 0i64;
    let mut cursor = from.clone();
    while cursor.as_str() <= to.as_str() {
        let stat = stats.iter().find(|d| d.day == cursor);
        let tokens = stat.map(|d| d.total()).unwrap_or(0);
        if tokens > 0 {
            active += 1;
        }
        if tokens >= GREEN_DAY {
            green_days += 1;
        }
        if tokens > peak.1 {
            peak = (cursor.clone(), tokens);
        }
        days.push(json!({
            "date": cursor,
            "tokens": tokens,
            "cost": stat.map(|d| d.cost).unwrap_or(0.0),
            "messages": stat.map(|d| d.messages).unwrap_or(0),
        }));
        cursor = time::add_days(&cursor, 1);
    }

    Response::json(json!({
        "month": month,
        "from": from,
        "to": to,
        "today": today,
        "label": time::month_label(&month),
        "green_from": GREEN_DAY,
        "days": days,
        "totals": {
            "tokens": totals.total(), "cost": totals.cost,
            "messages": totals.messages, "sessions": totals.sessions,
            "active_days": active, "green_days": green_days,
            "avg_per_active": if active > 0 { totals.total() / active } else { 0 },
        },
        "peak": { "date": peak.0, "tokens": peak.1 },
        "previous": { "tokens": previous.total(), "cost": previous.cost },
    }))
}

fn valid_month(raw: &str) -> Option<String> {
    if raw.len() != 7 || raw.as_bytes()[4] != b'-' {
        return None;
    }
    let year: i64 = raw[0..4].parse().ok()?;
    let month: i64 = raw[5..7].parse().ok()?;
    if !(2000..=2999).contains(&year) || !(1..=12).contains(&month) {
        return None;
    }
    Some(format!("{year:04}-{month:02}"))
}

/// What the settings page needs: every widget kind, whether it is on, and
/// whether its window is actually on screen.
fn widgets_payload(app: &App) -> Response {
    let enabled = app.settings.read().map(|s| s.widgets.clone()).unwrap_or_default();
    let busy = app.me.lock().ok().and_then(|slot| slot.upgrade());
    let list = crate::widgets::KINDS
        .iter()
        .map(|(id, width, height)| {
            json!({
                "id": id,
                "width": width,
                "height": height,
                "enabled": enabled.iter().any(|kind| kind == id),
                "open": busy.as_ref().map(|app| crate::widgets::is_open(app, id)).unwrap_or(false),
            })
        })
        .collect::<Vec<_>>();
    Response::json(json!({ "widgets": list }))
}

/// One payload for every widget window, refreshed on a timer.
fn widget_data(app: &App) -> Response {
    let today = time::today();
    let yesterday = time::add_days(&today, -1);
    let month_start = time::month_start(&today);
    let month_to = time::month_end(&month_start);
    let week_from = time::add_days(&today, -6);
    let trend_from = time::add_days(&today, -13);

    let day_q = |from: &str, to: &str| Query { from: from.into(), to: to.into(), ..Default::default() };

    let today_totals = app.store.totals(&day_q(&today, &today));
    let yesterday_totals = app.store.totals(&day_q(&yesterday, &yesterday));
    let month_q = day_q(&month_start, &month_to);
    let month_totals = app.store.totals(&month_q);
    let week_totals = app.store.totals(&day_q(&week_from, &today));
    let month_days = app.store.days(&month_q);
    let trend = app.store.days(&day_q(&trend_from, &today));
    let models = app.store.group_by(&month_q, "model", 5);
    let agents = app.store.group_by(&day_q(&today, &today), "source", 4);

    Response::json(json!({
        "now": time::now_ms(),
        "today": { "day": today, "tokens": today_totals.total(), "cost": today_totals.cost, "messages": today_totals.messages },
        "yesterday": { "tokens": yesterday_totals.total(), "cost": yesterday_totals.cost },
        "month": {
            "label": time::month_label(&month_start),
            "days": time::days_between(&month_start, &month_to) + 1,
            "tokens": month_totals.total(),
            "cost": month_totals.cost,
            "active_days": month_totals.active_days,
        },
        "week": { "tokens": week_totals.total(), "cost": week_totals.cost },
        "month_days": month_days.iter().map(day_json).collect::<Vec<_>>(),
        "trend": trend.iter().map(day_json).collect::<Vec<_>>(),
        "models": models.iter().map(|m| json!({ "model": m.key, "tokens": m.total(), "cost": m.cost })).collect::<Vec<_>>(),
        "agents": agents.iter().map(|a| json!({ "id": a.key, "tokens": a.total(), "cost": a.cost })).collect::<Vec<_>>(),
        "scan": {
            "scanning": app.scanning.load(Ordering::SeqCst),
            "last_at": app.last_scan_at.load(Ordering::SeqCst),
        },
        "version": VERSION,
    }))
}

fn totals_json(t: &Totals) -> Value {    json!({
        "input": t.input, "output": t.output, "reasoning": t.reasoning,
        "cache_read": t.cache_read, "cache_write": t.cache_write,
        "total": t.total(), "context": t.context(), "cost": t.cost,
        "messages": t.messages, "sessions": t.sessions, "active_days": t.active_days,
        "cache_hit": t.cache_hit(), "avg_per_message": t.avg_per_message(),
    })
}

fn day_json(d: &crate::model::DayStat) -> Value {
    json!({
        "day": d.day, "input": d.input, "output": d.output, "reasoning": d.reasoning,
        "cache_read": d.cache_read, "cache_write": d.cache_write,
        "total": d.total(), "cost": d.cost, "messages": d.messages
    })
}

fn analytics(app: &App, req: &Request) -> Response {
    let range = resolve_range(app, req);
    let q = query_from(req, &range);
    let totals = app.store.totals(&q);
    let days = app.store.days(&q);
    let hours = app.store.hours(&q);
    let models = app.store.group_by(&q, "model", 30);
    let providers = app.store.group_by(&q, "provider", 20);
    let sources = app.store.group_by(&q, "source", 40);
    let projects = app.store.group_by(&q, "project", 30);
    let peak_day = app.store.peak_day(&q);
    let max_context = app.store.max_context(&q);
    let active_days = totals.active_days.max(1) as f64;
    let peak_hour = hours
        .iter()
        .enumerate()
        .max_by_key(|(_, v)| **v)
        .map(|(i, _)| i as i64)
        .unwrap_or(0);

    Response::json(json!({
        "range": { "from": range.from, "to": range.to, "label": range.label },
        "totals": totals_json(&totals),
        "days": days.iter().map(day_json).collect::<Vec<_>>(),
        "hours": hours,
        "models": models.iter().map(group_json).collect::<Vec<_>>(),
        "providers": providers.iter().map(group_json).collect::<Vec<_>>(),
        "sources": sources.iter().map(group_json).collect::<Vec<_>>(),
        "projects": projects.iter().map(group_json).collect::<Vec<_>>(),
        "peak_day": { "day": peak_day.0, "count": peak_day.1 },
        "peak_hour": peak_hour,
        "max_context": max_context,
        "averages": {
            "per_message": if totals.messages > 0 { totals.total() as f64 / totals.messages as f64 } else { 0.0 },
            "per_day": totals.total() as f64 / active_days,
            "per_hour": totals.total() as f64 / (active_days * 24.0),
            "per_minute": totals.total() as f64 / (active_days * 1440.0),
            "cost_per_message": if totals.messages > 0 { totals.cost / totals.messages as f64 } else { 0.0 },
            "cost_per_day": totals.cost / active_days,
        },
    }))
}

fn group_json(g: &crate::model::GroupStat) -> Value {
    json!({
        "key": g.key, "label": g.label,
        "input": g.input, "output": g.output, "reasoning": g.reasoning,
        "cache_read": g.cache_read, "cache_write": g.cache_write,
        "total": g.total(), "cost": g.cost, "messages": g.messages, "sessions": g.sessions
    })
}

fn sessions(app: &App, req: &Request) -> Response {
    let range = resolve_range(app, req);
    let q = query_from(req, &range);
    let search = req.q("search");
    let limit = req.q_i64("limit", 50).clamp(1, 200);
    let offset = req.q_i64("offset", 0).max(0);
    let total = app.store.session_count(&q, &search);
    let rows = app.store.sessions(&q, &search, limit, offset);
    Response::json(json!({
        "range": { "from": range.from, "to": range.to, "label": range.label },
        "total": total,
        "offset": offset,
        "limit": limit,
        "rows": rows.iter().map(|s| json!({
            "id": s.id, "source": s.source, "provider": s.provider, "model": s.model,
            "project": s.project, "first": s.first, "last": s.last,
            "duration_ms": s.duration_ms(),
            "input": s.input, "output": s.output, "reasoning": s.reasoning,
            "cache_read": s.cache_read, "cache_write": s.cache_write,
            "total": s.total(), "cost": s.cost, "messages": s.messages
        })).collect::<Vec<_>>(),
    }))
}

fn session_detail(app: &App, req: &Request) -> Response {
    let id = req.q("id");
    if id.is_empty() {
        return Response::json_status(400, json!({ "error": "id required" }));
    }
    let (totals, days, models) = app.store.session_detail(&id);
    Response::json(json!({
        "id": id,
        "totals": totals_json(&totals),
        "days": days.iter().map(day_json).collect::<Vec<_>>(),
        "models": models.iter().map(group_json).collect::<Vec<_>>(),
    }))
}

fn grouped(app: &App, req: &Request, dim: &str) -> Response {
    let range = resolve_range(app, req);
    let q = query_from(req, &range);
    let totals = app.store.totals(&q);
    let rows = app.store.group_by(&q, dim, 60);
    Response::json(json!({
        "range": { "from": range.from, "to": range.to, "label": range.label },
        "totals": totals_json(&totals),
        "rows": rows.iter().map(group_json).collect::<Vec<_>>(),
    }))
}

fn providers(app: &App, req: &Request) -> Response {
    let range = resolve_range(app, req);
    let q = query_from(req, &range);
    let totals = app.store.totals(&q);
    let by_source = app.store.group_by(&q, "source", 40);
    let by_vendor = app.store.group_by(&q, "provider", 20);
    let mut agents_json = Vec::new();
    for g in &by_source {
        let meta = agents::get(&g.key);
        agents_json.push(json!({
            "key": g.key,
            "name": meta.map(|m| m.name).unwrap_or(g.key.as_str()),
            "accent": meta.map(|m| m.accent).unwrap_or("#94a3b8"),
            "glyph": meta.map(|m| m.glyph).unwrap_or("cube"),
            "input": g.input, "output": g.output, "reasoning": g.reasoning,
            "cache_read": g.cache_read, "cache_write": g.cache_write,
            "total": g.total(), "cost": g.cost, "messages": g.messages, "sessions": g.sessions
        }));
    }
    Response::json(json!({
        "range": { "from": range.from, "to": range.to, "label": range.label },
        "totals": totals_json(&totals),
        "agents": agents_json,
        "vendors": by_vendor.iter().map(group_json).collect::<Vec<_>>(),
    }))
}

fn agents_payload(app: &App) -> Response {
    let stats = app.store.source_stats();
    let states = app.store.agent_states();
    let mut out = Vec::new();
    for a in agents::AGENTS {
        let stat = stats.iter().find(|s| s.id == a.id);
        let state = states.iter().find(|s| s.id == a.id);
        let enabled = state.map(|s| s.enabled).unwrap_or(true);
        let tokens = stat.map(|s| s.total).unwrap_or(0);
        out.push(json!({
            "id": a.id, "name": a.name, "vendor": a.vendor, "accent": a.accent,
            "glyph": a.glyph, "method": a.method, "note": a.note,
            "priority": a.priority, "supported": a.parser != agents::Parser::Unsupported,
            "status": agent_status(a, enabled, tokens, state),
            "enabled": enabled,
            "tokens": tokens,
            "cost": stat.map(|s| s.cost).unwrap_or(0.0),
            "messages": stat.map(|s| s.messages).unwrap_or(0),
            "sessions": stat.map(|s| s.sessions).unwrap_or(0),
            "last_ts": stat.map(|s| s.last_ts).unwrap_or(0),
            "first_day": stat.map(|s| s.first_day.clone()).unwrap_or_default(),
            "last_day": stat.map(|s| s.last_day.clone()).unwrap_or_default(),
            "last_scan": state.map(|s| s.last_scan).unwrap_or(0),
            "last_rows": state.map(|s| s.last_rows).unwrap_or(0),
            "error": state.map(|s| s.last_error.clone()).unwrap_or_default(),
            "location": first_location(a),
        }));
    }
    Response::json(json!({
        "agents": out,
        "scanning": app.scanning.load(Ordering::SeqCst),
        "last_scan": app.last_scan_at.load(Ordering::SeqCst),
        "last_ms": app.last_scan_ms.load(Ordering::SeqCst),
    }))
}

fn detection(app: &App) -> Response {
    let mut out = Vec::new();
    for a in agents::AGENTS {
        let state = app.store.agent_state(a.id);
        let mut roots_json = Vec::new();
        for raw in a.roots {
            let path = paths::expand(raw);
            let p = PathBuf::from(&path);
            let exists = p.exists();
            let (files, bytes) = if exists && p.is_dir() {
                count_files(&p, 0)
            } else if exists {
                (1i64, std::fs::metadata(&p).map(|m| m.len() as i64).unwrap_or(0))
            } else {
                (0, 0)
            };
            roots_json.push(json!({
                "raw": raw, "path": path, "exists": exists, "files": files, "bytes": bytes
            }));
        }
        out.push(json!({
            "id": a.id, "name": a.name, "vendor": a.vendor, "accent": a.accent,
            "glyph": a.glyph, "method": a.method, "note": a.note,
            "supported": a.parser != agents::Parser::Unsupported,
            "roots": roots_json,
            "detected": a.roots.iter().any(|r| PathBuf::from(paths::expand(r)).exists()),
            "enabled": state.as_ref().map(|s| s.enabled).unwrap_or(true),
            "last_scan": state.as_ref().map(|s| s.last_scan).unwrap_or(0),
            "last_error": state.as_ref().map(|s| s.last_error.clone()).unwrap_or_default(),
        }));
    }
    Response::json(json!({ "agents": out }))
}

fn count_files(dir: &std::path::Path, depth: usize) -> (i64, i64) {
    if depth > 4 {
        return (0, 0);
    }
    let mut files = 0;
    let mut bytes = 0;
    let Ok(entries) = std::fs::read_dir(dir) else { return (0, 0) };
    for entry in entries.flatten().take(2000) {
        let Ok(meta) = entry.metadata() else { continue };
        if meta.is_dir() {
            let (f, b) = count_files(&entry.path(), depth + 1);
            files += f;
            bytes += b;
        } else {
            files += 1;
            bytes += meta.len() as i64;
        }
        if files > 20_000 {
            break;
        }
    }
    (files, bytes)
}

fn save_settings(app: &App, req: &Request) -> Response {
    let body: Value = serde_json::from_slice(&req.body).unwrap_or(Value::Null);
    let mut next = app.settings.read().map(|s| s.clone()).unwrap_or_default();
    let autostart_before = next.start_with_windows;

    if let Some(v) = body.get("start_with_windows").and_then(|v| v.as_bool()) {
        next.start_with_windows = v;
    }
    if let Some(v) = body.get("close_to_tray").and_then(|v| v.as_bool()) {
        next.close_to_tray = v;
    }
    if let Some(v) = body.get("auto_scan_minutes").and_then(|v| v.as_u64()) {
        next.auto_scan_minutes = (v as u32).clamp(1, 240);
    }
    if let Some(v) = body.get("auto_update").and_then(|v| v.as_bool()) {
        next.auto_update = v;
    }
    if let Some(v) = body.get("accent").and_then(|v| v.as_str()) {
        next.accent = v.to_string();
    }
    if let Some(v) = body.get("glass").and_then(|v| v.as_bool()) {
        next.glass = v;
    }
    if let Some(v) = body.get("reduce_motion").and_then(|v| v.as_bool()) {
        next.reduce_motion = v;
    }
    if let Some(v) = body.get("export_dir").and_then(|v| v.as_str()) {
        next.export_dir = v.to_string();
    }
    if let Some(v) = body.get("bg_kind").and_then(|v| v.as_str()) {
        let kind = v.to_ascii_lowercase();
        let usable = match kind.as_str() {
            "none" | "color" => true,
            "image" | "video" => !next.bg_file.is_empty() && background_path(&next).is_file(),
            _ => false,
        };
        if usable {
            next.bg_kind = kind;
        }
    }
    if let Some(v) = body.get("bg_color").and_then(|v| v.as_str()) {
        let color = v.trim().to_ascii_lowercase();
        if is_hex_color(&color) {
            next.bg_color = color;
        }
    }
    if let Some(v) = body.get("bg_dim").and_then(|v| v.as_f64()) {
        next.bg_dim = v.clamp(0.0, 0.9);
    }

    if next.start_with_windows != autostart_before || next.start_with_windows {
        let _ = next.apply_autostart();
    }
    persist_settings(app, next)
}

/// Write the settings, keep the in-memory copy in sync, and hand the saved
/// object back so the UI never has to guess what was accepted.
fn persist_settings(app: &App, next: Settings) -> Response {
    if let Err(e) = next.save(&paths::settings_file()) {
        return Response::json_status(500, json!({ "error": e }));
    }
    let copy = next.clone();
    if let Ok(mut guard) = app.settings.write() {
        *guard = next;
    }
    Response::json(json!(copy))
}

// -------------------------------------------------------------- background

const BG_MAX_BYTES: usize = 48 * 1024 * 1024;

fn is_hex_color(value: &str) -> bool {
    value.len() == 7
        && value.starts_with('#')
        && value[1..].chars().all(|c| c.is_ascii_hexdigit())
}

fn background_path(settings: &Settings) -> PathBuf {
    paths::app_data().join(&settings.bg_file)
}

fn background_ext(name: &str) -> &'static str {
    let ext = std::path::Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "png" => "png",
        "jpg" | "jpeg" => "jpg",
        "webp" => "webp",
        "gif" => "gif",
        "mp4" => "mp4",
        "webm" => "webm",
        _ => "",
    }
}

fn background_content_type(ext: &str) -> &'static str {
    match ext {
        "png" => "image/png",
        "jpg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        _ => "application/octet-stream",
    }
}

/// Trust the bytes, not the extension: a mislabeled file would otherwise be
/// served back as video and silently fail in the webview.
fn background_magic_ok(bytes: &[u8], ext: &str) -> bool {
    let starts = |sig: &[u8]| bytes.len() >= sig.len() && bytes[..sig.len()] == *sig;
    match ext {
        "png" => starts(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]),
        "jpg" => starts(&[0xFF, 0xD8, 0xFF]),
        "gif" => starts(b"GIF87a") || starts(b"GIF89a"),
        "webp" => bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP",
        "mp4" => bytes.len() >= 12 && &bytes[4..8] == b"ftyp",
        "webm" => starts(&[0x1A, 0x45, 0xDF, 0xA3]),
        _ => false,
    }
}

fn upload_background(app: &App, req: &Request) -> Response {
    if req.body.len() < 64 {
        return Response::json_status(400, json!({ "error": "The file is empty." }));
    }
    if req.body.len() > BG_MAX_BYTES {
        return Response::json_status(
            413,
            json!({ "error": "Backgrounds must be 48 MB or smaller." }),
        );
    }
    let ext = match req.q("ext").to_ascii_lowercase().as_str() {
        "jpg" | "jpeg" => "jpg",
        "png" => "png",
        "webp" => "webp",
        "gif" => "gif",
        "mp4" => "mp4",
        "webm" => "webm",
        _ => return Response::json_status(400, json!({ "error": "Unsupported file type." })),
    };
    if !background_magic_ok(&req.body, ext) {
        return Response::json_status(
            400,
            json!({ "error": "That file is not a real image or video." }),
        );
    }

    let dir = paths::app_data();
    if let Err(e) = std::fs::create_dir_all(&dir) {
        return Response::json_status(500, json!({ "error": e.to_string() }));
    }
    // One background at a time: a new upload replaces the old file, so the
    // data folder cannot grow every time the user tries a different wallpaper.
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with("background.") {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }

    let name = format!("background.{ext}");
    let file = dir.join(&name);
    if let Err(e) = std::fs::write(&file, &req.body) {
        return Response::json_status(500, json!({ "error": e.to_string() }));
    }

    let mut next = app.settings.read().map(|s| s.clone()).unwrap_or_default();
    next.bg_file = name;
    next.bg_kind = if ext == "mp4" || ext == "webm" { "video" } else { "image" }.into();
    next.bg_rev = time::now_ms();
    persist_settings(app, next)
}

fn clear_background(app: &App) -> Response {
    if let Ok(entries) = std::fs::read_dir(paths::app_data()) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with("background.") {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
    let mut next = app.settings.read().map(|s| s.clone()).unwrap_or_default();
    next.bg_kind = "none".into();
    next.bg_file = String::new();
    next.bg_rev = time::now_ms();
    persist_settings(app, next)
}

fn serve_background(app: &App, req: &Request) -> Response {
    let settings = app.settings.read().map(|s| s.clone()).unwrap_or_default();
    if settings.bg_file.is_empty()
        || !settings
            .bg_file
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-')
    {
        return Response::text(404, "no background");
    }
    let path = background_path(&settings);
    let Ok(meta) = std::fs::metadata(&path) else {
        return Response::text(404, "no background");
    };
    let total = meta.len() as usize;
    let ext = background_ext(&settings.bg_file);
    let content_type = background_content_type(ext);
    let range = parse_byte_range(req.header("range"), total);

    // A range request reads only that slice. Video players seek constantly, so
    // reading the whole file first would defeat Range and spike memory.
    let mut res = match range {
        Some((start, end)) => {
            let Ok(mut fh) = std::fs::File::open(&path) else {
                return Response::text(404, "no background");
            };
            if fh.seek(SeekFrom::Start(start as u64)).is_err() {
                return Response::text(500, "cannot read background");
            }
            let mut body = Vec::with_capacity(end - start + 1);
            let mut slice = fh.take((end - start + 1) as u64);
            if slice.read_to_end(&mut body).is_err() {
                return Response::text(500, "cannot read background");
            }
            let mut res = Response::new(206, content_type, body);
            res.headers
                .push(("Content-Range".into(), format!("bytes {start}-{end}/{total}")));
            res
        }
        None => {
            let Ok(bytes) = std::fs::read(&path) else {
                return Response::text(404, "no background");
            };
            Response::new(200, content_type, bytes)
        }
    };
    res.headers.push(("Accept-Ranges".into(), "bytes".into()));
    res
}

/// `bytes=start-end`, `bytes=start-` and `bytes=-suffix`; anything unparsable
/// falls back to a full 200, which every browser accepts.
fn parse_byte_range(header: &str, total: usize) -> Option<(usize, usize)> {
    if total == 0 {
        return None;
    }
    let spec = header.trim().strip_prefix("bytes=")?;
    let (start, end) = spec.split_once('-')?;
    let (start, end) = (start.trim(), end.trim());
    if start.is_empty() {
        let suffix: usize = end.parse().ok()?;
        if suffix == 0 {
            return None;
        }
        let start = total.saturating_sub(suffix);
        return Some((start, total - 1));
    }
    let start: usize = start.parse().ok()?;
    if start >= total {
        return None;
    }
    let end: usize = if end.is_empty() {
        total - 1
    } else {
        end.parse::<usize>().ok()?.min(total - 1)
    };
    if end < start {
        return None;
    }
    Some((start, end))
}


fn pricing_payload(app: &App) -> Response {
    let snapshot = app
        .pricing
        .read()
        .map(|p| (p.model_count(), p.override_count(), p.rates_snapshot()))
        .unwrap_or((0, 0, vec![]));
    let rows = snapshot
        .2
        .into_iter()
        .map(|(name, r)| {
            json!({
                "model": name, "input": r.input, "output": r.output,
                "cache_read": r.cache_read, "cache_write": r.cache_write
            })
        })
        .collect::<Vec<_>>();
    Response::json(json!({
        "models": rows,
        "count": snapshot.0,
        "overrides": snapshot.1,
        "file": paths::pricing_file().to_string_lossy(),
        "note": "Rates are USD per million tokens. Reported provider cost always wins; these fill the blanks."
    }))
}

fn exports_payload() -> Response {
    let dir = paths::export_dir();
    let mut items: Vec<Value> = Vec::new();
    if let Ok(entries) = std::fs::read_dir(&dir) {
        let mut files: Vec<(std::time::SystemTime, String, u64)> = entries
            .flatten()
            .filter_map(|e| {
                let meta = e.metadata().ok()?;
                if !meta.is_file() {
                    return None;
                }
                let name = e.file_name().to_string_lossy().to_string();
                let lower = name.to_ascii_lowercase();
                if !(lower.ends_with(".mp4") || lower.ends_with(".gif") || lower.ends_with(".png")) {
                    return None;
                }
                Some((meta.modified().ok()?, name, meta.len()))
            })
            .collect();
        files.sort_by(|a, b| b.0.cmp(&a.0));
        for (when, name, bytes) in files.into_iter().take(40) {
            let at = when
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0);
            items.push(json!({ "name": name, "bytes": bytes, "at": at }));
        }
    }
    Response::json(json!({ "dir": dir.to_string_lossy(), "items": items }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn request(params: &[(&str, &str)]) -> Request {
        Request {
            method: "GET".into(),
            path: "/api/v1/overview".into(),
            query: params
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect::<HashMap<_, _>>(),
            body: Vec::new(),
            headers: HashMap::new(),
        }
    }

    fn app() -> App {
        let path = crate::time::temp_path("api", "db");
        let _ = std::fs::remove_file(&path);
        let store = crate::store::Store::open(&path).expect("store");
        App::new(store, Pricing::new(), Settings::default())
    }

    #[test]
    fn byte_ranges_cover_the_common_cases() {
        assert_eq!(parse_byte_range("bytes=0-9", 100), Some((0, 9)));
        assert_eq!(parse_byte_range("bytes=50-", 100), Some((50, 99)));
        assert_eq!(parse_byte_range("bytes=-10", 100), Some((90, 99)));
        assert_eq!(parse_byte_range("bytes=95-999", 100), Some((95, 99)));
        assert_eq!(parse_byte_range("bytes=200-", 100), None);
        assert_eq!(parse_byte_range("bytes=abc-def", 100), None);
        assert_eq!(parse_byte_range("", 100), None);
    }

    #[test]
    fn calendar_months_are_validated() {
        assert_eq!(valid_month("2026-12").as_deref(), Some("2026-12"));
        assert_eq!(valid_month("2026-1"), None);
        assert_eq!(valid_month("2026-13"), None);
        assert_eq!(valid_month("26-12"), None);
        assert_eq!(valid_month("abcd-ef"), None);
    }

    #[test]
    fn background_uploads_are_validated_by_type_and_bytes() {
        assert!(is_hex_color("#0a0a0e"));
        assert!(!is_hex_color("0a0a0e"));
        assert_eq!(background_ext("holiday.JPG"), "jpg");
        assert_eq!(background_ext("clip.webm"), "webm");
        assert_eq!(background_ext("notes.txt"), "");
        let png = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0];
        assert!(background_magic_ok(&png, "png"));
        assert!(!background_magic_ok(&png, "jpg"));
        assert!(background_magic_ok(&[0, 0, 0, 0x18, b'f', b't', b'y', b'p', b'm', b'p', b'4', b'2'], "mp4"));
    }

    #[test]
    fn presets_resolve_to_inclusive_ranges() {
        let app = app();
        let today = time::today();

        let r = resolve_range(&app, &request(&[("range", "today")]));
        assert_eq!(r.from, today);
        assert_eq!(r.to, today);
        assert_eq!(r.label, "Today");

        let r = resolve_range(&app, &request(&[("range", "7d")]));
        assert_eq!(r.to, today);
        assert_eq!(r.from, time::add_days(&today, -6));
        assert_eq!(time::days_between(&r.from, &r.to), 7);

        let r = resolve_range(&app, &request(&[("range", "30d")]));
        assert_eq!(time::days_between(&r.from, &r.to), 30);

        let r = resolve_range(&app, &request(&[]));
        assert_eq!(r.label, "Last 30 days", "no range means the default");

        let r = resolve_range(&app, &request(&[("range", "all")]));
        assert_eq!(r.from, "2000-01-01", "empty database still yields a window");
        assert_eq!(r.to, today);
    }

    #[test]
    fn custom_ranges_are_used_verbatim_and_validated() {
        let app = app();
        let r = resolve_range(
            &app,
            &request(&[("range", "custom"), ("from", "2026-01-05"), ("to", "2026-02-04")]),
        );
        assert_eq!(r.from, "2026-01-05");
        assert_eq!(r.to, "2026-02-04");
        assert_eq!(r.label, "2026-01-05 to 2026-02-04");

        // Half-specified custom ranges fall back instead of querying nothing.
        let r = resolve_range(&app, &request(&[("range", "custom"), ("from", "2026-01-05")]));
        assert_eq!(r.label, "Custom");
        assert_eq!(time::days_between(&r.from, &r.to), 30);
    }

    #[test]
    fn filters_map_to_columns() {
        let app = app();
        let range = resolve_range(&app, &request(&[]));
        let q = query_from(
            &request(&[("agent", "opencode"), ("model", "claude-sonnet-4-5"), ("project", "tokglass")]),
            &range,
        );
        assert_eq!(q.source, "opencode", "the UI calls it agent, the store calls it source");
        assert_eq!(q.model, "claude-sonnet-4-5");
        assert_eq!(q.project, "tokglass");
        assert_eq!(q.provider, "");
    }

    #[test]
    fn export_names_cannot_escape_the_export_folder() {
        assert!(safe_export_name("tokglass-2026-12-22-101500.mp4"));
        assert!(safe_export_name("tokglass-rank-1.gif"));
        assert!(safe_export_name("frame.png"));
        assert!(!safe_export_name("../../secrets.mp4"));
        assert!(!safe_export_name("..\\..\\secrets.mp4"));
        assert!(!safe_export_name("evil.exe"));
        assert!(!safe_export_name("no-extension"));
        assert!(!safe_export_name(""));
        assert!(!safe_export_name("has space.mp4"));
        assert!(!safe_export_name(&"a".repeat(200)));
    }

    #[test]
    fn empty_store_reports_zero_not_failure() {
        let app = app();
        let res = bootstrap(&app);
        assert_eq!(res.status, 200);
        let body: Value = serde_json::from_slice(&res.body).expect("json");
        assert_eq!(body["empty"], true);
        assert_eq!(body["rows"], 0);
        assert_eq!(body["counts"]["sessions"], 0);
        assert!(body["agents"].as_array().unwrap().len() >= 15);
        assert!(body["facets"]["models"].as_array().unwrap().is_empty());
    }

    #[test]
    fn status_route_is_json_even_when_idle() {
        let app = app();
        let res = route(&app, &request(&[("range", "30d")]));
        // /api/v1/overview on an empty store must still be a valid payload.
        assert_eq!(res.status, 200);
        let body: Value = serde_json::from_slice(&res.body).expect("json");
        assert_eq!(body["totals"]["total"], 0);
        assert_eq!(body["days"].as_array().unwrap().len(), 0);
    }

    #[test]
    fn unknown_api_paths_404_but_pages_fall_back_to_the_shell() {
        let app = app();
        let mut req = request(&[]);
        req.path = "/api/v1/nope".into();
        assert_eq!(route(&app, &req).status, 404);

        req.path = "/analytics".into();
        let res = route(&app, &req);
        assert_eq!(res.status, 200, "client routes serve index.html");
        assert!(res.content_type.starts_with("text/html"));
    }

    #[test]
    fn legacy_card_is_served_byte_identical() {
        let app = app();
        let mut req = request(&[]);
        req.path = "/legacy/card".into();
        let res = route(&app, &req);
        assert_eq!(res.status, 200);
        assert_eq!(res.body, app.legacy_html.as_bytes(), "Rank/Video page must not be altered");
        assert!(app.legacy_html.contains("tab-rank"));
    }
}
