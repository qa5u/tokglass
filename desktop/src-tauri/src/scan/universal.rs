//! The universal reader: finds usage-shaped JSON in any agent's log without
//! knowing the vendor schema.
//!
//! Rule: one record per object that carries at least two token counts. Its
//! children are not descended into, so totals are never counted twice. Model,
//! timestamp, session and project are inherited from whichever ancestor
//! declared them.

use crate::agents::Agent;
use crate::model::UsageRow;
use crate::pricing::Pricing;
use crate::store::Store;
use crate::time;
use serde_json::Value;
use std::io::{BufRead, BufReader, Seek, SeekFrom};
use std::path::PathBuf;

const MAX_FILES: usize = 400;
const MAX_BYTES: i64 = 48 * 1024 * 1024;
const MAX_JSON_FILE: i64 = 8 * 1024 * 1024;
const MAX_FILE: i64 = 24 * 1024 * 1024;
const MAX_LINE: usize = 2 * 1024 * 1024;
const MAX_ROWS_PER_LINE: usize = 32;
const MAX_DEPTH: usize = 16;

pub fn scan(store: &Store, pricing: &Pricing, agent: &'static Agent, force: bool) -> Result<(i64, bool), String> {
    let roots = crate::scan::roots(agent);
    if roots.is_empty() {
        return Ok((0, false));
    }
    scan_paths(store, pricing, agent, &roots, force)
}

/// The same import, over an explicit set of files and folders. Tests use this,
/// and a future "add a custom folder" setting can too.
pub fn scan_paths(
    store: &Store,
    pricing: &Pricing,
    agent: &'static Agent,
    roots: &[PathBuf],
    force: bool,
) -> Result<(i64, bool), String> {

    let mut files = Vec::new();
    for root in roots {
        if root.is_file() {
            if crate::scan::candidate(root) {
                if let Ok(meta) = std::fs::metadata(root) {
                    files.push(crate::scan::FileEntry {
                        path: root.clone(),
                        len: meta.len() as i64,
                        mtime: meta
                            .modified()
                            .map(time::ticks_from_system_time)
                            .unwrap_or(0),
                    });
                }
            }
        } else {
            crate::scan::collect_files(root, &mut files, 0, MAX_FILES);
        }
    }
    files.sort_by(|a, b| b.mtime.cmp(&a.mtime));

    let mut budget = MAX_BYTES;
    let mut batch: Vec<UsageRow> = Vec::with_capacity(1024);
    let mut total = 0i64;

    for file in files {
        if budget <= 0 || batch.len() >= 4096 {
            break;
        }
        if file.len <= 0 || file.len > MAX_FILE {
            continue;
        }
        let path = file.path.to_string_lossy().to_string();
        if !force {
            if let Some((len, mtime)) = store.file_state(&path) {
                if len == file.len && mtime == file.mtime {
                    continue;
                }
            }
        }
        let file_id = hash(&path);
        let fallback = if file.mtime > 0 {
            file.mtime / 10_000 - 62_135_596_800_000
        } else {
            time::now_ms()
        };

        let is_json = file
            .path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("json"))
            .unwrap_or(false);

        if is_json {
            if file.len <= MAX_JSON_FILE {
                if let Ok(bytes) = std::fs::read(&file.path) {
                    harvest_doc(&bytes, 0, agent, &file_id, fallback, pricing, &mut batch);
                }
            }
            store.file_set(&path, file.len, file.mtime);
        } else if let Ok(mut fh) = std::fs::File::open(&file.path) {
            // Resume at the last complete line. The line number is part of every
            // row id, so it is cached next to the byte offset; without the cache
            // the file is re-read once from zero rather than mis-numbering rows.
            let mut offset = 0i64;
            let mut line_no = 0usize;
            if !force {
                if let Some((len, _)) = store.file_state(&path) {
                    if len > 0 && len <= file.len {
                        if let Some(lines) = store
                            .meta_get(&format!("lines:{file_id}"))
                            .and_then(|v| v.parse::<usize>().ok())
                        {
                            offset = len;
                            line_no = lines;
                        }
                    }
                }
            }
            if offset > 0 && fh.seek(SeekFrom::Start(offset as u64)).is_err() {
                offset = 0;
                line_no = 0;
                let _ = fh.seek(SeekFrom::Start(0));
            }

            let mut reader = BufReader::with_capacity(128 * 1024, fh);
            let mut consumed = offset;
            let mut line = Vec::with_capacity(8 * 1024);
            loop {
                line.clear();
                let n = match reader.read_until(b'\n', &mut line) {
                    Ok(0) => break,
                    Ok(n) => n,
                    Err(_) => break,
                };
                // A half-written tail is re-read on the next pass.
                if line.last() != Some(&b'\n') {
                    break;
                }
                consumed += n as i64;
                line_no += 1;
                let mut raw: &[u8] = &line[..line.len() - 1];
                if raw.last() == Some(&b'\r') {
                    raw = &raw[..raw.len() - 1];
                }
                if raw.is_empty() || raw.len() > MAX_LINE {
                    continue;
                }
                if !mentions_tokens(raw) {
                    continue;
                }
                harvest_doc(raw, line_no, agent, &file_id, fallback, pricing, &mut batch);
                if batch.len() >= 1024 {
                    total += store.upsert(&batch) as i64;
                    batch.clear();
                }
            }

            store.file_set(&path, consumed, file.mtime);
            let _ = store.meta_set(&format!("lines:{file_id}"), &line_no.to_string());
        }

        budget -= file.len;
    }

    if !batch.is_empty() {
        total += store.upsert(&batch) as i64;
    }
    Ok((total, true))
}

