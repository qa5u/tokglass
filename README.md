# TokGlass
<p align="center">
  <img src="assets/tokglass-banner.png" alt="tokglass, a token tracker" width="100%">
</p>
TokGlass is a small Windows app for one question: where did all my AI tokens go?

It reads the usage logs your coding agents already write to disk and turns them
into a local dashboard. No account, no API key, no telemetry. Your history never
leaves the machine.

## Install

Grab the latest setup from [Releases](https://github.com/qa5u/tokglass/releases/latest)
(`TokGlass_*_x64-setup.exe`).

Run it. It installs for your user only, so Windows won't ask for admin rights,
and adds TokGlass to the Start menu and your desktop. The first launch imports
whatever history is already on disk; after that it rescans on its own.

TokGlass also keeps itself up to date. It checks GitHub every few hours,
downloads a newer installer in the background, and asks before installing. You
can run a check yourself from Settings whenever you like.

Windows 10 or 11, 64-bit. MP4 export needs `ffmpeg` on your PATH
(`winget install Gyan.FFmpeg`). PNG and GIF export work without it.

## What it supports

**Agents, read exactly**

- OpenCode
- Claude Code
- Codex CLI

**Agents, found automatically**

Gemini CLI, Qwen Code, Copilot CLI, Pi, Cline, Roo Code, Kilo Code, Kiro, Trae,
Kimi, Antigravity, Grok CLI, Droid, Crush, Cursor, Windsurf, Continue, Amp, Zed,
Goose, Hermes, OpenClaw, WorkBuddy, CodeBuddy, Muse, DSH, ZCode, Mimo, Devin and
AIChat.

**Anything else** that writes token counts into JSON or JSONL logs inside its
own folder is picked up by a universal reader, so new agents work without an
update.

**What you get**

- An overview of today, this month and where the spend is going, with an Arrange
  mode that lets you drag the blocks (and the four stat cards) into your own order
- A calendar where each day turns greener the more tokens you spent
- Floating widgets with their own tab: today, month, rank, trend, models and a
  month grid, previewed live, switched on individually or all at once, each
  draggable and remembered
- Analytics, sessions, models, projects and per-agent detection status
- A rank card with a for-fun worldwide percentile, exported as PNG, GIF or MP4,
  with a square-corner option for WhatsApp
- A rank-up video inside the same Rank tab: it knows your current tier, shatters
  the badge below it, and blooms yours, with the same square-corner option
- A video maker for the animated usage card
- Your own window background: colour, image, GIF or video
- One running instance, a tray icon, start with Windows, and automatic rescans
  that only read new log lines

## License

MIT
