# TokGlass desktop (v2.1)

A Windows desktop build of TokGlass: the same tracker, the same SQLite history,
the same Rank and Video Maker pages, wrapped in a Tauri v2 shell with a full
analytics interface. Panels are matte surfaces; the window background is yours
to set (colour, image, GIF or video) and runs edge to edge behind the sidebar.

```
desktop/
  src-tauri/            Rust host: engine, store, HTTP, Tauri window, tray
    src/
      main.rs           process entry, window, tray, headless --scan
      instance.rs       named mutex, owner URL file, show the running window
      update.rs         GitHub release check, background download, installer
      api.rs            every HTTP route and payload
      http.rs           loopback HTTP/1.1 server (std only, Range aware)
      store.rs          SQLite schema, upserts, aggregates (schema unchanged)
      scan/             provider adapters + the universal reader
      agents.rs         the agent registry (37 entries)
      pricing.rs        local cost estimation + pricing.json overrides
      settings.rs       preferences, per-user Run key, background + update fields
      perf.rs           process memory (psapi)
      export.rs         ffmpeg encoding with the original arguments
  ui/                   dependency-free ES modules: no framework, no bundler
    index.html          shell + backdrop layer
    style.css           design system: matte surfaces, one accent ramp
    app.js              router + every screen
    backdrop.js         colour / image / GIF / video window background
    charts.js           canvas charts
    icons.js            one 24px stroke icon set (no emoji)
  guards/
    protected.sha256    SHA-256 baseline of the protected engine files
    verify.ps1          compare them against the baseline
  tools/
    measure.ps1         real RSS / CPU / scan timing, not estimates
  brand/                icon source (SVG + headless render) and ICO packer
```

## Build

The toolchain here is **stable Rust on `x86_64-pc-windows-gnu`** with a portable
MinGW-w64, because this machine has no MSVC or Windows SDK and no admin rights.

```powershell
$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:TEMP\tg-rust\mingw\mingw64\bin;$env:PATH"
cd desktop\src-tauri
cargo build --release
```

`target\release\TokGlass.exe` runs on its own: no dev server, no Node, no .NET.

## How it runs

* One process. `TokGlass.exe` owns the SQLite store, scans in a background
  thread, and runs a loopback HTTP server on an ephemeral port.
* One instance. A named Win32 mutex is claimed before the store opens; the
  owner writes `%LOCALAPPDATA%\TokGlass\desktop-url.txt`, and a second launch
  POSTs `window?action=show` to that URL instead of starting another tracker.
  `--scan` and `--version` skip the lock.
* Updates. A timer checks the latest public GitHub release (startup, then every
  six hours), downloads a newer setup exe into `%TEMP%` when `auto_update` is
  on, and exposes it at `/api/v1/update`. Installing opens the NSIS installer
  after the app quits; nothing runs silently.* The window is a Tauri WebView2 window pointed at `http://127.0.0.1:<port>/`.
  The frontend is a plain web page, so the same UI opens in a browser for
  debugging without changing a line. The six UI files are also compiled into the
  binary, so a build runs even with no `ui` folder next to it.
* Window controls (minimise, maximise, close, tray) go through
  `/api/v1/window`, and dragging uses the native `data-tauri-drag-region`.
* `--scan` runs a headless import and writes JSON (`--out <path>`, or
  `%LOCALAPPDATA%\TokGlass\last-scan.json`). `--version` prints the version.
* On Windows the exe needs `WebView2Loader.dll` beside it (Tauri copies it into
  `target\release` and the installer ships it). Everything else is static.

## Design: matte panels, one real backdrop

There is no fake refraction and no blur on data panels. A single backdrop layer
sits under the whole window, including the sidebar:

* **colour** — five dark presets plus any `#rrggbb` from the colour picker;
* **image / GIF** — PNG, JPG, WebP or GIF up to 48 MB;
* **video** — MP4 or WebM up to 48 MB, muted, looped, played only while the
  window is visible.

Panels use a high-opacity matte fill (`rgba(20,20,27,.76)`, raised to `.91` over
media) and a hairline border. Only overlays — the session drawer and toasts —
use real backdrop blur, because those need to occlude content. The left and top
edges get a soft scrim so sidebar type stays readable over a bright wallpaper,
and the Dim slider (0–90%) controls a full-window black scrim.

Files live in `%LOCALAPPDATA%\TokGlass\background.<ext>`; a new upload replaces
the old file, so trying wallpapers does not grow the folder. Video is served
with HTTP Range (`206 Partial Content`), so seeking and looping do not read the
whole file.

API: `POST /api/v1/background?ext=…` (raw bytes), `GET /api/v1/background`
(Range), `POST /api/v1/background/clear`. Settings fields: `bg_kind`,
`bg_color`, `bg_dim`, `bg_file`, `bg_rev`.

## Scanning: automatic and incremental

The app rescans on its own (default every 3 minutes; 1, 2, 3, 5, 10, 30 or 60
in Settings). The automatic path only reads files that changed:

* OpenCode — read-only SQLite, `time_updated` cursor, one row at a time.
* Claude Code — JSONL transcripts, streamed line by line from the last complete
  newline, with the byte cursor stored per file.
* Codex CLI — rollout files, cumulative `token_count` events stored as per-turn
  deltas.
* Everything else — the universal reader, streamed from the last complete line;
  line numbers are cached so row ids stay stable across resumes.

Measured on this machine (41.5k rows): automatic/incremental scan peak
**16 MB** in the scan process, **~0.5 s** scan, **0.7 s** wall including
process start. A one-off `--force` re-read of every log peaks at **109 MB** and
takes **42 s**; it only happens when you choose "Reimport everything".

While the window is visible the UI polls a tiny status payload every 15 s and
redraws the current page in place when a scan added rows (scroll position kept,
skipped while typing, in a drawer, or on Rank / Video Maker). When the window is
hidden, polling and background video stop.

## Calendar

Calendar is a month grid, one square per day. Each day shows its token count and
cost, and the square turns green with spend. The curve is `sqrt(tokens / 1B)`,
so the low end is easy to reach: **25M is already a clear green step**, and
1B+ fills the box. Cells stay matte at rest, lift on hover, mark today with an
accent ring and the month's peak with a dot.

`GET /api/v1/calendar?month=YYYY-MM` returns every day in the month (zeros
included), the month's totals, active and green-day counts, the peak day, and
the previous month's totals for comparison. Nothing is recomputed in the UI.

## Rank and Video Maker

The Rank card is the original canvas card, embedded with `include_str!` and
served at `/legacy/card` on the same origin. Two deliberate changes were made:

* **Worldwide percentile.** Each tier now shows a fictional-but-plausible
  "top X% worldwide": Wanderer 60%, Shade 25%, Wraith 10%, Phantom 1%,
  Sovereign **0.5%**. The card's pill reads "Top X% worldwide" and the tier
  ladder carries the same percentages. Export layout is unchanged.
* **GIF/PNG download fix** in the original .NET host: its download allowlist
  only accepted `.mp4`, so finished GIF and PNG exports returned `400 bad name`
  even though the file existed. It now accepts `.mp4`, `.gif` and `.png`.

Video Maker is untouched. `desktop/guards/verify.ps1` still checks every
protected file; the baseline was re-recorded for `Card/tokglass.html` and
`Server/CardServer.cs` after those two changes, and every other protected file
is byte-identical to the pre-work baseline.

## Data

* `%LOCALAPPDATA%\TokGlass\cache.db` — the store. Same schema and same row ids as
  the .NET tracker, so existing history is reused rather than re-imported.
* `%LOCALAPPDATA%\TokGlass\settings.json` — preferences.
* `%LOCALAPPDATA%\TokGlass\pricing.json` — optional rate overrides.
* `%LOCALAPPDATA%\TokGlass\background.*` — the current window background.
* `%USERPROFILE%\Pictures\TokGlass` — exports.

No prompts, responses, code or credentials are read or stored. Only token
counts, model names, timestamps, session ids and project folder names.

## Privacy

Local only. No account, no upload, no telemetry. The single outbound request is
the GitHub release check (`api.github.com`, only while "Check automatically" is
on). No launch hooks are installed for any agent, so there is nothing to
uninstall. The only registry write is the optional per-user `Run` entry when
"Start with Windows" is enabled.

## Installing and launching

The NSIS installer is per-user (no admin prompt):

```
desktop\src-tauri\target\release\bundle\nsis\TokGlass_2.1.1_x64-setup.exe
```

For a no-install launch, the build also lives in
`%LOCALAPPDATA%\TokGlass\desktop\` (`TokGlass.exe` + `WebView2Loader.dll`) with a
`TokGlass` shortcut on the Desktop. The dashboard is compiled in, so no `ui`
folder is needed beside the exe.

## Measuring it

```powershell
powershell -File desktop\tools\measure.ps1 -Seconds 15
powershell -File desktop\tools\measure.ps1 -Launch -Cold     # cold import timing
powershell -File desktop\tools\window-test.ps1               # tray, restore, quit
powershell -File desktop\tools\smoke.ps1 -Stop               # API + screenshot
```

The measurement script counts the host process **and** every WebView2 process
that belongs to it, so the number it prints is the one Task Manager would show.

Measured here (41.5k rows, 6.65B tokens):

* launch to first response **2.4–3.5 s**
* host **~38 MB** working set / **16 MB** private with a 12.9 MB wallpaper; **34 MB** on a plain background
* WebView2 **6 processes / ~340–405 MB** (Chromium's fixed cost, wallpaper-dependent)
* total app **~380–441 MB** while open; the host is a tenth of it
* idle CPU **1.2–1.4%** of one core; **0.2–0.4%** when hidden to the tray
* incremental scan **~0.5 s**, peak **16 MB**; full re-read **42 s**, peak **109 MB**
* background video pauses when the window is hidden