fn mentions_tokens(line: &[u8]) -> bool {
    if line.len() < 16 {
        return false;
    }
    const KEYS: [&[u8]; 5] = [b"token", b"usage", b"cache", b"prompt_tokens", b"completion"];
    KEYS.iter().any(|k| find(line, k))
}

fn find(hay: &[u8], needle: &[u8]) -> bool {
    if needle.len() > hay.len() {
        return false;
    }
    hay.windows(needle.len()).any(|w| w == needle)
}

struct LineCtx<'a> {
    tool: &'a str,
    file_id: &'a str,
    fallback: i64,
    no: usize,
    ordinal: usize,
    rows: Vec<UsageRow>,
}

fn harvest_doc(
    bytes: &[u8],
    line_no: usize,
    agent: &'static Agent,
    file_id: &str,
    fallback: i64,
    pricing: &Pricing,
    batch: &mut Vec<UsageRow>,
) {
    let Ok(value) = serde_json::from_slice::<Value>(bytes) else { return };
    let mut line = LineCtx {
        tool: agent.id,
        file_id,
        fallback,
        no: line_no,
        ordinal: 0,
        rows: Vec::with_capacity(4),
    };
    let ctx = Ctx { ts: fallback, ..Default::default() };
    harvest(&value, "", &ctx, &mut line, 0, pricing);
    batch.append(&mut line.rows);
}

#[derive(Clone, Default)]
struct Ctx {
    model: String,
    provider: String,
    session: String,
    project: String,
    ts: i64,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    None = 0,
    Input = 1,
    Output = 2,
    Reasoning = 3,
    CacheRead = 4,
    CacheWrite = 5,
}

struct Rec {
    ctx: Ctx,
    input: i64,
    output: i64,
    reason: i64,
    cache_read: i64,
    cache_write: i64,
    seen: u32,
    kinds: i32,
    openai: bool,
}

impl Rec {
    fn new(ctx: &Ctx) -> Self {
        Self {
            ctx: ctx.clone(),
            input: 0,
            output: 0,
            reason: 0,
            cache_read: 0,
            cache_write: 0,
            seen: 0,
            kinds: 0,
            openai: false,
        }
    }

