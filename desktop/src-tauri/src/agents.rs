//! Every agent TokGlass can read. Adding a provider is one row here plus, if the
//! format is unusual, one parser module.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Parser {
    OpenCode,
    Claude,
    Codex,
    /// Finds usage-shaped objects in whatever JSON the tool writes.
    Universal,
    /// No local usage source exists; we say so instead of guessing.
    Unsupported,
}

#[derive(Clone, Copy, Debug)]
pub struct Agent {
    pub id: &'static str,
    pub name: &'static str,
    pub vendor: &'static str,
    pub accent: &'static str,
    pub glyph: &'static str,
    pub parser: Parser,
    pub roots: &'static [&'static str],
    pub method: &'static str,
    pub note: &'static str,
    pub priority: bool,
}

const fn a(
    id: &'static str,
    name: &'static str,
    vendor: &'static str,
    accent: &'static str,
    glyph: &'static str,
    parser: Parser,
    roots: &'static [&'static str],
    method: &'static str,
    note: &'static str,
    priority: bool,
) -> Agent {
    Agent { id, name, vendor, accent, glyph, parser, roots, method, note, priority }
}

pub const AGENTS: &[Agent] = &[
    a("claude-code", "Claude Code", "Anthropic", "#D97757", "asterisk", Parser::Claude,
      &["~/.claude/projects"], "Session transcripts (.jsonl)",
      "Reads assistant messages from Claude Code's own project transcripts.", true),
    a("opencode", "OpenCode", "OpenCode", "#E6EDEB", "cube", Parser::OpenCode,
      &["~/.local/share/opencode"], "Local SQLite database",
      "Reads the session_message table. Read-only, never writes to OpenCode's database.", true),
    a("codex", "Codex CLI", "OpenAI", "#10A37F", "octa", Parser::Codex,
      &["~/.codex/sessions"], "Rollout transcripts (.jsonl)",
      "Reads cumulative token_count events and stores the per-turn difference.", true),
    a("gemini-cli", "Gemini CLI", "Google", "#4285F4", "sphere", Parser::Universal,
      &["~/.gemini/tmp", "~/.gemini"], "Session logs",
      "Scans Gemini's temporary session JSON for usage records.", true),
    a("qwen-code", "Qwen Code", "Alibaba", "#6E62F5", "helix", Parser::Universal,
      &["~/.qwen"], "Session logs", "Scans the Qwen data directory for usage records.", true),
    a("copilot-cli", "GitHub Copilot CLI", "GitHub", "#A78BFA", "torus", Parser::Universal,
      &["~/.copilot"], "Session logs", "Scans the Copilot CLI data directory.", true),
    a("pi", "Pi", "Pi", "#F472B6", "sphere", Parser::Universal,
      &["~/.pi", "~/.local/share/pi", "%APPDATA%/pi"], "Session logs",
      "Scans Pi's session files.", true),
    a("cline", "Cline", "Cline", "#22D3EE", "cube", Parser::Universal,
      &["~/.cline", "%APPDATA%/Code/User/globalStorage/saoudrizwan.claude-dev"], "Extension storage",
      "Reads task files from the VS Code extension storage.", true),
    a("roo", "Roo Code", "Roo", "#38BDF8", "diamond", Parser::Universal,
      &["%APPDATA%/Code/User/globalStorage/rooveterinaryinc.roo-cline"], "Extension storage",
      "Reads task files from the VS Code extension storage.", true),
    a("kilo", "Kilo Code", "Kilo", "#FACC15", "pyramid", Parser::Universal,
      &["%APPDATA%/Code/User/globalStorage/kilocode.kilo-code"], "Extension storage",
      "Reads task files from the VS Code extension storage.", true),
    a("cursor", "Cursor", "Cursor", "#F8FAFC", "cube", Parser::Universal,
      &["~/.cursor", "%APPDATA%/Cursor/User/globalStorage"], "Local state and logs",
      "Cursor does not expose per-message billing locally; anything found in its state files is read as-is.", true),
    a("antigravity", "Antigravity", "Google", "#FF7A3D", "pyramid", Parser::Universal,
      &["~/.gemini/antigravity"], "Session logs", "Scans the Antigravity data directory.", true),
    a("goose", "Goose", "Block", "#94A3B8", "torus", Parser::Universal,
      &["%APPDATA%/goose", "%LOCALAPPDATA%/Block/goose"], "Session logs",
      "Scans Goose's session database and logs.", true),
    a("hermes", "Hermes", "Hermes", "#F0ABFC", "octa", Parser::Universal,
      &["%LOCALAPPDATA%/hermes"], "Session logs", "Scans the Hermes data directory.", true),
    a("windsurf", "Windsurf", "Codeium", "#34D399", "octa", Parser::Universal,
      &["~/.codeium/windsurf", "%APPDATA%/Windsurf"], "Local state", "Scans Windsurf's state files.", false),
    a("kiro", "Kiro", "Kiro", "#B794F6", "sphere", Parser::Universal,
      &["~/.kiro", "%APPDATA%/Kiro", "%LOCALAPPDATA%/kiro-cli"], "Session logs",
      "Scans the Kiro data directory.", false),
    a("trae", "Trae", "Trae", "#F87171", "pyramid", Parser::Universal,
      &["%APPDATA%/Trae", "%APPDATA%/Trae CN"], "Workspace storage", "Scans Trae's workspace storage.", false),
    a("kimi", "Kimi", "Moonshot", "#FDE68A", "helix", Parser::Universal,
      &["~/.kimi"], "Session logs", "Scans the Kimi data directory.", false),
    a("grok-cli", "Grok CLI", "xAI", "#CBD5E1", "diamond", Parser::Universal,
      &["~/.grok"], "Session logs", "Scans the Grok CLI data directory.", false),
    a("droid", "Droid", "Factory", "#F472B6", "sphere", Parser::Universal,
      &["~/.factory"], "Session logs", "Scans the Factory Droid data directory.", false),
    a("crush", "Crush", "Charm", "#C084FC", "helix", Parser::Universal,
      &["~/.local/share/crush", "%LOCALAPPDATA%/crush"], "Session logs", "Scans the Crush data directory.", false),
    a("continue", "Continue", "Continue", "#94A3B8", "torus", Parser::Universal,
      &["~/.continue"], "Session logs", "Scans the Continue data directory.", false),
    a("amp", "Amp", "Sourcegraph", "#FBBF24", "diamond", Parser::Universal,
      &["~/.amp", "~/.local/share/amp"], "Session logs", "Scans the Amp data directory.", false),
    a("zed", "Zed", "Zed", "#A3E635", "cube", Parser::Universal,
      &["%LOCALAPPDATA%/Zed"], "Local state", "Scans Zed's local state.", false),
    a("openclaw", "OpenClaw", "OpenClaw", "#F97316", "sphere", Parser::Universal,
      &["~/.openclaw"], "Session logs", "Scans the OpenClaw data directory.", false),
    a("workbuddy", "WorkBuddy", "WorkBuddy", "#60A5FA", "cube", Parser::Universal,
      &["~/.workbuddy", "~/.workbuddy-ai"], "Session logs", "Scans the WorkBuddy data directory.", false),
    a("codebuddy", "CodeBuddy", "CodeBuddy", "#818CF8", "cube", Parser::Universal,
      &["~/.codebuddy"], "Session logs", "Scans the CodeBuddy data directory.", false),
    a("muse", "Muse", "Muse", "#E879F9", "helix", Parser::Universal,
      &["~/.local/share/muse"], "Session logs", "Scans the Muse data directory.", false),
    a("dsh", "DSH", "DSH", "#2DD4BF", "torus", Parser::Universal,
      &["~/.dsh"], "Session logs", "Scans the DSH data directory.", false),
    a("zcode", "ZCode", "ZCode", "#C4B5FD", "octa", Parser::Universal,
      &["~/.zcode"], "Session logs", "Scans the ZCode data directory.", false),
    a("mimo", "Mimo", "Mimo", "#FCA5A5", "pyramid", Parser::Universal,
      &["~/.local/share/mimocode"], "Session logs", "Scans the Mimo data directory.", false),
    a("devin", "Devin", "Cognition", "#93C5FD", "sphere", Parser::Universal,
      &["~/.local/share/devin"], "Session logs", "Scans the Devin data directory.", false),
    a("aichat", "AIChat", "AIChat", "#D1D5DB", "cube", Parser::Universal,
      &["~/.config/aichat"], "Session logs", "Scans the AIChat data directory.", false),
    a("chatgpt", "ChatGPT", "OpenAI", "#74AA9C", "sphere", Parser::Unsupported, &[],
      "Not available", "The ChatGPT desktop and web apps keep usage on OpenAI's servers. There is no local usage log to read, so TokGlass does not invent a number.", false),
    a("claude-ai", "Claude (web and desktop)", "Anthropic", "#D97757", "asterisk", Parser::Unsupported, &[],
      "Not available", "The Claude app keeps usage server-side. Claude Code is tracked separately, because it writes transcripts locally.", false),
];

