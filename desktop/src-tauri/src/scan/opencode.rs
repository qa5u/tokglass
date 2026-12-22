//! OpenCode: read straight out of its SQLite database, read-only, with a
//! time-updated cursor so a refresh only touches new messages.

use crate::model::UsageRow;
use crate::pricing::Pricing;
use crate::store::Store;
use crate::time;
use rusqlite::{Connection, OpenFlags};
use std::collections::HashMap;
use std::path::PathBuf;

pub fn scan(store: &Store, pricing: &Pricing, force: bool) -> Result<(i64, bool), String> {
    let Some(db) = db_path() else { return Ok((0, false)) };
    let conn = open(&db)?;

    if !table_exists(&conn, "session_message") {
        return Err("OpenCode schema not recognised".into());
    }

    let mut projects: HashMap<String, String> = HashMap::new();
    if let Ok(mut st) = conn.prepare("select id, coalesce(nullif(name,''), worktree, '') from project") {
        if let Ok(rows) = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))) {
            for (id, label) in rows.flatten() {
                if label.is_empty() {
                    continue;
                }
                projects.insert(id, basename(&label));
            }
        }
    }

    let mut session_project: HashMap<String, String> = HashMap::new();
    // Older OpenCode builds used `session`; newer ones `session_v2`.
    let sql = if table_exists(&conn, "session_v2") {
        "select id, project_id, coalesce(directory,'') from session_v2"
    } else {
        "select id, project_id, coalesce(directory,'') from session"
    };
    if let Ok(mut st) = conn.prepare(sql) {
        if let Ok(rows) = st.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        }) {
            for (sid, pid, dir) in rows.flatten() {
                let mut label = projects.get(&pid).cloned().unwrap_or_default();
                if label.is_empty() && !dir.is_empty() {
                    label = basename(&dir);
                }
                session_project.insert(sid, if label.is_empty() { "(no project)".into() } else { label });
            }
        }
    }

    let cursor_key = "cursor:opencode";
    let cursor = if force {
        0
    } else {
        store.meta_get(cursor_key).and_then(|v| v.parse::<i64>().ok()).unwrap_or(0)
    };
    let mut max_seen = cursor;

    let mut st = conn
        .prepare(
            "select id, session_id, time_created, time_updated, cast(data as blob)
             from session_message
             where type='assistant' and time_updated >= ?1
             order by time_updated",
        )
        .map_err(|e| e.to_string())?;

    let mut batch: Vec<UsageRow> = Vec::with_capacity(1024);
    let mut total = 0i64;

    let rows = st
        .query_map([cursor], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, Vec<u8>>(4)?,
            ))
        })
        .map_err(|e| e.to_string())?;

    for row in rows {
        let Ok((id, sid, created, updated, data)) = row else { continue };
        if updated > max_seen {
            max_seen = updated;
        }
        let Some(m) = parse_message(&data) else { continue };
        if !m.has_tokens || m.total() == 0 {
            continue;
        }
        let ts = if m.completed > 0 {
            m.completed
        } else if m.created > 0 {
            m.created
        } else {
            created
        };
        let project = session_project
            .get(&sid)
            .cloned()
            .unwrap_or_else(|| "(no project)".into());
        let cost = pricing.cost(
            &m.model,
            m.input,
            m.output,
            m.reasoning,
            m.cache_read,
            m.cache_write,
            m.cost,
        );
        batch.push(UsageRow {
            id: format!("opencode:{id}"),
            source: "opencode".into(),
            session: sid,
            project,
            model: m.model,
            provider: m.provider,
            ts,
            hour: time::local_hour(ts),
            day: time::local_day(ts),
            input: m.input,
            output: m.output,
            reasoning: m.reasoning,
            cache_read: m.cache_read,
            cache_write: m.cache_write,
            cost,
        });
        if batch.len() >= 1024 {
            total += store.upsert(&batch) as i64;
            batch.clear();
        }
    }
    if !batch.is_empty() {
        total += store.upsert(&batch) as i64;
    }
    store.meta_set(cursor_key, &max_seen.to_string());
    Ok((total, true))
}

