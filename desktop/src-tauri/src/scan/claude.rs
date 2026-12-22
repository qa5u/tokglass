//! Claude Code: append-only JSONL transcripts. We read from the last committed
//! newline, so a partially written line is never lost or double counted.

use crate::model::UsageRow;
use crate::pricing::Pricing;
use crate::store::Store;
use crate::time;
use std::io::{BufRead, BufReader, Seek, SeekFrom};

pub fn scan(store: &Store, pricing: &Pricing, force: bool) -> Result<(i64, bool), String> {
    let root = crate::paths::home().join(".claude").join("projects");
    if !root.exists() {
        return Ok((0, false));
    }
    scan_root(store, pricing, &root, force)
}

/// Import one transcript directory. Split out so tests (and, later, custom
/// roots) can point at any directory without touching the registry.
pub fn scan_root(
    store: &Store,
    pricing: &Pricing,
    root: &std::path::Path,
    force: bool,
) -> Result<(i64, bool), String> {
    if !root.exists() {
        return Ok((0, false));
    }

    let mut files = Vec::new();
    crate::scan::collect_files(root, &mut files, 0, 4000);

    let mut batch: Vec<UsageRow> = Vec::with_capacity(512);
    let mut total = 0i64;

    for file in files {
        if file.len <= 0 {
            continue;
        }
        let path = file.path.to_string_lossy().to_string();
        let mut offset = 0i64;
        if !force {
            if let Some((len, mtime)) = store.file_state(&path) {
                if len == file.len && mtime == file.mtime {
                    continue;
                }
                if len > 0 && len <= file.len {
                    offset = len;
                }
            }
        }

        let Ok(mut fh) = std::fs::File::open(&file.path) else { continue };
        if offset > 0 && fh.seek(SeekFrom::Start(offset as u64)).is_err() {
            offset = 0;
            let _ = fh.seek(SeekFrom::Start(0));
        }

        // Stream whole lines instead of pulling the transcript into one Vec:
        // a 100 MB session file used to mean a 100 MB allocation per scan.
        let mut reader = BufReader::with_capacity(128 * 1024, fh);
        let mut consumed = offset;
        let mut line = Vec::with_capacity(16 * 1024);
        loop {
            line.clear();
            let n = match reader.read_until(b'\n', &mut line) {
                Ok(0) => break,
                Ok(n) => n,
                Err(_) => break,
            };
            // No newline means a half-written tail; leave it for the next scan.
            if line.last() != Some(&b'\n') {
                break;
            }
            consumed += n as i64;
            let mut raw: &[u8] = &line[..line.len() - 1];
            if raw.last() == Some(&b'\r') {
                raw = &raw[..raw.len() - 1];
            }
            if raw.len() < 20 {
                continue;
            }
            if !contains(raw, b"\"usage\"") {
                continue;
            }
            let Some(m) = parse_line(raw) else { continue };
            if !m.ty.eq_ignore_ascii_case("assistant") {
                continue;
            }
            if m.model.to_ascii_lowercase().contains("synthetic") {
                continue;
            }
            if m.input + m.output + m.cache_read + m.cache_write == 0 {
                continue;
            }
            if m.created == 0 {
                continue;
            }
            let project = if m.cwd.is_empty() {
                "(no project)".to_string()
            } else {
                let name = basename(&m.cwd);
                if name.is_empty() { "(no project)".to_string() } else { name }
            };
            let cost = pricing.cost(&m.model, m.input, m.output, 0, m.cache_read, m.cache_write, 0.0);
            let id = if m.uuid.is_empty() {
                format!(
                    "claude:{}:{}:{}",
                    file.path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default(),
                    m.created,
                    m.input
                )
            } else {
                format!("claude:{}", m.uuid)
            };
            batch.push(UsageRow {
                id,
                source: "claude-code".into(),
                session: m.session,
                project,
                model: m.model,
                provider: "anthropic".into(),
                ts: m.created,
                hour: time::local_hour(m.created),
                day: time::local_day(m.created),
                input: m.input,
                output: m.output,
                reasoning: 0,
                cache_read: m.cache_read,
                cache_write: m.cache_write,
                cost,
            });
            if batch.len() >= 1024 {
                total += store.upsert(&batch) as i64;
                batch.clear();
            }
        }

        store.file_set(&path, consumed, file.mtime);
    }

    if !batch.is_empty() {
        total += store.upsert(&batch) as i64;
    }
    Ok((total, true))
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    if needle.len() > hay.len() {
        return false;
    }
    hay.windows(needle.len()).any(|w| w == needle)
}