pub fn get(id: &str) -> Option<&'static Agent> {
    AGENTS.iter().find(|a| a.id.eq_ignore_ascii_case(id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn ids_are_unique_and_addressable() {
        let mut seen = HashSet::new();
        for a in AGENTS {
            assert!(seen.insert(a.id), "duplicate agent id: {}", a.id);
            assert!(!a.id.is_empty());
            assert!(!a.name.is_empty());
            assert!(!a.glyph.is_empty());
            assert!(a.accent.starts_with('#') && a.accent.len() == 7, "{} accent", a.id);
            assert!(get(a.id).is_some());
        }
        assert!(get("OPENCODE").is_some(), "lookup is case-insensitive");
        assert!(get("nope").is_none());
    }

    #[test]
    fn unsupported_sources_declare_no_roots() {
        for a in AGENTS {
            if a.parser == Parser::Unsupported {
                assert!(a.roots.is_empty(), "{} claims a local source", a.id);
                assert!(!a.note.is_empty(), "{} must explain why", a.id);
            } else {
                assert!(!a.roots.is_empty(), "{} has nothing to read", a.id);
                assert!(!a.method.is_empty());
            }
        }
    }

    #[test]
    fn required_agents_are_present() {
        for id in [
            "claude-code",
            "opencode",
            "codex",
            "pi",
            "gemini-cli",
            "cursor",
            "copilot-cli",
            "qwen-code",
            "antigravity",
            "cline",
            "roo",
            "kilo",
            "goose",
            "hermes",
            "chatgpt",
        ] {
            assert!(get(id).is_some(), "missing required agent: {id}");
        }
        // The three agents with exact parsers.
        assert_eq!(get("opencode").unwrap().parser, Parser::OpenCode);
        assert_eq!(get("claude-code").unwrap().parser, Parser::Claude);
        assert_eq!(get("codex").unwrap().parser, Parser::Codex);
        // Server-side products are honest about having no local log.
        assert_eq!(get("chatgpt").unwrap().parser, Parser::Unsupported);
        assert_eq!(get("claude-ai").unwrap().parser, Parser::Unsupported);
    }
}
