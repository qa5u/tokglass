//! Codex CLI: rollout files carry cumulative `token_count` events, so each row is
//! the difference from the previous event in the same file.

use crate::model::UsageRow;
use crate::pricing::Pricing;
use crate::store::Store;
use crate::time;

pub fn scan(store: &Store, pricing: &Pricing, force: bool) -> Result<(i64, bool), String> {
    let root = crate::paths::home().join(".codex").join("sessions");
    if !root.exists() {
        return Ok((0, false));
    }
    scan_root(store, pricing, &root, force)
}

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
        let path = file.path.to_string_lossy().to_string();
        if !force {
            if let Some((len, mtime)) = store.file_state(&path) {
                if len == file.len && mtime == file.mtime {
                    continue;
                }
            }
        }
        let Ok(text) = std::fs::read_to_string(&file.path) else { continue };
        let sid = file
            .path
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        let mut prev_in = 0i64;
        let mut prev_cached = 0i64;
        let mut prev_out = 0i64;
        let mut prev_reason = 0i64;

        for (idx, line) in text.lines().enumerate() {
            if !line.contains("token_count") {
                continue;
            }
            let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else { continue };
            let Some(payload) = v.get("payload") else { continue };
            if payload.get("type").and_then(|t| t.as_str()) != Some("token_count") {
                continue;
            }
            let Some(total_usage) = payload
                .get("info")
                .and_then(|i| i.get("total_token_usage"))
            else {
                continue;
            };
            let g = |k: &str| total_usage.get(k).and_then(|v| v.as_i64()).unwrap_or(0);
            let in_tok = g("input_tokens");
            let cached = g("cached_input_tokens");
            let out_tok = g("output_tokens");
            let reason = g("reasoning_output_tokens");

            let d_in = (in_tok - prev_in).max(0);
            let d_cached = (cached - prev_cached).max(0);
            let d_out = (out_tok - prev_out).max(0);
            let d_reason = (reason - prev_reason).max(0);
            prev_in = in_tok;
            prev_cached = cached;
            prev_out = out_tok;
            prev_reason = reason;

            if d_in + d_cached + d_out + d_reason == 0 {
                continue;
            }

            let ts = v
                .get("timestamp")
                .and_then(|t| t.as_str())
                .and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok())
                .map(|d| d.timestamp_millis())
                .unwrap_or_else(time::now_ms);
            let fresh = (d_in - d_cached).max(0);
            let cost = pricing.cost("gpt-5-codex", fresh, d_out, d_reason, d_cached, 0, 0.0);
            batch.push(UsageRow {
                id: format!("codex:{}#{}", path, idx + 1),
                source: "codex".into(),
                session: sid.clone(),
                project: "codex".into(),
                model: "gpt-5-codex".into(),
                provider: "openai".into(),
                ts,
                hour: time::local_hour(ts),
                day: time::local_day(ts),
                input: fresh,
                output: d_out,
                reasoning: d_reason,
                cache_read: d_cached,
                cache_write: 0,
                cost,
            });
        }
        store.file_set(&path, file.len, file.mtime);
        if batch.len() >= 2048 {
            total += store.upsert(&batch) as i64;
            batch.clear();
        }
    }

    if !batch.is_empty() {
        total += store.upsert(&batch) as i64;
    }
    Ok((total, true))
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
        let dir = crate::time::temp_path(&format!("codex-{tag}"), "dir");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = crate::time::temp_path(&format!("codex-{tag}"), "db");
        let _ = std::fs::remove_file(&db);
        (Dir(dir), Store::open(&db).unwrap())
    }

    fn event(ts: &str, input: i64, cached: i64, output: i64, reasoning: i64) -> String {
        format!(
            r#"{{"timestamp":"{ts}","type":"event_msg","payload":{{"type":"token_count","info":{{"total_token_usage":{{"input_tokens":{input},"cached_input_tokens":{cached},"output_tokens":{output},"reasoning_output_tokens":{reasoning}}}}}}}}}"#
        )
    }

    fn q() -> Query {
        Query { from: "2000-01-01".into(), to: "2999-12-31".into(), ..Default::default() }
    }

    #[test]
    fn cumulative_counters_become_per_turn_deltas() {
        let (dir, store) = fixture("deltas");
        let path = dir.0.join("rollout-1.jsonl");
        let body = [
            r#"{"timestamp":"2026-01-02T03:00:00Z","type":"session_meta","payload":{"id":"x"}}"#.to_string(),
            event("2026-01-02T03:04:05Z", 100, 40, 10, 2),
            event("2026-01-02T03:05:05Z", 300, 140, 30, 5),
        ]
        .join("\n");
        std::fs::write(&path, format!("{body}\n")).unwrap();

        let (rows, detected) = scan_root(&store, &Pricing::new(), &dir.0, false).unwrap();
        assert!(detected);
        assert_eq!(rows, 2);

        let days = store.days(&q());
        assert_eq!(days.len(), 1, "both events landed on the same day");
        assert_eq!(days[0].messages, 2);
        // First turn: 100 in of which 40 cached -> 60 fresh + 40 cached + 10 out + 2 reasoning
        // Second turn: deltas of 200 in / 100 cached -> 100 fresh + 100 cached + 20 out + 3 reasoning
        assert_eq!(days[0].input, 160);
        assert_eq!(days[0].cache_read, 140);
        assert_eq!(days[0].output, 30);
        assert_eq!(days[0].reasoning, 5);
        assert_eq!(days[0].total(), 335);

        // Re-running touches nothing new.
        let (rows, _) = scan_root(&store, &Pricing::new(), &dir.0, false).unwrap();
        assert_eq!(rows, 0);
        assert_eq!(store.count(), 2);
    }

    #[test]
    fn repeated_events_without_new_tokens_add_nothing() {
        let (dir, store) = fixture("repeat");
        let path = dir.0.join("rollout-2.jsonl");
        let body = [
            event("2026-01-02T03:04:05Z", 100, 0, 10, 0),
            event("2026-01-02T03:04:06Z", 100, 0, 10, 0),
            event("2026-01-02T03:04:07Z", 100, 0, 10, 0),
        ]
        .join("\n");
        std::fs::write(&path, format!("{body}\n")).unwrap();
        let (rows, _) = scan_root(&store, &Pricing::new(), &dir.0, false).unwrap();
        assert_eq!(rows, 1, "duplicate snapshots produce no extra rows");
        assert_eq!(store.count(), 1);
    }

    #[test]
    fn unknown_event_shapes_are_skipped_without_panicking() {
        let (dir, store) = fixture("odd");
        let path = dir.0.join("rollout-3.jsonl");
        let body = [
            r#"{"timestamp":"2026-01-02T03:04:05Z","payload":{"type":"token_count"}}"#,
            r#"{"timestamp":"2026-01-02T03:04:06Z","payload":{"type":"token_count","info":{}}}"#,
            r#"{"timestamp":"2026-01-02T03:04:07Z"}"#,
            r#"not json at all"#,
        ]
        .join("\n");
        std::fs::write(&path, format!("{body}\n")).unwrap();
        let (rows, _) = scan_root(&store, &Pricing::new(), &dir.0, false).unwrap();
        assert_eq!(rows, 0);
        assert_eq!(store.count(), 0);
    }
}
