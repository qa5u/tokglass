//! ffmpeg plumbing for the card exports, with the same arguments the original
//! server used so the produced GIF/MP4 are unchanged.

use serde_json::{json, Value};
use std::path::PathBuf;
use std::process::{Command, Stdio};

pub fn find_ffmpeg() -> Option<PathBuf> {
    let local = crate::paths::home().join("bin").join("ffmpeg.exe");
    if local.exists() {
        return Some(local);
    }
    let path = std::env::var("PATH").unwrap_or_default();
    for dir in path.split(';') {
        let dir = dir.trim().trim_matches('"');
        if dir.is_empty() {
            continue;
        }
        let candidate = PathBuf::from(dir).join("ffmpeg.exe");
        if candidate.exists() {
            return Some(candidate);
        }
    }
    None
}

fn run(ffmpeg: &PathBuf, args: &[String]) -> Result<(), String> {
    let out = Command::new(ffmpeg)
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::piped())
        .stdout(Stdio::null())
        .creation_flags_no_window()
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        return Ok(());
    }
    let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
    let tail: String = err.chars().rev().take(400).collect::<String>().chars().rev().collect();
    Err(format!("ffmpeg failed: {tail}"))
}

trait NoWindow {
    fn creation_flags_no_window(&mut self) -> &mut Self;
}

#[cfg(windows)]
impl NoWindow for Command {
    fn creation_flags_no_window(&mut self) -> &mut Self {
        use std::os::windows::process::CommandExt;
        self.creation_flags(0x0800_0000) // CREATE_NO_WINDOW
    }
}

#[cfg(not(windows))]
impl NoWindow for Command {
    fn creation_flags_no_window(&mut self) -> &mut Self {
        self
    }
}

/// Render frames -> final GIF or MP4, exactly like the original server.
pub fn encode(dir: &PathBuf, frames: i64, format: &str, fps: i64, kind: &str) -> Result<Value, String> {
    let Some(ffmpeg) = find_ffmpeg() else {
        return Err("ffmpeg not found on PATH".into());
    };
    let extension = if format == "gif" { "gif" } else { "mp4" };
    let prefix = match kind {
        "rank" => "tokglass-rank",
        "rankup" => "tokglass-rank-up",
        _ => "tokglass",
    };
    let stamp = chrono::Local::now().format("%Y-%m-%d-%H%M%S");
    let name = format!("{prefix}-{stamp}.{extension}");
    let out_path = crate::paths::export_dir().join(&name);
    let input = dir.join("f-%05d.png");

    let scale = "scale=trunc(iw/2)*2:trunc(ih/2)*2";
    let filter = if format == "gif" {
        format!("fps={fps},scale=600:-2:flags=lanczos,split[a][b];[a]palettegen=max_colors=128:stats_mode=diff[p];[b][p]paletteuse=dither=bayer:bayer_scale=4")
    } else {
        scale.to_string()
    };

    let mut args: Vec<String> = vec![
        "-y".into(),
        "-hide_banner".into(),
        "-loglevel".into(),
        "error".into(),
        "-framerate".into(),
        fps.to_string(),
        "-i".into(),
        input.to_string_lossy().to_string(),
        "-vf".into(),
        filter,
    ];
    if format == "gif" {
        args.push("-loop".into());
        args.push("0".into());
    } else {
        for a in ["-c:v", "libx264", "-preset", "medium", "-crf", "18", "-pix_fmt", "yuv420p"] {
            args.push(a.into());
        }
        args.push("-r".into());
        args.push(fps.to_string());
        args.push("-movflags".into());
        args.push("+faststart".into());
    }
    args.push(out_path.to_string_lossy().to_string());

    run(&ffmpeg, &args)?;
    Ok(json!({
        "ok": true,
        "name": name,
        "frames": frames,
        "url": format!("/api/export/file?name={}", crate::http::urlencode(&name)),
    }))
}

/// A GIF or animated WebP cannot be seeked; turn it into a short looping MP4 so
/// the card has one code path for preview, seeking and export.
pub fn convert_animated(input: &[u8]) -> Result<Vec<u8>, String> {
    if input.len() < 32 {
        return Err("empty file".into());
    }
    let Some(ffmpeg) = find_ffmpeg() else {
        return Err("ffmpeg not found on PATH".into());
    };
    let dir = std::env::temp_dir().join("tokglass-bg");
    let _ = std::fs::create_dir_all(&dir);
    let id = format!("{:x}", crate::time::now_ms());
    let src = dir.join(format!("{id}.img"));
    let dst = dir.join(format!("{id}.mp4"));
    std::fs::write(&src, input).map_err(|e| e.to_string())?;

    let args: Vec<String> = vec![
        "-y".into(),
        "-hide_banner".into(),
        "-loglevel".into(),
        "error".into(),
        "-stream_loop".into(),
        "-1".into(),
        "-i".into(),
        src.to_string_lossy().to_string(),
        "-t".into(),
        "7".into(),
        "-vf".into(),
        "fps=30,scale=trunc(iw/2)*2:trunc(ih/2)*2".into(),
        "-c:v".into(),
        "libx264".into(),
        "-preset".into(),
        "veryfast".into(),
        "-crf".into(),
        "20".into(),
        "-pix_fmt".into(),
        "yuv420p".into(),
        "-movflags".into(),
        "+faststart".into(),
        dst.to_string_lossy().to_string(),
    ];
    let result = run(&ffmpeg, &args);
    let out = result.and_then(|_| std::fs::read(&dst).map_err(|e| e.to_string()));
    let _ = std::fs::remove_file(&src);
    let _ = std::fs::remove_file(&dst);
    out
}
