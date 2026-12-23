//! One TokGlass per user session.
//!
//! A named Win32 mutex claims the slot. The owner writes its loopback URL to
//! `%LOCALAPPDATA%\TokGlass\desktop-url.txt`; a second launch reads that file
//! and asks the running window to come forward instead of starting a second
//! tracker. If the owner is still booting (no URL yet) the second launch waits
//! briefly, then gives up with a notice rather than opening a duplicate.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

#[cfg(windows)]
const MUTEX_NAME: &str = "Local\\TokGlass.SingleInstance";

/// Held for the whole process lifetime. Dropping it does not release the mutex
/// (the process exit does), which is exactly what we want.
pub struct Claim {
    #[allow(dead_code)]
    handle: isize,
}

pub fn claim() -> Option<Claim> {
    #[cfg(windows)]
    {
        let (handle, already) = create_mutex(MUTEX_NAME);
        if already {
            return None;
        }
        if handle == 0 {
            // Without a mutex we cannot promise a single instance; starting is
            // still better than refusing to launch.
            return Some(Claim { handle: 0 });
        }
        Some(Claim { handle })
    }
    #[cfg(not(windows))]
    {
        Some(Claim { handle: 0 })
    }
}

#[cfg(windows)]
fn create_mutex(name: &str) -> (isize, bool) {
    use std::os::windows::ffi::OsStrExt;

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateMutexW(attrs: *mut core::ffi::c_void, owner: i32, name: *const u16) -> isize;
        fn GetLastError() -> u32;
    }

    let wide: Vec<u16> = std::ffi::OsStr::new(name)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let handle = unsafe { CreateMutexW(std::ptr::null_mut(), 0, wide.as_ptr()) };
    // ERROR_ALREADY_EXISTS: another process owns this name.
    let already = handle != 0 && unsafe { GetLastError() } == 183;
    (handle, already)
}

fn url_file() -> std::path::PathBuf {
    crate::paths::app_data().join("desktop-url.txt")
}

/// Called by the owner once its HTTP server is listening.
pub fn write_url(port: u16) {
    let url = format!("http://127.0.0.1:{port}/");
    let path = url_file();
    // Write beside the target and rename, so a reader never sees half a URL.
    let temp = path.with_extension("tmp");
    if std::fs::write(&temp, url.as_bytes()).is_ok() {
        let _ = std::fs::rename(&temp, &path);
    }
}

pub fn read_url() -> Option<String> {
    let text = std::fs::read_to_string(url_file()).ok()?;
    let url = text.trim().to_string();
    if url.starts_with("http://127.0.0.1:") {
        Some(url)
    } else {
        None
    }
}

fn address(url: &str) -> Option<SocketAddr> {
    let rest = url.strip_prefix("http://")?;
    let host = rest.split('/').next()?;
    host.parse().ok()
}

/// Ask the running instance to show its window. Returns true if the request
/// reached a live loopback server.
pub fn show_existing() -> bool {
    let Some(url) = read_url() else { return false };
    let Some(addr) = address(&url) else { return false };
    for _ in 0..16 {
        if ping_show(&addr) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    false
}

fn ping_show(addr: &SocketAddr) -> bool {
    let Ok(mut stream) = TcpStream::connect_timeout(addr, Duration::from_millis(700)) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_millis(800)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(800)));
    let request = "POST /api/v1/window?action=show HTTP/1.1\r\n\
                   Host: 127.0.0.1\r\n\
                   Content-Length: 0\r\n\
                   Connection: close\r\n\r\n";
    if stream.write_all(request.as_bytes()).is_err() {
        return false;
    }
    let mut reply = [0u8; 32];
    let _ = stream.read(&mut reply);
    true
}

#[cfg(windows)]
pub fn already_running_notice() {
    #[link(name = "user32")]
    extern "system" {
        fn MessageBoxW(
            owner: *mut core::ffi::c_void,
            text: *const u16,
            caption: *const u16,
            kind: u32,
        ) -> i32;
    }
    let wide = |s: &str| -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    };
    let text = wide("TokGlass is already running, but its window could not be brought forward. Open it from the tray icon.");
    let caption = wide("TokGlass");
    unsafe {
        MessageBoxW(std::ptr::null_mut(), text.as_ptr(), caption.as_ptr(), 0x40);
    }
}

#[cfg(not(windows))]
pub fn already_running_notice() {}