fn db_path() -> Option<PathBuf> {
    if let Ok(dir) = std::env::var("OPENCODE_DATA_DIR") {
        let p = PathBuf::from(dir).join("opencode.db");
        if p.exists() {
            return Some(p);
        }
    }
    if let Ok(xdg) = std::env::var("XDG_DATA_HOME") {
        let p = PathBuf::from(xdg).join("opencode").join("opencode.db");
        if p.exists() {
            return Some(p);
        }
    }
    let home = crate::paths::home().join(".local").join("share").join("opencode").join("opencode.db");
    home.exists().then_some(home)
}

fn open(path: &PathBuf) -> Result<Connection, String> {
    let read_only = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    );
    if let Ok(c) = read_only {
        return Ok(c);
    }
    // A WAL database occasionally refuses read-only attachment; we only SELECT.
    Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)
        .map_err(|e| e.to_string())
}

fn table_exists(conn: &Connection, name: &str) -> bool {
    conn.query_row(
        "select count(*) from sqlite_master where type='table' and name=?1",
        [name],
        |r| r.get::<_, i64>(0),
    )
    .map(|n| n > 0)
    .unwrap_or(false)
}

fn basename(path: &str) -> String {
    let trimmed = path.replace('/', "\\");
    let trimmed = trimmed.trim_end_matches('\\');
    trimmed.rsplit('\\').next().unwrap_or("").trim().to_string()
}

#[derive(Default)]
struct Msg {
    created: i64,
    completed: i64,
    input: i64,
    output: i64,
    reasoning: i64,
    cache_read: i64,
    cache_write: i64,
    cost: f64,
    model: String,
    provider: String,
    has_tokens: bool,
}

impl Msg {
    fn total(&self) -> i64 {
        self.input + self.output + self.reasoning + self.cache_read + self.cache_write
    }
}

fn num(v: Option<&serde_json::Value>) -> Option<i64> {
    match v? {
        serde_json::Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)),
        serde_json::Value::String(s) => s.parse::<i64>().ok(),
        _ => None,
    }
}

fn parse_message(bytes: &[u8]) -> Option<Msg> {
    let v: serde_json::Value = serde_json::from_slice(bytes).ok()?;
    let obj = v.as_object()?;
    let mut m = Msg::default();

    if let Some(t) = obj.get("time").and_then(|t| t.as_object()) {
        m.created = num(t.get("created")).unwrap_or(0);
        m.completed = num(t.get("completed")).unwrap_or(0);
    }
    if let Some(tokens) = obj.get("tokens").and_then(|t| t.as_object()) {
        if let Some(n) = num(tokens.get("input")) {
            m.input = n;
            m.has_tokens = true;
        }
        if let Some(n) = num(tokens.get("output")) {
            m.output = n;
            m.has_tokens = true;
        }
        if let Some(n) = num(tokens.get("reasoning")) {
            m.reasoning = n;
            m.has_tokens = true;
        }
        if let Some(cache) = tokens.get("cache").and_then(|c| c.as_object()) {
            if let Some(n) = num(cache.get("read")) {
                m.cache_read = n;
                m.has_tokens = true;
            }
            if let Some(n) = num(cache.get("write")) {
                m.cache_write = n;
                m.has_tokens = true;
            }
        }
    }
    if let Some(model) = obj.get("model").and_then(|m| m.as_object()) {
        if let Some(id) = model.get("id").and_then(|v| v.as_str()) {
            m.model = id.to_string();
        }
        if let Some(p) = model.get("providerID").and_then(|v| v.as_str()) {
            m.provider = p.to_string();
        }
    }
    if let Some(c) = obj.get("cost").and_then(|c| c.as_f64()) {
        m.cost = c;
    }
    Some(m)
}
