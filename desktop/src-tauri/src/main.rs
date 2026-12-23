#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod agents;
mod api;
mod export;
mod http;
mod instance;
mod model;
mod paths;
mod perf;
mod pricing;
mod scan;
mod settings;
mod store;
mod time;
mod update;
mod widgets;

use api::{App, WindowAction};
use pricing::Pricing;
use settings::Settings;
use std::sync::Arc;
use store::Store;
use tauri::Manager;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--version" || a == "-v") {
        attach_console();
        println!("tokglass {}", api::VERSION);
        return;
    }
    if args.iter().any(|a| a == "--headless" || a == "--scan") {
        attach_console();
        headless(&args);
        return;
    }
    // One tracker per user session. The second launch asks the first window to
    // come forward; it never opens a second store or server.
    let _instance = match instance::claim() {
        Some(claim) => claim,
        None => {
            if instance::show_existing() {
                return;
            }
            // The owner may have exited between the claim and the URL read.
            match instance::claim() {
                Some(claim) => claim,
                None => {
                    instance::show_existing();
                    instance::already_running_notice();
                    return;
                }
            }
        }
    };
    run_ui();
}

#[cfg(windows)]
fn attach_console() {
    #[link(name = "kernel32")]
    extern "system" {
        fn AttachConsole(dw_process_id: u32) -> i32;
    }
    unsafe {
        AttachConsole(0xFFFF_FFFF);
    }
}

#[cfg(not(windows))]
fn attach_console() {}

fn open_store() -> Store {
    let path = paths::cache_db();
    match Store::open(&path) {
        Ok(store) => store,
        Err(err) => {
            eprintln!("TokGlass cannot open {}: {err}", path.display());
            std::process::exit(2);
        }
    }
}

fn load_pricing() -> Pricing {
    let mut pricing = Pricing::new();
    pricing.load_overrides(&paths::pricing_file());
    pricing
}

fn headless(args: &[String]) {
    let force = args.iter().any(|a| a == "--force");
    let store = open_store();
    let pricing = load_pricing();
    let report = scan::scan_all(&store, &pricing, force);
    let totals = store.totals(&model::Query {
        from: "2000-01-01".into(),
        to: "2999-12-31".into(),
        ..Default::default()
    });
    let payload = serde_json::json!({
        "rows_touched": report.rows,
        "scan_ms": report.ms,
        "cold": report.cold,
        "sources": report.sources.iter().map(|s| serde_json::json!({
            "id": s.id, "name": s.name, "detected": s.detected,
            "supported": s.supported,
            "rows": s.rows, "ms": s.ms, "error": s.error, "location": s.location
        })).collect::<Vec<_>>(),
        "count": store.count(),
        "totals": {
            "input": totals.input, "output": totals.output, "reasoning": totals.reasoning,
            "cache_read": totals.cache_read, "cache_write": totals.cache_write,
            "total": totals.total(), "cost": totals.cost,
            "messages": totals.messages, "sessions": totals.sessions
        }
    });
    let text = serde_json::to_string_pretty(&payload).unwrap_or_default();
    println!("{text}");
    let out = args
        .iter()
        .position(|a| a == "--out")
        .and_then(|pos| args.get(pos + 1).cloned());
    match out {
        Some(path) => {
            let _ = std::fs::write(path, &text);
        }
        None => {
            // With no console attached (a GUI-subsystem binary), the report is
            // still available on disk rather than vanishing.
            let _ = std::fs::write(paths::app_data().join("last-scan.json"), &text);
        }
    }
}