fn basename(path: &str) -> String {
    let trimmed = path.replace('/', "\\");
    let trimmed = trimmed.trim_end_matches('\\');
    trimmed.rsplit('\\').next().unwrap_or("").trim().to_string()
}

#[derive(Default)]
struct Line {
    ty: String,
    model: String,
    input: i64,
    output: i64,
    cache_read: i64,
    cache_write: i64,
    created: i64,
    session: String,
    cwd: String,
    uuid: String,
}

fn parse_line(raw: &[u8]) -> Option<Line> {
    let v: serde_json::Value = serde_json::from_slice(raw).ok()?;
    let obj = v.as_object()?;
    let mut line = Line::default();
    line.ty = obj.get("type").and_then(|v| v.as_str()).unwrap_or("").to_string();
    line.session = obj.get("sessionId").and_then(|v| v.as_str()).unwrap_or("").to_string();
    line.cwd = obj.get("cwd").and_then(|v| v.as_str()).unwrap_or("").to_string();
    line.uuid = obj.get("uuid").and_then(|v| v.as_str()).unwrap_or("").to_string();
    if let Some(ts) = obj.get("timestamp").and_then(|v| v.as_str()) {
        if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(ts) {
            line.created = dt.timestamp_millis();
        }
    }
    if let Some(msg) = obj.get("message").and_then(|v| v.as_object()) {
        line.model = msg.get("model").and_then(|v| v.as_str()).unwrap_or("").to_string();
        if let Some(usage) = msg.get("usage").and_then(|v| v.as_object()) {
            let g = |k: &str| usage.get(k).and_then(|v| v.as_i64()).unwrap_or(0);
            line.input = g("input_tokens");
            line.output = g("output_tokens");
            line.cache_read = g("cache_read_input_tokens");
            line.cache_write = g("cache_creation_input_tokens");
        }
    }
    Some(line)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Query;
    use std::path::PathBuf;

    struct Dir(PathBuf);
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn fixture(tag: &str) -> (Dir, Store) {
        let dir = crate::time::temp_path(&format!("claude-{tag}"), "dir");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = crate::time::temp_path(&format!("claude-{tag}"), "db");
        let _ = std::fs::remove_file(&db);
        (Dir(dir), Store::open(&db).unwrap())
    }

    fn line(kind: &str, uuid: &str, model: &str, input: i64, output: i64, cache: i64) -> String {
        format!(
            r#"{{"type":"{kind}","uuid":"{uuid}","sessionId":"sess-1","cwd":"C:\\work\\demo","timestamp":"2026-01-02T03:04:05.000Z","message":{{"model":"{model}","usage":{{"input_tokens":{input},"output_tokens":{output},"cache_read_input_tokens":{cache},"cache_creation_input_tokens":0}}}}}}"#
        )
    }

    fn q() -> Query {
        Query { from: "2000-01-01".into(), to: "2999-12-31".into(), ..Default::default() }
    }

    #[test]
    fn assistant_turns_import_and_user_turns_do_not() {
        let (dir, store) = fixture("basic");
        let path = dir.0.join("session.jsonl");
        let body = [
            line("user", "u1", "claude-sonnet-4-5", 999, 999, 0),
            line("assistant", "a1", "claude-sonnet-4-5", 100, 20, 900),
            line("assistant", "a2", "synthetic", 1, 1, 0),
            line("assistant", "a3", "claude-opus-4-1", 10, 5, 0),
            String::new(),
        ]
        .join("\n");
        std::fs::write(&path, body).unwrap();

        let (rows, detected) = scan_root(&store, &Pricing::new(), &dir.0, false).unwrap();
        assert!(detected);
        assert_eq!(rows, 2, "two real assistant turns");
        assert_eq!(store.count(), 2, "user turns and synthetic model rows are skipped");

        let totals = store.totals(&q());
        assert_eq!(totals.input, 110);
        assert_eq!(totals.output, 25);
        assert_eq!(totals.cache_read, 900);
        assert!(totals.cost > 0.0);
        assert_eq!(totals.sessions, 1);
    }

    #[test]
    fn rescanning_is_idempotent_and_resumes_at_the_last_newline() {
        let (dir, store) = fixture("incremental");
        let path = dir.0.join("session.jsonl");
        let first = line("assistant", "a1", "claude-sonnet-4-5", 100, 20, 0);
        std::fs::write(&path, format!("{first}\n")).unwrap();

        let (rows, _) = scan_root(&store, &Pricing::new(), &dir.0, false).unwrap();
        assert_eq!(rows, 1);
        assert_eq!(store.count(), 1);

        // Unchanged file: nothing re-read, nothing duplicated.
        let (rows, _) = scan_root(&store, &Pricing::new(), &dir.0, false).unwrap();
        assert_eq!(rows, 0);
        assert_eq!(store.count(), 1);

        // A partial line is left for the next pass, then picked up once complete.
        let second = line("assistant", "a2", "claude-sonnet-4-5", 50, 5, 0);
        let mut text = std::fs::read_to_string(&path).unwrap();
        text.push_str(&second[..60]);
        std::fs::write(&path, &text).unwrap();
        let (rows, _) = scan_root(&store, &Pricing::new(), &dir.0, false).unwrap();
        assert_eq!(rows, 0, "half a line is not a record");
        assert_eq!(store.count(), 1);

        std::fs::write(&path, format!("{text}{}\n", &second[60..])).unwrap();
        let (rows, _) = scan_root(&store, &Pricing::new(), &dir.0, false).unwrap();
        assert_eq!(rows, 1, "the completed line is imported exactly once");
        assert_eq!(store.count(), 2);

        // Forced rescan: rewritten in place, still two rows.
        let (_, _) = scan_root(&store, &Pricing::new(), &dir.0, true).unwrap();
        assert_eq!(store.count(), 2);
    }

    #[test]
    fn project_falls_back_when_the_transcript_has_no_cwd() {
        let (dir, store) = fixture("noproject");
        let path = dir.0.join("s.jsonl");
        let body = r#"{"type":"assistant","uuid":"x","sessionId":"s","timestamp":"2026-01-02T03:04:05Z","message":{"model":"claude-sonnet-4-5","usage":{"input_tokens":1,"output_tokens":1}}}"#;
        std::fs::write(&path, format!("{body}\n")).unwrap();
        let (rows, _) = scan_root(&store, &Pricing::new(), &dir.0, false).unwrap();
        assert_eq!(rows, 1);
        let (totals, _, _) = store.session_detail("s");
        assert_eq!(totals.messages, 1);
        let projects = store.distinct("project");
        assert_eq!(projects, vec!["(no project)".to_string()]);
    }

    #[test]
    fn missing_root_is_not_an_error() {
        let db = crate::time::temp_path("claude-missing", "db");
        let _ = std::fs::remove_file(&db);
        let store = Store::open(&db).unwrap();
        let ghost = std::env::temp_dir().join("tg-claude-does-not-exist");
        let (rows, detected) = scan_root(&store, &Pricing::new(), &ghost, false).unwrap();
        assert_eq!(rows, 0);
        assert!(!detected);
    }
}