    fn set(&mut self, kind: Kind, value: i64) {
        let bit = 1u32 << (kind as u32);
        if self.seen & bit != 0 {
            // keep the larger of two spellings of the same number
            match kind {
                Kind::Input => self.input = self.input.max(value),
                Kind::Output => self.output = self.output.max(value),
                Kind::Reasoning => self.reason = self.reason.max(value),
                Kind::CacheRead => self.cache_read = self.cache_read.max(value),
                Kind::CacheWrite => self.cache_write = self.cache_write.max(value),
                Kind::None => {}
            }
            return;
        }
        self.seen |= bit;
        self.kinds += 1;
        match kind {
            Kind::Input => self.input = value,
            Kind::Output => self.output = value,
            Kind::Reasoning => self.reason = value,
            Kind::CacheRead => self.cache_read = value,
            Kind::CacheWrite => self.cache_write = value,
            Kind::None => {}
        }
    }
}

fn harvest(el: &Value, parent: &str, ctx: &Ctx, line: &mut LineCtx, depth: usize, pricing: &Pricing) {
    if depth > MAX_DEPTH {
        return;
    }
    match el {
        Value::Array(items) => {
            for item in items {
                harvest(item, parent, ctx, line, depth + 1, pricing);
            }
            return;
        }
        Value::Object(map) => {
            let mut rec = Rec::new(ctx);

            for (name, value) in map {
                let key = norm(name);
                let kind = classify(&key, parent);
                if kind != Kind::None {
                    if let Some(n) = number(value) {
                        if n >= 0 {
                            rec.set(kind, n);
                        }
                    }
                    if matches!(
                        key.as_str(),
                        "prompttokens" | "completiontokens" | "prompttokencount" | "completiontokencount"
                    ) {
                        rec.openai = true;
                    }
                    continue;
                }

                if value.is_object() && cache_container(&key) {
                    read_cache_container(value, &mut rec);
                    continue;
                }

                match key.as_str() {
                    "model" | "modelid" | "modelname" | "modelkey" => {
                        if let Some(s) = value.as_str() {
                            rec.ctx.model = s.to_string();
                        } else if let Some(inner) = value.as_object() {
                            for (ik, iv) in inner {
                                if matches!(norm(ik).as_str(), "id" | "name" | "model") {
                                    if let Some(s) = iv.as_str() {
                                        rec.ctx.model = s.to_string();
                                        break;
                                    }
                                }
                            }
                        }
                    }
                    "provider" | "providerid" | "vendor" | "apiprovider" => {
                        if let Some(s) = value.as_str() {
                            rec.ctx.provider = s.to_string();
                        }
                    }
                    "session" | "sessionid" | "conversationid" | "threadid" | "chatid" | "taskid" => {
                        if let Some(s) = value.as_str() {
                            rec.ctx.session = s.to_string();
                        }
                    }
                    "cwd" | "project" | "projectpath" | "workspacename" | "workspace" | "worktree"
                    | "directory" | "repo" | "repository" => {
                        if let Some(s) = value.as_str() {
                            if !s.is_empty() {
                                rec.ctx.project = project(s);
                            }
                        }
                    }
                    "timestamp" | "ts" | "time" | "date" | "datetime" | "created" | "createdat"
                    | "createdtime" | "completed" | "completedat" | "updated" | "updatedat" => {
                        let ts = time_deep(value);
                        if ts > 0 {
                            rec.ctx.ts = ts;
                        }
                    }
                    _ => {}
                }
            }

            let emit = rec.kinds >= 2
                || (rec.kinds == 1
                    && (!rec.ctx.model.is_empty()
                        || rec.ctx.ts != ctx.ts
                        || matches!(
                            parent,
                            "usage" | "tokens" | "tokenusage" | "tokencount" | "usageinfo"
                        )));

            if emit {
                emit_row(rec, line, pricing);
                return;
            }

            for (name, value) in map {
                if value.is_object() || value.is_array() {
                    harvest(value, &norm(name), &rec.ctx, line, depth + 1, pricing);
                }
            }
        }
        _ => {}
    }
}

