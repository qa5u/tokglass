# tokglass

Token usage for every AI coding agent on your machine, drawn as a card you can post.

It reads the history the tools already keep on disk. No account, no API key, no
telemetry, nothing leaves the computer.

```
npm i -g tokglass
tokglass
```

## Install

**npm** — first run downloads the Windows build (about 35 MB) into
`%LOCALAPPDATA%\TokGlass\app`, indexes your history once, then opens the card.
Every start after that takes about a second.

**Without npm** — take `tokglass-win-x64.zip` from
[Releases](https://github.com/qa5u/tokglass/releases), unzip it anywhere, run
`TokGlass.exe`.

Windows 10/11 on x64. MP4 export needs ffmpeg on your PATH
(`winget install Gyan.FFmpeg`); everything else works without it.

## What it reads

Nothing to configure. If one of these is on the machine, its usage is counted.

**Read exactly**

| Agent | Source |
| --- | --- |
| OpenCode | `%USERPROFILE%\.local\share\opencode\opencode.db` |
| Claude Code | `%USERPROFILE%\.claude\projects\**\*.jsonl` |
| Codex CLI | `%USERPROFILE%\.codex\sessions\**\*.jsonl` |

**Found automatically**

Gemini CLI, Qwen Code, Copilot CLI, Pi, Cline, Roo Code, Kilo Code, Kiro, Trae,
Kimi, Antigravity, Grok CLI, Droid, Crush, Cursor, Windsurf, Continue, Amp, Zed,
Goose, Hermes, OpenClaw, WorkBuddy, CodeBuddy, Muse, DSH, ZCode, Mimo, Devin,
AIChat.

**Anything else**

If a tool writes token counts into a `.jsonl`, `.ndjson` or `.json` log inside its
own folder, tokglass finds them without a code change. It looks for input, output,
reasoning, cache read and cache write numbers, takes one record per message, and
skips totals so nothing is counted twice. New agents work the day you install them.

## The cards

The top of the page switches between two cards.

**Usage** — the animated line over 7, 10 or 30 days, or any range you type.
Background from an MP4, WebM, GIF or PNG (GIFs are converted once to a looping
clip). Exports MP4 at 1600×900, 60 fps, 7 seconds.

**Rank** — a portrait tier card. Your last 7 days pick the tier: Wanderer,
Shade, Wraith, Phantom or Sovereign, each with its own colour, emblem, rotating
halo, drifting sparks and a light sweep. Download the still as PNG (800×1040),
or the loop as GIF (600×780) or MP4 (800×1040, 60 fps, 6 seconds).

Both cards count input + output + reasoning + cache read + cache write, which is
why the number is larger than what the vendor bills. Your name is editable on
both and is remembered.

## Commands

| Command | What it does |
| --- | --- |
| `tokglass` | start in the background, open the card |
| `tokglass scan` | re-index history and print a report per agent |
| `tokglass stop` | stop the background process |
| `tokglass --no-browser` | start without opening a tab |

## Where things live

- `%LOCALAPPDATA%\TokGlass\cache.db` — one row per assistant message
- `%LOCALAPPDATA%\TokGlass\card-url.txt` — the URL the server is on
- `%USERPROFILE%\Pictures\TokGlass` — exported MP4s

The server binds to `127.0.0.1` on a random port and serves one local page.

## Build from source

Needs the .NET 8 SDK.

```bat
build.bat
```

That publishes a single `TokGlass.exe` to `%LOCALAPPDATA%\TokGlass\app`. Run it
directly, or put that folder on your PATH and call `TokGlass`. Plain
`dotnet build` works too if you prefer to run it from the repo.

## License

MIT