fn run_ui() {
    let store = open_store();
    let pricing = load_pricing();
    let settings = Settings::load(&paths::settings_file());
    let state = Arc::new(App::new(store, pricing, settings));
    state.bind();

    let handler = {
        let state = state.clone();
        Arc::new(move |req: &http::Request| api::route(&state, req))
    };
    let (_listener, port) = match http::serve(handler) {
        Ok(v) => v,
        Err(err) => {
            eprintln!("TokGlass cannot start its local server: {err}");
            std::process::exit(3);
        }
    };
    let url = format!("http://127.0.0.1:{port}/");
    // A second launch reads this to find the running window.
    instance::write_url(port);

    // WebView2 does not always report a natively hidden window as
    // `document.hidden`, so tell the page directly. The renderer stops drawing
    // and the GPU surface can be reclaimed while the app sits in the tray.
    fn set_rendering(win: &tauri::WebviewWindow, on: bool) {
        let event = if on { "tg-native-shown" } else { "tg-native-hidden" };
        let _ = win.eval(&format!("window.dispatchEvent(new Event('{event}'))"));
    }
    fn hide_window(win: &tauri::WebviewWindow) {
        set_rendering(win, false);
        let _ = win.hide();
    }
    fn show_window(win: &tauri::WebviewWindow) {
        let _ = win.show();
        let _ = win.unminimize();
        let _ = win.set_focus();
        #[cfg(windows)]
        apply_taskbar_icons(win);
        set_rendering(win, true);
    }

    /// The window icon is also handed to the taskbar, and some shells draw it
    /// into a 24px slot without scaling, which crops anything bigger. Load the
    /// icon resource at exactly 24px and use it for every window slot.
    #[cfg(windows)]
    fn apply_taskbar_icons(win: &tauri::WebviewWindow) {
        #[link(name = "user32")]
        extern "system" {
            fn SendMessageW(hwnd: isize, msg: u32, wparam: usize, lparam: isize) -> isize;
            fn SetClassLongPtrW(hwnd: isize, index: i32, value: isize) -> isize;
            fn LoadImageW(
                instance: isize,
                name: *const u16,
                kind: u32,
                cx: i32,
                cy: i32,
                flags: u32,
            ) -> isize;
        }
        #[link(name = "kernel32")]
        extern "system" {
            fn GetModuleHandleW(name: *const u16) -> isize;
        }

        let Ok(hwnd) = win.hwnd() else { return };
        let instance = unsafe { GetModuleHandleW(std::ptr::null()) };
        // 24px is what the taskbar button shows at 100% scaling; small shells
        // that scale down from this look fine, and none of them crop it.
        let icon = unsafe {
            LoadImageW(
                instance,
                32512usize as *const u16, // the bundled icon resource
                1,                        // IMAGE_ICON
                24,
                24,
                0,
            )
        };
        unsafe {
            if icon != 0 {
                SendMessageW(hwnd.0 as isize, 0x0080, 0, icon); // ICON_SMALL
                SendMessageW(hwnd.0 as isize, 0x0080, 2, icon); // ICON_SMALL2
                SendMessageW(hwnd.0 as isize, 0x0080, 1, icon); // ICON_BIG
                // Some shells ask the window class rather than the window.
                SetClassLongPtrW(hwnd.0 as isize, -14, icon); // GCLP_HICON
                SetClassLongPtrW(hwnd.0 as isize, -34, icon); // GCLP_HICONSM
            }
        }
    }

    let builder_state = state.clone();
    let event_state = state.clone();

    tauri::Builder::default()
        .setup(move |app| {
            let handle = app.handle().clone();

            // Window controls are driven over the loopback API, so the frontend
            // stays a plain web page with no IPC dependency.
            let window_handle = handle.clone();
            let close_state = builder_state.clone();
            if let Ok(mut slot) = builder_state.window.lock() {
                *slot = Some(Box::new(move |action: WindowAction| {
                    let Some(win) = window_handle.get_webview_window("main") else { return };
                    match action {
                        WindowAction::Minimize => {
                            let _ = win.minimize();
                        }
                        WindowAction::ToggleMaximize => {
                            if win.is_maximized().unwrap_or(false) {
                                let _ = win.unmaximize();
                            } else {
                                let _ = win.maximize();
                            }
                        }
                        WindowAction::Close => {
                            let to_tray = close_state
                                .settings
                                .read()
                                .map(|s| s.close_to_tray)
                                .unwrap_or(true);
                            if to_tray {
                                hide_window(&win);
                            } else {
                                let _ = win.close();
                            }
                        }
                        WindowAction::Drag => {
                            let _ = win.start_dragging();
                        }
                        WindowAction::Quit => {
                            window_handle.exit(0);
                        }
                        WindowAction::Show => {
                            show_window(&win);
                        }
                        WindowAction::Hide => {
                            hide_window(&win);
                        }
                    }
                }));
            }

            let parsed = url.parse()?;
            let window = tauri::WebviewWindowBuilder::new(app, "main", tauri::WebviewUrl::External(parsed))
                .title("TokGlass")
                .inner_size(1380.0, 880.0)
                .min_inner_size(1040.0, 700.0)
                .decorations(false)
                .shadow(true)
                .resizable(true)
                // A 24px window icon: that is the size the taskbar button
                // draws. Handing it the 256px default made some shells clip it.
                .icon(tauri::image::Image::from_bytes(include_bytes!("../icons/icon-24.png"))?)?
                .visible(false)
                .center()
                .on_page_load(|window, _| {
                    let _ = window.show();
                    let _ = window.set_focus();
                    // Showing the window can re-apply the icon Tauri stored, so
                    // fix the taskbar icons once it is actually on screen.
                    #[cfg(windows)]
                    apply_taskbar_icons(&window);
                })
                .build()?;

            #[cfg(windows)]
            apply_taskbar_icons(&window);

            // Widgets need the window system; hand the state a handle, then put
            // back whatever the user had open last time.
            builder_state.set_handle(app.handle().clone());
            {
                let widgets_state = builder_state.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(1500));
                    crate::widgets::restore(&widgets_state);
                });
            }

            // Never leave the user with an invisible window if the first page
            // load is slow: show it anyway a moment later.
            let fallback = window.clone();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(3000));
                if !fallback.is_visible().unwrap_or(true) {
                    let _ = fallback.show();
                }
            });

            // Tray: open, scan, quit.
            //
            // The notification area only shows 16px icons, so feed it the
            // 16px render; the 32px window icon gets cropped there.
            let tray_icon = tauri::image::Image::from_bytes(include_bytes!("../icons/tray-16.png"))
                .ok()
                .or_else(|| app.default_window_icon().cloned());
            if let Some(icon) = tray_icon {
                use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
                use tauri::tray::{TrayIconBuilder, TrayIconEvent};

                let open = MenuItem::with_id(app, "open", "Open TokGlass", true, None::<&str>)?;
                let scan = MenuItem::with_id(app, "scan", "Scan now", true, None::<&str>)?;
                let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
                let menu = Menu::with_items(
                    app,
                    &[&open, &scan, &PredefinedMenuItem::separator(app)?, &quit],
                )?;

                let tray_state = builder_state.clone();
                let tray_handle = handle.clone();
                let tray_view = handle.clone();
                TrayIconBuilder::with_id("main")
                    .icon(icon)
                    .tooltip("TokGlass")
                    .menu(&menu)
                    .on_menu_event(move |_app, event| match event.id().as_ref() {
                        "open" => {
                            if let Some(win) = tray_handle.get_webview_window("main") {
                                show_window(&win);
                            }
                        }
                        "scan" => tray_state.start_scan(true),
                        "quit" => tray_handle.exit(0),
                        _ => {}
                    })
                    .on_tray_icon_event(move |_tray, event| {
                        if let TrayIconEvent::Click { button, .. } = event {
                            if button == tauri::tray::MouseButton::Left {
                                if let Some(win) = tray_view.get_webview_window("main") {
                                    show_window(&win);
                                }
                            }
                        }
                    })
                    .build(app)?;
            }

            builder_state.start_scan(false);

            // GitHub release check. Quiet by default, once at startup and then
            // every six hours; the check itself runs on a worker thread.
            let update_state = builder_state.clone();
            std::thread::Builder::new()
                .name("tokglass-update-timer".into())
                .spawn(move || {
                    std::thread::sleep(std::time::Duration::from_secs(12));
                    loop {
                        let auto = update_state
                            .settings
                            .read()
                            .map(|s| s.auto_update)
                            .unwrap_or(true);
                        let due = update_state.update.lock().map(|s| {
                            s.checked_at == 0
                                || time::now_ms() - s.checked_at > 6 * 60 * 60 * 1000
                        }).unwrap_or(true);
                        if auto && due {
                            update_state.start_update_check();
                        }
                        std::thread::sleep(std::time::Duration::from_secs(30 * 60));
                    }
                })
                .ok();

            // Background refresh. A 20 s tick decides whether the configured
            // interval has elapsed; nothing polls the file system when idle.
            let timer_state = builder_state.clone();
            std::thread::Builder::new()
                .name("tokglass-auto".into())
                .spawn(move || loop {
                    std::thread::sleep(std::time::Duration::from_secs(20));
                    let minutes = timer_state
                        .settings
                        .read()
                        .map(|s| s.auto_scan_minutes)
                        .unwrap_or(5)
                        .max(1) as i64;
                    let last = timer_state.last_scan_at.load(std::sync::atomic::Ordering::SeqCst);
                    let now = time::now_ms();
                    let due = if last == 0 { true } else { now - last >= minutes * 60_000 };
                    if due {
                        timer_state.start_scan(false);
                    }
                })
                .ok();

            Ok(())
        })
        .on_window_event(move |window, event| {
            // Widget windows are independent: they close for real, and every
            // move is remembered so the next launch puts them back.
            if window.label().starts_with("w-") {
                if let tauri::WindowEvent::Moved(pos) = event {
                    crate::widgets::remember_position(&event_state, window.label(), pos.x, pos.y);
                }
                return;
            }
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                let to_tray = event_state
                    .settings
                    .read()
                    .map(|s| s.close_to_tray)
                    .unwrap_or(true);
                if to_tray {
                    api.prevent_close();
                    // Same pause as the in-app close button: a tray-resident app
                    // must not keep a render loop alive.
                    if let Some(webview) = window.app_handle().get_webview_window("main") {
                        set_rendering(&webview, false);
                    }
                    let _ = window.hide();
                }
            }
        })
        .run(tauri::generate_context!())
        .expect("TokGlass failed to start");

    drop(state);
}