fn emit_row(rec: Rec, line: &mut LineCtx, pricing: &Pricing) {
    if line.rows.len() >= MAX_ROWS_PER_LINE {
        return;
    }
    let mut input = rec.input;
    if rec.openai && rec.cache_read > 0 {
        input = (input - rec.cache_read).max(0);
    }
    let total = input + rec.output + rec.reason + rec.cache_read + rec.cache_write;
    if total <= 0 {
        return;
    }
    let ts = if rec.ctx.ts > 0 { rec.ctx.ts } else { line.fallback };
    let cost = pricing.cost(
        &rec.ctx.model,
        input,
        rec.output,
        rec.reason,
        rec.cache_read,
        rec.cache_write,
        0.0,
    );
    line.rows.push(UsageRow {
        id: format!("{}:{}:{}:{}", line.tool, line.file_id, line.no, line.ordinal),
        source: line.tool.to_string(),
        session: rec.ctx.session.clone(),
        project: if rec.ctx.project.is_empty() {
            "(unknown)".into()
        } else {
            rec.ctx.project.clone()
        },
        model: rec.ctx.model.clone(),
        provider: rec.ctx.provider.clone(),
        ts,
        hour: time::local_hour(ts),
        day: time::local_day(ts),
        input,
        output: rec.output,
        reasoning: rec.reason,
        cache_read: rec.cache_read,
        cache_write: rec.cache_write,
        cost,
    });
    line.ordinal += 1;
}

fn read_cache_container(value: &Value, rec: &mut Rec) {
    let Some(map) = value.as_object() else { return };
    for (name, v) in map {
        let key = norm(name);
        let kind = classify(&key, "cache");
        if kind == Kind::None {
            continue;
        }
        if let Some(n) = number(v) {
            if n >= 0 {
                rec.set(kind, n);
            }
        }
    }
}

fn norm(key: &str) -> String {
    let mut out = String::with_capacity(key.len());
    for ch in key.chars() {
        match ch {
            '_' | '-' | '.' | ' ' | '/' => continue,
            'A'..='Z' => out.push(ch.to_ascii_lowercase()),
            'a'..='z' | '0'..='9' => out.push(ch),
            _ => {}
        }
    }
    out
}

fn classify(key: &str, parent: &str) -> Kind {
    if matches!(
        parent,
        "cache" | "cached" | "cacheusage" | "cachetokens" | "cachebreakdown" | "cachedtokens"
    ) {
        if matches!(
            key,
            "read" | "input" | "cached" | "hit" | "readtokens" | "hittokens" | "cachedtokens"
        ) {
            return Kind::CacheRead;
        }
        if matches!(key, "write" | "creation" | "created" | "output" | "miss" | "writetokens") {
            return Kind::CacheWrite;
        }
    }

    match key {
        "input" | "inputtokens" | "inputtokencount" | "prompttokens" | "prompttokencount"
        | "tokensinput" | "tokensin" | "freshinputtokens" | "uncachedinputtokens" => Kind::Input,

        "output" | "outputtokens" | "outputtokencount" | "completiontokens" | "completiontokencount"
        | "tokensoutput" | "tokensout" | "generatedtokens" => Kind::Output,

        "reasoning" | "reasoningtokens" | "reasoningtokencount" | "reasoningoutputtokens"
        | "thoughtstokens" => Kind::Reasoning,

        "cacheread" | "cachereadtokens" | "cachereadinputtokens" | "cachedinputtokens"
        | "cachedtokens" | "cachehittokens" | "promptcachehittokens" => Kind::CacheRead,

        "cachewrite" | "cachewritetokens" | "cachecreationinputtokens" | "cachecreationtokens"
        | "cachemisstokens" | "promptcachemisstokens" => Kind::CacheWrite,

        _ => Kind::None,
    }
}

