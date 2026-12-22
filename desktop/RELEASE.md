# TokGlass 2.1 — release notes

TokGlass 2.1 adds the calendar, a real single-instance rule, and updates from
GitHub. It is still the same tracker underneath: your history is reused, not
re-imported. The SQLite schema and every row id are unchanged, so
`%LOCALAPPDATA%\TokGlass\cache.db` keeps working.

## New in 2.1

**A calendar you will actually open.** A month grid, one square per day, with
the spend printed inside each day and the whole square turning green as the day
gets bigger. The scale is deliberately easy at the low end: 25M tokens is
already a visible green step, and 1B+ fills the square. It uses a square-root
curve, so ordinary days are not crushed into one shade. Every month is a click
away, with best day, busiest week, daily average, active days and green-day
counts underneath. Today is outlined, the peak day is marked, and hovering a day
gives the exact tokens, cost and message count.

**Only one TokGlass.** A named Win32 mutex claims the instance and the owner
writes its loopback URL to `%LOCALAPPDATA%\TokGlass\desktop-url.txt`. Launching
the exe or the desktop shortcut again asks the running window to come forward
instead of opening a second tracker. If the first copy is still booting, the
second waits a moment, then shows a short notice rather than starting a
duplicate. `--scan` and `--version` deliberately skip the lock so headless work
still runs.

**Updates from GitHub.** Once at startup and then every six hours, the app asks
for the latest public release and compares versions. A newer release is
downloaded in the background to `%TEMP%`, checked for the `MZ` signature, and
offered in Settings with one Install button. Installing opens the normal NSIS
installer after TokGlass quits — nothing is executed silently. The only
outbound request is that release check, and it can be turned off with
"Check automatically". "Check now" still works with it off.

## 2.0 ground-up rebuild

**Your own backdrop, matte panels.** The window background can be a colour, an
image, an animated GIF or a looping MP4/WebM, filling the window edge to edge
including the sidebar. Data panels are flat, high-opacity surfaces with a
hairline border — no fake refraction, no blur on every card. Real blur is kept
for overlays only (the session drawer, toasts). A Dim slider (0–90%) keeps text
readable over bright wallpapers, with a soft left/top scrim behind the sidebar
and title bar. Uploads are validated by content, capped at 48 MB, and served
with HTTP Range so video seeking is cheap. The previous file is replaced on
every upload, so wallpapers do not accumulate.

**Automatic rescans that stay small.** The app scans on its own (default every
3 minutes, 1–60 in Settings) and only reads what changed: a `time_updated`
cursor for OpenCode, byte cursors for JSONL logs, streamed line by line instead
of loading a whole transcript. Measured on a 41.5k-row database: incremental
scan **0.5 s**, **16 MB** peak for the scan itself. A full forced
re-import (only via "Reimport everything") takes 42 s and peaks at 109 MB. While
the window is visible the UI polls status every 15 s and redraws the current page
in place when rows arrive, keeping the scroll position.

**GIF and PNG downloads fixed.** The original .NET host accepted only `.mp4`
names on `/api/export/file`, so finished GIF/PNG exports returned `400 bad name`
even though the file was on disk. The allowlist now covers `.mp4`, `.gif` and
`.png`; a 9.85 MB GIF downloads and decodes correctly.

**Rank percentile.** The card pill reads "Top X% worldwide" and the tier ladder
shows the same numbers: Wanderer 60%, Shade 25%, Wraith 10%, Phantom 1%,
Sovereign 0.5%. It is illustrative, not measured from a census. Exports keep the
same layout and animation.

**More agents, one engine.** The OpenCode reader is the same query as before, and
historical rows are untouched. Alongside it: a Claude Code transcript reader, a
Codex CLI rollout reader, and a universal reader for everything else that writes
token counts to JSON/JSONL. Claude Code, OpenCode and Codex are detected
automatically; 30+ more agents are registered and report honestly whether they
write a local log at all.

**Real analytics.** Overview, Analytics, Sessions, Models, Projects, AI Agents,
Detection Status, Rank, Video Maker, Settings. Every number comes from a SQL
aggregate over your own rows — no sample data, no invented trends.

**A proper Windows app.** Tauri v2 + Rust + WebView2. One host process, no
Electron, no dev server, no .NET runtime. Frameless window, native
resize/maximise/minimise, tray icon with Open / Scan now / Quit, close-to-tray,
optional start with Windows, and a loopback HTTP server.

## What is not read

Only token counts, model names, timestamps, session ids and project folder names.
No prompts, no responses, no source code, no credentials. Nothing leaves the
machine: no account, no upload, no telemetry. No hooks are installed into any
agent, so there is nothing to uninstall. The only registry write is the optional
per-user `Run` entry for start-with-Windows.

## Measured on this machine

Not estimates — these come from `desktop/tools/*.ps1` and headless scans on a
41.5k-row database (6.65B tokens, 100+ sessions, 9 models).

| What | Result |
| --- | --- |
| Launch to first API response | 2.4–3.5 s |
| Host process, idle, plain background | ~34 MB working set / ~14 MB private |
| Host process, wallpaper | 37.7 MB working set / 15.9 MB private |
| WebView2 processes, idle | 6 processes, 340–405 MB (wallpaper-dependent) |
| Total app, idle | 380–441 MB |
| CPU, window open and idle | 1.2–1.4% of one core |
| CPU, hidden to tray | 0.2–0.4% of one core |
| Incremental / automatic scan | ~0.5 s, 16 MB peak |
| Full re-read of every log | 42 s, 109 MB peak |
| GIF download | 9.85 MB, valid `GIF89a` |

The host is small; WebView2 is a Chromium runtime and its cost is roughly fixed
no matter how small the page is. Background video pauses when the window is
hidden, and the status poll stops too.

Exports were driven through the real window after the rebuild: MP4 6.02 s
800×1040 h264, GIF 9.5 MB, PNG 704 KB.

## Install or launch

Installer (per user, no admin prompt, Start menu entry):

```
desktop\src-tauri\target\release\bundle\nsis\TokGlass_2.1.1_x64-setup.exe
```

No-install launch: `%LOCALAPPDATA%\TokGlass\desktop\TokGlass.exe` plus
`WebView2Loader.dll` in the same folder, with a **TokGlass** shortcut on the
Desktop. The dashboard is compiled into the exe, so no `ui` folder is needed
beside it.

## Verify it yourself

```powershell
# protected files against the recorded baseline
powershell -File desktop\guards\verify.ps1

# launch, read the real API, screenshot
powershell -File desktop\tools\smoke.ps1

# window lifecycle: tray, restore, maximise, quit
powershell -File desktop\tools\window-test.ps1

# memory and CPU, host plus every WebView2 process
powershell -File desktop\tools\measure.ps1 -Seconds 15
```

The protected baseline was re-recorded for `src/TokGlass/Card/tokglass.html`
(percentile text) and `src/TokGlass/Server/CardServer.cs` (GIF/PNG download
allowlist). Every other protected file is byte-identical to the pre-work
baseline.
