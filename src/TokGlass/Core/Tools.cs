namespace TokGlass.Core;

public sealed record ToolInfo(
    string Id,
    string Name,
    string Accent,
    string Shape,
    string Status,
    string[] Roots);

/// <summary>
/// Every agent we can read. Explicit parsers exist for OpenCode, Claude Code and
/// Codex; everything else goes through the universal reader, which finds token
/// shaped records in whatever JSON the tool writes.
/// </summary>
public static class Tools
{
    public static readonly ToolInfo[] All =
    {
        new("opencode",     "OpenCode",       "#E6EDEB", "cube",     "live",  new[]{ "~/.local/share/opencode" }),
        new("claude-code",  "Claude Code",    "#D97757", "asterisk", "live",  new[]{ "~/.claude/projects" }),
        new("codex",        "Codex CLI",      "#10A37F", "octa",     "live",  new[]{ "~/.codex/sessions" }),
        new("gemini-cli",   "Gemini CLI",     "#4285F4", "sphere",   "auto",  new[]{ "~/.gemini/tmp", "~/.gemini" }),
        new("qwen-code",    "Qwen Code",      "#6E62F5", "helix",    "auto",  new[]{ "~/.qwen" }),
        new("copilot-cli",  "Copilot CLI",    "#A78BFA", "torus",    "auto",  new[]{ "~/.copilot" }),
        new("pi",           "Pi",             "#F472B6", "sphere",   "auto",  new[]{ "~/.pi", "~/.local/share/pi", "%APPDATA%/pi" }),
        new("cline",        "Cline",          "#22D3EE", "cube",     "auto",  new[]{ "~/.cline", "%APPDATA%/Code/User/globalStorage/saoudrizwan.claude-dev" }),
        new("roo",          "Roo Code",       "#38BDF8", "diamond",  "auto",  new[]{ "%APPDATA%/Code/User/globalStorage/rooveterinaryinc.roo-cline" }),
        new("kilo",         "Kilo Code",      "#FACC15", "pyramid",  "auto",  new[]{ "%APPDATA%/Code/User/globalStorage/kilocode.kilo-code" }),
        new("kiro",         "Kiro",           "#B794F6", "sphere",   "auto",  new[]{ "~/.kiro", "%APPDATA%/Kiro", "%LOCALAPPDATA%/kiro-cli" }),
        new("trae",         "Trae",           "#F87171", "pyramid",  "auto",  new[]{ "%APPDATA%/Trae", "%APPDATA%/Trae CN" }),
        new("kimi",         "Kimi",           "#FDE68A", "helix",    "auto",  new[]{ "~/.kimi" }),
        new("antigravity",  "Antigravity",    "#FF7A3D", "pyramid",  "auto",  new[]{ "~/.gemini/antigravity" }),
        new("grok-cli",     "Grok CLI",       "#CBD5E1", "diamond",  "auto",  new[]{ "~/.grok" }),
        new("droid",        "Droid",          "#F472B6", "sphere",   "auto",  new[]{ "~/.factory" }),
        new("crush",        "Crush",          "#C084FC", "helix",    "auto",  new[]{ "~/.local/share/crush", "%LOCALAPPDATA%/crush" }),
        new("cursor",       "Cursor",         "#F8FAFC", "cube",     "auto",  new[]{ "~/.cursor", "%APPDATA%/Cursor/User/globalStorage" }),
        new("windsurf",     "Windsurf",       "#34D399", "octa",     "auto",  new[]{ "~/.codeium/windsurf", "%APPDATA%/Windsurf" }),
        new("continue",     "Continue",       "#94A3B8", "torus",    "auto",  new[]{ "~/.continue" }),
        new("amp",          "Amp",            "#FBBF24", "diamond",  "auto",  new[]{ "~/.amp", "~/.local/share/amp" }),
        new("zed",          "Zed",            "#A3E635", "cube",     "auto",  new[]{ "%LOCALAPPDATA%/Zed" }),
        new("goose",        "Goose",          "#94A3B8", "torus",    "auto",  new[]{ "%APPDATA%/goose" }),
        new("hermes",       "Hermes",         "#F0ABFC", "octa",     "auto",  new[]{ "%LOCALAPPDATA%/hermes" }),
        new("openclaw",     "OpenClaw",       "#F97316", "sphere",   "auto",  new[]{ "~/.openclaw" }),
        new("workbuddy",    "WorkBuddy",      "#60A5FA", "cube",     "auto",  new[]{ "~/.workbuddy", "~/.workbuddy-ai" }),
        new("codebuddy",    "CodeBuddy",      "#818CF8", "cube",     "auto",  new[]{ "~/.codebuddy" }),
        new("muse",         "Muse",           "#E879F9", "helix",    "auto",  new[]{ "~/.local/share/muse" }),
        new("dsh",          "DSH",            "#2DD4BF", "torus",    "auto",  new[]{ "~/.dsh" }),
        new("zcode",        "ZCode",          "#C4B5FD", "octa",     "auto",  new[]{ "~/.zcode" }),
        new("mimo",         "Mimo",           "#FCA5A5", "pyramid",  "auto",  new[]{ "~/.local/share/mimocode" }),
        new("devin",        "Devin",          "#93C5FD", "sphere",   "auto",  new[]{ "~/.local/share/devin" }),
        new("aichat",       "AIChat",         "#D1D5DB", "cube",     "auto",  new[]{ "~/.config/aichat" }),
    };

    public static ToolInfo Get(string id) =>
        All.FirstOrDefault(t => t.Id.Equals(id, StringComparison.OrdinalIgnoreCase))
        ?? new ToolInfo(id, id, "#94A3B8", "cube", "auto", Array.Empty<string>());
}