fn cache_container(key: &str) -> bool {
    matches!(
        key,
        "cache"
            | "cached"
            | "cacheusage"
            | "cachetokens"
            | "cachebreakdown"
            | "prompttokensdetails"
            | "inputtokensdetails"
            | "tokensdetails"
            | "usagebreakdown"
    )
}

fn number(value: &Value) -> Option<i64> {
    match value {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f.round() as i64)),
        Value::String(s) => s.trim().parse::<i64>().ok(),
        _ => None,
    }
}

fn time_of(value: &Value) -> i64 {
    match value {
        Value::Number(n) => n.as_f64().filter(|d| *d > 0.0).map(scale).unwrap_or(0),
        Value::String(s) => {
            if s.is_empty() {
                0
            } else if let Ok(l) = s.parse::<i64>() {
                scale(l as f64)
            } else {
                parse_datetime(s)
            }
        }
        _ => 0,
    }
}

fn parse_datetime(s: &str) -> i64 {
    if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(s) {
        return dt.timestamp_millis();
    }
    for fmt in ["%Y-%m-%dT%H:%M:%S%.f%z", "%Y-%m-%d %H:%M:%S%.f%z", "%Y-%m-%d %H:%M:%S"] {
        if let Ok(dt) = chrono::DateTime::parse_from_str(s, fmt) {
            return dt.timestamp_millis();
        }
        if let Ok(naive) = chrono::NaiveDateTime::parse_from_str(s, fmt) {
            if let Some(local) = chrono::TimeZone::from_local_datetime(&chrono::Local, &naive).single() {
                return local.timestamp_millis();
            }
        }
    }
    0
}

/// Seconds, milliseconds or microseconds, normalised to milliseconds.
fn scale(value: f64) -> i64 {
    if value <= 0.0 {
        0
    } else if value < 1e11 {
        (value * 1000.0) as i64
    } else if value < 1e14 {
        value as i64
    } else {
        (value / 1000.0) as i64
    }
}

/// Many tools nest the clock one level down, so look inside a timestamp object.
fn time_deep(value: &Value) -> i64 {
    let Some(map) = value.as_object() else { return time_of(value) };
    let mut best = 0;
    for (name, v) in map {
        let key = norm(name);
        if !matches!(
            key.as_str(),
            "created"
                | "createdat"
                | "completed"
                | "completedat"
                | "timestamp"
                | "ts"
                | "time"
                | "date"
                | "updated"
                | "updatedat"
        ) {
            continue;
        }
        let ts = time_of(v);
        if ts > best {
            best = ts;
        }
    }
    best
}

fn project(path: &str) -> String {
    let trimmed = path.replace('/', "\\");
    let trimmed = trimmed.trim_end_matches('\\');
    let name = trimmed.rsplit('\\').next().unwrap_or("").trim();
    if name.is_empty() { "(unknown)".into() } else { name.to_string() }
}

/// FNV-1a over the lowercased path: stable across runs, so re-scans overwrite the
/// same rows instead of duplicating them.
fn hash(path: &str) -> String {
    let mut h: u64 = 14_695_981_039_346_656_037;
    for b in path.chars() {
        let c = b.to_ascii_lowercase() as u32;
        h ^= c as u64;
        h = h.wrapping_mul(1_099_511_628_211);
    }
    format!("{h:016x}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Query;

    const FALLBACK: i64 = 1_700_000_000_000;

    fn run(json: &str) -> Vec<UsageRow> {
        let value: Value = serde_json::from_str(json).expect("test json");
        let pricing = Pricing::new();
        let mut line = LineCtx {
            tool: "gemini-cli",
            file_id: "f1",
            fallback: FALLBACK,
            no: 3,
            ordinal: 0,
            rows: Vec::new(),
        };
        let ctx = Ctx { ts: FALLBACK, ..Default::default() };
        harvest(&value, "", &ctx, &mut line, 0, &pricing);
        line.rows
    }

    #[test]
    fn anthropic_shaped_usage_becomes_one_row() {
        let rows = run(r#"{"timestamp":"2026-01-02T03:04:05Z","model":"claude-sonnet-4-5",
            "sessionId":"sess-1","cwd":"C:\\work\\haname-backend",
            "usage":{"input_tokens":100,"output_tokens":20,"cache_read_input_tokens":900}}"#);
        assert_eq!(rows.len(), 1, "one usage object, one row");
        let r = &rows[0];
        assert_eq!(r.input, 100);
        assert_eq!(r.output, 20);
        assert_eq!(r.cache_read, 900);
        assert_eq!(r.reasoning, 0);
        assert_eq!(r.session, "sess-1");
        assert_eq!(r.model, "claude-sonnet-4-5");
        assert_eq!(r.project, "haname-backend");
        assert_eq!(r.source, "gemini-cli");
        // 2026-01-02T03:04:05Z in ms
        assert_eq!(r.ts, 1_767_323_045_000);
        assert!(r.cost > 0.0, "known model must be priced");
        assert_eq!(r.id, "gemini-cli:f1:3:0");
    }

    #[test]
    fn openai_cached_tokens_are_not_double_counted() {
        let rows = run(r#"{"usage":{"prompt_tokens":1000,"completion_tokens":50,
            "prompt_tokens_details":{"cached_tokens":800}}}"#);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].cache_read, 800);
        assert_eq!(rows[0].input, 200, "prompt tokens already include the cached ones");
        assert_eq!(rows[0].output, 50);
        assert_eq!(rows[0].total(), 1050);
    }

    #[test]
    fn cache_containers_are_read_in_both_directions() {
        let rows = run(r#"{"usage":{"input":100,"output":20,"cache":{"read":900,"write":30}}}"#);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].cache_read, 900);
        assert_eq!(rows[0].cache_write, 30);
        assert_eq!(rows[0].total(), 1050);
    }

    #[test]
    fn context_is_inherited_from_ancestors() {
        let rows = run(r#"{"model":"gemini-2.5-pro","session_id":"chat-9","messages":[
            {"usage":{"input_tokens":10,"output_tokens":2}},
            {"usage":{"input_tokens":11,"output_tokens":3}}]}"#);
        assert_eq!(rows.len(), 2, "one row per usage object");
        assert_eq!(rows[0].model, "gemini-2.5-pro");
        assert_eq!(rows[0].session, "chat-9");
        assert_eq!(rows[0].total(), 12);
        assert_eq!(rows[1].total(), 14);
        assert_ne!(rows[0].id, rows[1].id, "ordinals keep ids unique");
        assert_eq!(rows[1].id, "gemini-cli:f1:3:1");
    }

    #[test]
    fn emitting_stops_descent_so_nothing_is_counted_twice() {
        let rows = run(r#"{"usage":{"input_tokens":10,"output_tokens":2},
            "provider_usage":{"input_tokens":10,"output_tokens":2}}"#);
        assert_eq!(rows.len(), 2, "two separate usage objects, one row each");
        let total: i64 = rows.iter().map(|r| r.total()).sum();
        assert_eq!(total, 24);
    }

    #[test]
    fn single_counts_need_a_usage_context() {
        assert!(run(r#"{"result":{"input":5}}"#).is_empty());
        assert_eq!(
            run(r#"{"usage":{"input":5}}"#).len(),
            1,
            "a `usage` object is a record even with one count"
        );
    }

    #[test]
    fn zero_total_records_are_dropped() {
        assert!(run(r#"{"usage":{"input":0,"output":0}}"#).is_empty());
    }

    #[test]
    fn key_spellings_normalise_to_the_same_bucket() {
        let cases = [
            ("input_tokens", Kind::Input),
            ("prompt_tokens", Kind::Input),
            ("inputTokenCount", Kind::Input),
            ("completion_tokens", Kind::Output),
            ("outputTokenCount", Kind::Output),
            ("reasoning_output_tokens", Kind::Reasoning),
            ("cached_input_tokens", Kind::CacheRead),
            ("cache_creation_input_tokens", Kind::CacheWrite),
        ];
        for (name, expected) in cases {
            assert_eq!(classify(&norm(name), ""), expected, "{name}");
        }
        assert_eq!(classify(&norm("total_tokens"), ""), Kind::None);
        assert_eq!(classify("read", "cache"), Kind::CacheRead);
        assert_eq!(classify("write", "cache"), Kind::CacheWrite);
    }

    #[test]
    fn timestamps_accept_seconds_millis_micros_and_iso() {
        assert_eq!(scale(1_700_000_000.0), 1_700_000_000_000);
        assert_eq!(scale(1_700_000_000_000.0), 1_700_000_000_000);
        assert_eq!(scale(1_700_000_000_000_000.0), 1_700_000_000_000);
        assert_eq!(scale(0.0), 0);
        assert_eq!(time_of(&Value::String("2026-01-02T03:04:05Z".into())), 1_767_323_045_000);
        assert_eq!(time_of(&Value::from(1_767_323_045i64)), 1_767_323_045_000);
        assert_eq!(time_of(&Value::String("not a date".into())), 0);
        // Nested clocks resolve to the newest value.
        let nested: Value = serde_json::from_str(r#"{"created":1700000000,"completed":1700000100}"#).unwrap();
        assert_eq!(time_deep(&nested), 1_700_000_100_000);
    }

    #[test]
    fn file_hashes_are_stable_and_case_insensitive() {
        let a = hash("C:\\Users\\hi\\.gemini\\tmp\\session.jsonl");
        let b = hash("c:\\users\\hi\\.gemini\\tmp\\SESSION.JSONL");
        assert_eq!(a, b, "Windows paths are case-insensitive");
        assert_ne!(a, hash("C:\\Users\\hi\\.gemini\\tmp\\other.jsonl"));
        assert_eq!(a.len(), 16);
        assert_eq!(a, hash("C:\\Users\\hi\\.gemini\\tmp\\session.jsonl"), "same input, same id");
    }

    #[test]
    fn malformed_documents_yield_no_rows() {
        let pricing = Pricing::new();
        let agent = crate::agents::get("gemini-cli").expect("agent");
        let mut batch: Vec<UsageRow> = Vec::new();
        harvest_doc(b"{not json", 1, agent, "f1", FALLBACK, &pricing, &mut batch);
        harvest_doc(b"", 1, agent, "f1", FALLBACK, &pricing, &mut batch);
        harvest_doc(b"[1,2,3]", 1, agent, "f1", FALLBACK, &pricing, &mut batch);
        harvest_doc(b"null", 1, agent, "f1", FALLBACK, &pricing, &mut batch);
        assert!(batch.is_empty());
    }

    #[test]
    fn path_like_projects_keep_only_the_folder_name() {
        assert_eq!(project("C:\\work\\haname-backend\\"), "haname-backend");
        assert_eq!(project("/home/hi/tokglass"), "tokglass");
        assert_eq!(project(""), "(unknown)");
    }
    struct Dir(std::path::PathBuf);

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn temp_dir(tag: &str) -> Dir {
        let dir = crate::time::temp_path(tag, "dir");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        Dir(dir)
    }

    fn temp_store(tag: &str) -> (Store, std::path::PathBuf) {
        let path = crate::time::temp_path(tag, "db");
        let _ = std::fs::remove_file(&path);
        (Store::open(&path).expect("store"), path)
    }

    #[test]
    fn file_import_is_incremental_and_idempotent() {
        let dir = temp_dir("universal");
        let (store, db) = temp_store("universal-db");
        let pricing = Pricing::new();
        let agent = crate::agents::get("gemini-cli").expect("agent");

        let file = dir.0.join("session.jsonl");
        let line = |n: i64| {
            format!(
                "{{\"model\":\"gemini-2.5-pro\",\"usage\":{{\"input_tokens\":{n},\"output_tokens\":1}}}}\n"
            )
        };
        std::fs::write(&file, format!("{}{}{}", line(10), line(20), line(30))).unwrap();

        let (rows, detected) = scan_paths(&store, &pricing, agent, std::slice::from_ref(&file), false).unwrap();
        assert!(detected);
        assert_eq!(rows, 3);
        assert_eq!(store.count(), 3);

        // Nothing changed: a refresh must read nothing and add nothing.
        let (rows, _) = scan_paths(&store, &pricing, agent, std::slice::from_ref(&file), false).unwrap();
        assert_eq!(rows, 0);
        assert_eq!(store.count(), 3);

        // Appending one line imports exactly one row.
        let mut text = std::fs::read_to_string(&file).unwrap();
        text.push_str(&line(40));
        std::fs::write(&file, text).unwrap();
        let (rows, _) = scan_paths(&store, &pricing, agent, std::slice::from_ref(&file), false).unwrap();
        assert_eq!(rows, 1, "only the appended line is read; the cursor remembers the rest");
        assert_eq!(store.count(), 4, "but the three existing ids are updated in place");

        // A forced rescan re-reads but still must not duplicate.
        let (_, _) = scan_paths(&store, &pricing, agent, std::slice::from_ref(&file), true).unwrap();
        assert_eq!(store.count(), 4);

        let totals = store.totals(&Query {
            from: "2000-01-01".into(),
            to: "2999-12-31".into(),
            ..Default::default()
        });
        assert_eq!(totals.input, 100);
        assert_eq!(totals.messages, 4);

        drop(store);
        let _ = std::fs::remove_file(db);
    }

    #[test]
    fn partially_written_lines_do_not_break_a_scan() {
        let dir = temp_dir("partial");
        let (store, db) = temp_store("partial");
        let pricing = Pricing::new();
        let agent = crate::agents::get("gemini-cli").expect("agent");

        let file = dir.0.join("live.jsonl");
        // One complete record, then a half-written one (the writer has not
        // flushed the newline yet).
        let text = "{\"usage\":{\"input_tokens\":5,\"output_tokens\":1}}\n{\"usage\":{\"input_tok";
        std::fs::write(&file, text).unwrap();

        let (rows, _) = scan_paths(&store, &pricing, agent, std::slice::from_ref(&file), false).unwrap();
        assert_eq!(rows, 1, "the complete line is imported");
        assert_eq!(store.count(), 1, "the half-written line is skipped");

        drop(store);
        let _ = std::fs::remove_file(db);
    }

    #[test]
    fn nested_folders_are_walked_but_noise_is_skipped() {
        let dir = temp_dir("walk");
        let (store, db) = temp_store("walk");
        let pricing = Pricing::new();
        let agent = crate::agents::get("gemini-cli").expect("agent");

        std::fs::create_dir_all(dir.0.join("nested")).unwrap();
        std::fs::create_dir_all(dir.0.join("node_modules")).unwrap();
        std::fs::write(
            dir.0.join("nested").join("a.jsonl"),
            "{\"usage\":{\"input_tokens\":3,\"output_tokens\":1}}\n",
        )
        .unwrap();
        std::fs::write(
            dir.0.join("node_modules").join("ignored.jsonl"),
            "{\"usage\":{\"input_tokens\":99,\"output_tokens\":1}}\n",
        )
        .unwrap();
        std::fs::write(dir.0.join("notes.txt"), "not a transcript").unwrap();

        let (rows, _) = scan_paths(&store, &pricing, agent, std::slice::from_ref(&dir.0), false).unwrap();
        assert_eq!(rows, 1, "nested file only; node_modules and .txt skipped");
        assert_eq!(store.count(), 1);

        drop(store);
        let _ = std::fs::remove_file(db);
    }
}
