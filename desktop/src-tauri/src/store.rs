//! The store. One row per assistant message, written once, so every screen is an
//! indexed SQL aggregate instead of a re-scan of hundreds of megabytes of JSON.
//!
//! The schema is byte-for-byte the one the original tracker wrote, so existing
//! history keeps working without a migration step.

use crate::model::*;
use rusqlite::{params_from_iter, types::Value as V, Connection, OptionalExtension};
use std::path::Path;
use std::sync::Mutex;

pub struct Store {
    conn: Mutex<Connection>,
}

#[derive(Clone, Debug, Default)]
pub struct SourceStat {
    pub id: String,
    pub total: i64,
    pub cost: f64,
    pub messages: i64,
    pub sessions: i64,
    pub last_ts: i64,
    pub first_day: String,
    pub last_day: String,
}

#[derive(Clone, Debug, Default)]
pub struct AgentState {
    pub id: String,
    pub enabled: bool,
    pub last_scan: i64,
    pub last_rows: i64,
    pub last_error: String,
}

impl Store {
    pub fn open(path: &Path) -> rusqlite::Result<Self> {
        let conn = Connection::open(path)?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        conn.execute_batch(
            "pragma journal_mode=wal;
             pragma synchronous=normal;
             pragma temp_store=memory;
             pragma cache_size=-8000;
             pragma mmap_size=0;",
        )?;
        conn.execute_batch(
            "create table if not exists usage(
               id text primary key,
               source text not null,
               session text not null default '',
               project text not null default '',
               model text not null default '',
               provider text not null default '',
               ts integer not null,
               hour integer not null,
               day text not null,
               input integer not null default 0,
               output integer not null default 0,
               reasoning integer not null default 0,
               cache_read integer not null default 0,
               cache_write integer not null default 0,
               cost real not null default 0
             );
             create index if not exists ix_usage_day on usage(day);
             create index if not exists ix_usage_ts on usage(ts);
             create index if not exists ix_usage_source on usage(source);
             create index if not exists ix_usage_session on usage(session);
             create table if not exists meta(key text primary key, value text not null);
             create table if not exists files(path text primary key, len integer not null, mtime integer not null);
             create table if not exists agent_state(
               id text primary key,
               enabled integer not null default 1,
               last_scan integer not null default 0,
               last_rows integer not null default 0,
               last_error text not null default ''
             );
             create table if not exists scans(
               id integer primary key autoincrement,
               at integer not null,
               ms integer not null,
               rows integer not null,
               cold integer not null default 0
             );",
        )?;
        Ok(Self { conn: Mutex::new(conn) })
    }

    // ------------------------------------------------------------------ meta

    pub fn meta_get(&self, key: &str) -> Option<String> {
        let conn = self.conn.lock().ok()?;
        conn.query_row("select value from meta where key=?1", [key], |r| r.get::<_, String>(0))
            .optional()
            .ok()
            .flatten()
    }

    pub fn meta_set(&self, key: &str, value: &str) {
        if let Ok(conn) = self.conn.lock() {
            let _ = conn.execute(
                "insert into meta(key,value) values(?1,?2) on conflict(key) do update set value=?2",
                [key, value],
            );
        }
    }

    // ----------------------------------------------------------------- files

    pub fn file_state(&self, path: &str) -> Option<(i64, i64)> {
        let conn = self.conn.lock().ok()?;
        conn.query_row("select len,mtime from files where path=?1", [path], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))
        })
        .optional()
        .ok()
        .flatten()
    }

    pub fn file_set(&self, path: &str, len: i64, mtime: i64) {
        if let Ok(conn) = self.conn.lock() {
            let _ = conn.execute(
                "insert into files(path,len,mtime) values(?1,?2,?3)
                 on conflict(path) do update set len=?2, mtime=?3",
                rusqlite::params![path, len, mtime],
            );
        }
    }

    // ------------------------------------------------------------------ rows

    /// Insert or update a batch in one transaction. Returns rows touched.
    pub fn upsert(&self, rows: &[UsageRow]) -> usize {
        if rows.is_empty() {
            return 0;
        }
        let Ok(mut conn) = self.conn.lock() else { return 0 };
        let tx = match conn.transaction() {
            Ok(t) => t,
            Err(_) => return 0,
        };
        let mut n = 0;
        {
            let Ok(mut st) = tx.prepare_cached(
                "insert into usage(id,source,session,project,model,provider,ts,hour,day,input,output,reasoning,cache_read,cache_write,cost)
                 values(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15)
                 on conflict(id) do update set
                   session=?3, project=?4, model=?5, provider=?6, ts=?7, hour=?8, day=?9,
                   input=?10, output=?11, reasoning=?12, cache_read=?13, cache_write=?14, cost=?15",
            ) else { return 0 };
            for r in rows {
                if st
                    .execute(rusqlite::params![
                        r.id, r.source, r.session, r.project, r.model, r.provider, r.ts, r.hour, r.day,
                        r.input, r.output, r.reasoning, r.cache_read, r.cache_write, r.cost
                    ])
                    .is_ok()
                {
                    n += 1;
                }
            }
        }
        let _ = tx.commit();
        n
    }

    pub fn count(&self) -> i64 {
        let Ok(conn) = self.conn.lock() else { return 0 };
        conn.query_row("select count(*) from usage", [], |r| r.get(0)).unwrap_or(0)
    }

    pub fn range(&self) -> (Option<String>, Option<String>) {
        let Ok(conn) = self.conn.lock() else { return (None, None) };
        conn.query_row("select min(day), max(day) from usage", [], |r| {
            Ok((r.get::<_, Option<String>>(0)?, r.get::<_, Option<String>>(1)?))
        })
        .unwrap_or((None, None))
    }

    pub fn db_bytes(&self) -> u64 {
        let mut total = 0;
        for suffix in ["", "-wal"] {
            let p = crate::paths::cache_db();
            let p = if suffix.is_empty() { p } else { p.with_file_name(format!("cache.db{suffix}")) };
            if let Ok(m) = std::fs::metadata(p) {
                total += m.len();
            }
        }
        total
    }

    // ------------------------------------------------------------- aggregates

    fn clause(q: &Query) -> (String, Vec<V>) {
        let mut w = String::from("where day>=? and day<=?");
        let mut vals: Vec<V> = vec![V::Text(q.from.clone()), V::Text(q.to.clone())];
        if !q.source.is_empty() {
            w.push_str(" and source=?");
            vals.push(V::Text(q.source.clone()));
        }
        if !q.provider.is_empty() {
            w.push_str(" and provider=?");
            vals.push(V::Text(q.provider.clone()));
        }
        if !q.model.is_empty() {
            w.push_str(" and model=?");
            vals.push(V::Text(q.model.clone()));
        }
        if !q.project.is_empty() {
            w.push_str(" and project=?");
            vals.push(V::Text(q.project.clone()));
        }
        if !q.session.is_empty() {
            w.push_str(" and session=?");
            vals.push(V::Text(q.session.clone()));
        }
        (w, vals)
    }

    pub fn totals(&self, q: &Query) -> Totals {
        let (w, vals) = Self::clause(q);
        let sql = format!(
            "select coalesce(sum(input),0),coalesce(sum(output),0),coalesce(sum(reasoning),0),
                    coalesce(sum(cache_read),0),coalesce(sum(cache_write),0),coalesce(sum(cost),0),
                    count(*),count(distinct session),count(distinct day)
             from usage {w}"
        );
        let Ok(conn) = self.conn.lock() else { return Totals::default() };
        match conn.query_row(&sql, params_from_iter(vals.iter()), |r| {
            Ok(Totals {
                input: r.get(0)?,
                output: r.get(1)?,
                reasoning: r.get(2)?,
                cache_read: r.get(3)?,
                cache_write: r.get(4)?,
                cost: r.get(5)?,
                messages: r.get(6)?,
                sessions: r.get(7)?,
                active_days: r.get(8)?,
            })
        }) {
            Ok(t) => t,
            Err(e) => {
                // Never let a query bug look like "the user has no usage".
                eprintln!("tokglass: totals query failed: {e}");
                Totals::default()
            }
        }
    }

    /// The largest single request in the window: what the model actually had to
    /// hold in context. A per-row max, not a sum, so it can be compared to a
    /// model's context window.
    pub fn max_context(&self, q: &Query) -> i64 {
        let (w, vals) = Self::clause(q);
        let sql = format!(
            "select coalesce(max(input+cache_read+cache_write),0) from usage {w}"
        );
        let Ok(conn) = self.conn.lock() else { return 0 };
        conn.query_row(&sql, params_from_iter(vals.iter()), |r| r.get::<_, i64>(0))
            .unwrap_or_else(|e| {
                eprintln!("tokglass: max_context failed: {e}");
                0
            })
    }

    pub fn days(&self, q: &Query) -> Vec<DayStat> {
        let (w, vals) = Self::clause(q);
        let sql = format!(
            "select day,coalesce(sum(input),0),coalesce(sum(output),0),coalesce(sum(reasoning),0),
                    coalesce(sum(cache_read),0),coalesce(sum(cache_write),0),coalesce(sum(cost),0),count(*)
             from usage {w} group by day order by day"
        );
        let Ok(conn) = self.conn.lock() else { return vec![] };
        let Ok(mut st) = conn.prepare(&sql) else { return vec![] };
        let rows = st.query_map(params_from_iter(vals.iter()), |r| {
            Ok(DayStat {
                day: r.get(0)?,
                input: r.get(1)?,
                output: r.get(2)?,
                reasoning: r.get(3)?,
                cache_read: r.get(4)?,
                cache_write: r.get(5)?,
                cost: r.get(6)?,
                messages: r.get(7)?,
            })
        });
        match rows {
            Ok(it) => it.filter_map(|r| r.ok()).collect(),
            Err(e) => {
                eprintln!("tokglass: query failed: {e}");
                vec![]
            }
        }
    }

    /// `dim` must be one of source|provider|model|project.
    pub fn group_by(&self, q: &Query, dim: &str, limit: i64) -> Vec<GroupStat> {
        let col = match dim {
            "source" => "source",
            "provider" => "provider",
            "model" => "model",
            "project" => "project",
            _ => return vec![],
        };
        let (w, mut vals) = Self::clause(q);
        vals.push(V::Integer(limit));
        let sql = format!(
            "select {col},coalesce(sum(input),0),coalesce(sum(output),0),coalesce(sum(reasoning),0),
                    coalesce(sum(cache_read),0),coalesce(sum(cache_write),0),coalesce(sum(cost),0),
                    count(*),count(distinct session)
             from usage {w}
             group by {col}
             order by (coalesce(sum(input),0)+coalesce(sum(output),0)+coalesce(sum(reasoning),0)
                       +coalesce(sum(cache_read),0)+coalesce(sum(cache_write),0)) desc
             limit ?"
        );
        let Ok(conn) = self.conn.lock() else { return vec![] };
        let Ok(mut st) = conn.prepare(&sql) else { return vec![] };
        let rows = st.query_map(params_from_iter(vals.iter()), |r| {
            let key: String = r.get(0)?;
            Ok(GroupStat {
                label: key.clone(),
                key,
                input: r.get(1)?,
                output: r.get(2)?,
                reasoning: r.get(3)?,
                cache_read: r.get(4)?,
                cache_write: r.get(5)?,
                cost: r.get(6)?,
                messages: r.get(7)?,
                sessions: r.get(8)?,
            })
        });
        match rows {
            Ok(it) => it.filter_map(|r| r.ok()).collect(),
            Err(e) => {
                eprintln!("tokglass: query failed: {e}");
                vec![]
            }
        }
    }

    /// Tokens and messages per hour of the local day, 0..23.
    pub fn hours(&self, q: &Query) -> Vec<i64> {
        let mut out = vec![0i64; 24];
        let (w, vals) = Self::clause(q);
        let sql = format!(
            "select hour,coalesce(sum(input+output+reasoning+cache_read+cache_write),0)
             from usage {w} group by hour"
        );
        let Ok(conn) = self.conn.lock() else { return out };
        let Ok(mut st) = conn.prepare(&sql) else { return out };
        if let Ok(rows) = st.query_map(params_from_iter(vals.iter()), |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))
        }) {
            for row in rows.flatten() {
                if row.0 >= 0 && row.0 < 24 {
                    out[row.0 as usize] = row.1;
                }
            }
        }
        out
    }

    /// Per-day message counts, used for peak requests/day.
    pub fn peak_day(&self, q: &Query) -> (String, i64) {
        let (w, vals) = Self::clause(q);
        let sql = format!("select day, count(*) c from usage {w} group by day order by c desc limit 1");
        let Ok(conn) = self.conn.lock() else { return (String::new(), 0) };
        conn.query_row(&sql, params_from_iter(vals.iter()), |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
        })
        .unwrap_or_default()
    }

    pub fn sessions(&self, q: &Query, search: &str, limit: i64, offset: i64) -> Vec<SessionStat> {
        let (w, mut vals) = Self::clause(q);
        let mut sql = format!(
            "select session,source,provider,model,project,min(ts),max(ts),
                    coalesce(sum(input),0),coalesce(sum(output),0),coalesce(sum(reasoning),0),
                    coalesce(sum(cache_read),0),coalesce(sum(cache_write),0),coalesce(sum(cost),0),count(*)
             from usage {w} and session<>''"
        );
        if !search.is_empty() {
            sql.push_str(" and (session like ? or project like ? or model like ? or source like ?)");
            let like = format!("%{search}%");
            for _ in 0..4 {
                vals.push(V::Text(like.clone()));
            }
        }
        sql.push_str(" group by session order by max(ts) desc limit ? offset ?");
        vals.push(V::Integer(limit));
        vals.push(V::Integer(offset));

        let Ok(conn) = self.conn.lock() else { return vec![] };
        let Ok(mut st) = conn.prepare(&sql) else { return vec![] };
        let rows = st.query_map(params_from_iter(vals.iter()), |r| {
            Ok(SessionStat {
                id: r.get(0)?,
                source: r.get(1)?,
                provider: r.get(2)?,
                model: r.get(3)?,
                project: r.get(4)?,
                first: r.get(5)?,
                last: r.get(6)?,
                input: r.get(7)?,
                output: r.get(8)?,
                reasoning: r.get(9)?,
                cache_read: r.get(10)?,
                cache_write: r.get(11)?,
                cost: r.get(12)?,
                messages: r.get(13)?,
            })
        });
        match rows {
            Ok(it) => it.filter_map(|r| r.ok()).collect(),
            Err(e) => {
                eprintln!("tokglass: query failed: {e}");
                vec![]
            }
        }
    }

    pub fn session_count(&self, q: &Query, search: &str) -> i64 {
        let (w, mut vals) = Self::clause(q);
        let mut sql = format!("select count(distinct session) from usage {w} and session<>''");
        if !search.is_empty() {
            sql.push_str(" and (session like ? or project like ? or model like ? or source like ?)");
            let like = format!("%{search}%");
            for _ in 0..4 {
                vals.push(V::Text(like.clone()));
            }
        }
        let Ok(conn) = self.conn.lock() else { return 0 };
        conn.query_row(&sql, params_from_iter(vals.iter()), |r| r.get(0)).unwrap_or(0)
    }

    /// Day-by-day and model-by-model breakdown for one session.
    pub fn session_detail(&self, id: &str) -> (Totals, Vec<DayStat>, Vec<GroupStat>) {
        let q = Query { from: "0000-00-00".into(), to: "9999-99-99".into(), ..Default::default() };
        let (w, mut vals) = Self::clause(&q);
        vals.push(V::Text(id.to_string()));
        let totals_sql = format!(
            "select coalesce(sum(input),0),coalesce(sum(output),0),coalesce(sum(reasoning),0),
                    coalesce(sum(cache_read),0),coalesce(sum(cache_write),0),coalesce(sum(cost),0),
                    count(*),count(distinct session),count(distinct day)
             from usage {w} and session=?"
        );
        let days_sql = format!(
            "select day,coalesce(sum(input),0),coalesce(sum(output),0),coalesce(sum(reasoning),0),
                    coalesce(sum(cache_read),0),coalesce(sum(cache_write),0),coalesce(sum(cost),0),count(*)
             from usage {w} and session=? group by day order by day"
        );
        let models_sql = format!(
            "select model,coalesce(sum(input),0),coalesce(sum(output),0),coalesce(sum(reasoning),0),
                    coalesce(sum(cache_read),0),coalesce(sum(cache_write),0),coalesce(sum(cost),0),
                    count(*),count(distinct session)
             from usage {w} and session=? group by model order by 2 desc limit 20"
        );
        let Ok(conn) = self.conn.lock() else { return (Totals::default(), vec![], vec![]) };
        let totals = conn
            .query_row(&totals_sql, params_from_iter(vals.iter()), |r| {
                Ok(Totals {
                    input: r.get(0)?,
                    output: r.get(1)?,
                    reasoning: r.get(2)?,
                    cache_read: r.get(3)?,
                    cache_write: r.get(4)?,
                    cost: r.get(5)?,
                    messages: r.get(6)?,
                    sessions: r.get(7)?,
                    active_days: r.get(8)?,
                })
            })
            .unwrap_or_default();

        let mut days = vec![];
        if let Ok(mut st) = conn.prepare(&days_sql) {
            if let Ok(rows) = st.query_map(params_from_iter(vals.iter()), |r| {
                Ok(DayStat {
                    day: r.get(0)?,
                    input: r.get(1)?,
                    output: r.get(2)?,
                    reasoning: r.get(3)?,
                    cache_read: r.get(4)?,
                    cache_write: r.get(5)?,
                    cost: r.get(6)?,
                    messages: r.get(7)?,
                })
            }) {
                days = rows.flatten().collect();
            }
        }
        let mut models = vec![];
        if let Ok(mut st) = conn.prepare(&models_sql) {
            if let Ok(rows) = st.query_map(params_from_iter(vals.iter()), |r| {
                let key: String = r.get(0)?;
                Ok(GroupStat {
                    label: key.clone(),
                    key,
                    input: r.get(1)?,
                    output: r.get(2)?,
                    reasoning: r.get(3)?,
                    cache_read: r.get(4)?,
                    cache_write: r.get(5)?,
                    cost: r.get(6)?,
                    messages: r.get(7)?,
                    sessions: r.get(8)?,
                })
            }) {
                models = rows.flatten().collect();
            }
        }
        (totals, days, models)
    }

    pub fn recent(&self, limit: i64) -> Vec<RecentRow> {
        let Ok(conn) = self.conn.lock() else { return vec![] };
        let Ok(mut st) = conn.prepare(
            "select ts,source,model,project,coalesce(cost,0),
                    (input+output+reasoning+cache_read+cache_write) t
             from usage order by ts desc limit ?1",
        ) else { return vec![] };
        let rows = st.query_map([limit], |r| {
            Ok(RecentRow {
                ts: r.get(0)?,
                source: r.get(1)?,
                model: r.get(2)?,
                project: r.get(3)?,
                cost: r.get(4)?,
                total: r.get(5)?,
            })
        });
        match rows {
            Ok(it) => it.filter_map(|r| r.ok()).collect(),
            Err(e) => {
                eprintln!("tokglass: query failed: {e}");
                vec![]
            }
        }
    }

    pub fn source_stats(&self) -> Vec<SourceStat> {
        let Ok(conn) = self.conn.lock() else { return vec![] };
        let Ok(mut st) = conn.prepare(
            "select source,
                    coalesce(sum(input+output+reasoning+cache_read+cache_write),0),
                    coalesce(sum(cost),0), count(*), count(distinct session), coalesce(max(ts),0),
                    coalesce(min(day),''), coalesce(max(day),'')
             from usage group by source",
        ) else { return vec![] };
        let rows = st.query_map([], |r| {
            Ok(SourceStat {
                id: r.get(0)?,
                total: r.get(1)?,
                cost: r.get(2)?,
                messages: r.get(3)?,
                sessions: r.get(4)?,
                last_ts: r.get(5)?,
                first_day: r.get(6)?,
                last_day: r.get(7)?,
            })
        });
        match rows {
            Ok(it) => it.filter_map(|r| r.ok()).collect(),
            Err(e) => {
                eprintln!("tokglass: query failed: {e}");
                vec![]
            }
        }
    }

    pub fn distinct(&self, dim: &str) -> Vec<String> {
        let col = match dim {
            "source" => "source",
            "provider" => "provider",
            "model" => "model",
            "project" => "project",
            _ => return vec![],
        };
        let Ok(conn) = self.conn.lock() else { return vec![] };
        let sql = format!("select distinct {col} from usage where {col}<>'' order by {col}");
        let Ok(mut st) = conn.prepare(&sql) else { return vec![] };
        let out = match st.query_map([], |r| r.get::<_, String>(0)) {
            Ok(rows) => rows.flatten().collect(),
            Err(e) => {
                eprintln!("tokglass: query failed: {e}");
                vec![]
            }
        };
        out
    }

    // ----------------------------------------------------------- agent state

    pub fn agent_states(&self) -> Vec<AgentState> {
        let Ok(conn) = self.conn.lock() else { return vec![] };
        let Ok(mut st) = conn.prepare("select id,enabled,last_scan,last_rows,last_error from agent_state")
        else { return vec![] };
        let rows = st.query_map([], |r| {
            Ok(AgentState {
                id: r.get(0)?,
                enabled: r.get::<_, i64>(1)? != 0,
                last_scan: r.get(2)?,
                last_rows: r.get(3)?,
                last_error: r.get(4)?,
            })
        });
        match rows {
            Ok(it) => it.filter_map(|r| r.ok()).collect(),
            Err(e) => {
                eprintln!("tokglass: query failed: {e}");
                vec![]
            }
        }
    }

    pub fn agent_state(&self, id: &str) -> Option<AgentState> {
        self.agent_states().into_iter().find(|s| s.id == id)
    }

    pub fn agent_enabled(&self, id: &str) -> bool {
        self.agent_state(id).map(|s| s.enabled).unwrap_or(true)
    }

    pub fn set_agent_enabled(&self, id: &str, enabled: bool) {
        if let Ok(conn) = self.conn.lock() {
            let _ = conn.execute(
                "insert into agent_state(id,enabled) values(?1,?2)
                 on conflict(id) do update set enabled=?2",
                rusqlite::params![id, if enabled { 1 } else { 0 }],
            );
        }
    }

    pub fn set_agent_result(&self, id: &str, rows: i64, error: Option<&str>) {
        let now = crate::time::now_ms();
        if let Ok(conn) = self.conn.lock() {
            let _ = conn.execute(
                "insert into agent_state(id,enabled,last_scan,last_rows,last_error) values(?1,1,?2,?3,?4)
                 on conflict(id) do update set last_scan=?2, last_rows=?3, last_error=?4",
                rusqlite::params![id, now, rows, error.unwrap_or("")],
            );
        }
    }

    pub fn record_scan(&self, ms: i64, rows: i64, cold: bool) {
        if let Ok(conn) = self.conn.lock() {
            let _ = conn.execute(
                "insert into scans(at,ms,rows,cold) values(?1,?2,?3,?4)",
                rusqlite::params![crate::time::now_ms(), ms, rows, if cold { 1 } else { 0 }],
            );
            let _ = conn.execute("delete from scans where id not in (select id from scans order by id desc limit 50)", []);
        }
    }

    pub fn last_scans(&self, limit: i64) -> Vec<(i64, i64, i64, bool)> {
        let Ok(conn) = self.conn.lock() else { return vec![] };
        let Ok(mut st) = conn.prepare("select at,ms,rows,cold from scans order by id desc limit ?1")
        else { return vec![] };
        let out = match st.query_map([limit], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get::<_, i64>(3)? != 0))
        }) {
            Ok(rows) => rows.flatten().collect(),
            Err(e) => {
                eprintln!("tokglass: query failed: {e}");
                vec![]
            }
        };
        out
    }

    /// Drop everything one source imported. Kept as a real operation (and covered
    /// by a test) so a future "forget this agent" action has an honest primitive.
    #[allow(dead_code)]
    pub fn remove_source(&self, source: &str) -> usize {
        let Ok(conn) = self.conn.lock() else { return 0 };
        conn.execute("delete from usage where source=?1", [source]).unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_store() -> (Store, std::path::PathBuf) {
        let path = crate::time::temp_path("store", "db");
        let _ = std::fs::remove_file(&path);
        let store = Store::open(&path).expect("open test store");
        (store, path)
    }

    fn row(
        id: &str,
        source: &str,
        session: &str,
        model: &str,
        day: &str,
        input: i64,
        output: i64,
        cache_read: i64,
        cost: f64,
    ) -> UsageRow {
        UsageRow {
            id: id.into(),
            source: source.into(),
            session: session.into(),
            project: "demo".into(),
            model: model.into(),
            provider: "anthropic".into(),
            ts: 1_700_000_000_000,
            hour: 12,
            day: day.into(),
            input,
            output,
            reasoning: 0,
            cache_read,
            cache_write: 0,
            cost,
        }
    }

    fn all() -> Query {
        Query { from: "2000-01-01".into(), to: "2999-12-31".into(), ..Default::default() }
    }

    #[test]
    fn upsert_is_idempotent_and_updates_in_place() {
        // The path is only here to keep the temp directory alive for the test.
        let (store, _path) = temp_store();
        let first = row("opencode:1", "opencode", "ses_a", "claude-sonnet-4-5", "2026-01-02", 10, 5, 0, 0.1);
        assert_eq!(store.upsert(&[first.clone()]), 1);
        assert_eq!(store.upsert(&[first.clone()]), 1);
        assert_eq!(store.count(), 1, "re-importing the same id must not duplicate");

        // A later scan may see completed numbers for the same message.
        let mut updated = first.clone();
        updated.output = 9;
        store.upsert(&[updated]);
        let totals = store.totals(&all());
        assert_eq!(store.count(), 1);
        assert_eq!(totals.output, 9, "the newer value wins");
    }

    #[test]
    fn missing_buckets_are_zero_not_absent() {
        let (store, path) = temp_store();
        let totals = store.totals(&all());
        assert_eq!(totals.total(), 0);
        assert_eq!(totals.messages, 0);
        assert_eq!(totals.cache_hit(), 0.0);
        assert_eq!(totals.avg_per_message(), 0.0);
        assert!(store.days(&all()).is_empty());
        assert_eq!(store.range(), (None, None));
        drop(store);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn aggregates_group_and_filter() {
        let (store, path) = temp_store();
        store.upsert(&[
            row("opencode:1", "opencode", "ses_a", "claude-sonnet-4-5", "2026-01-02", 100, 10, 900, 0.5),
            row("opencode:2", "opencode", "ses_a", "claude-sonnet-4-5", "2026-01-02", 50, 5, 450, 0.25),
            row("claude:1", "claude-code", "ses_b", "claude-opus-4-1", "2026-01-03", 20, 4, 0, 1.5),
        ]);

        let totals = store.totals(&all());
        assert_eq!(totals.messages, 3);
        assert_eq!(totals.sessions, 2);
        assert_eq!(totals.active_days, 2);
        assert_eq!(totals.total(), 1539);
        assert_eq!(totals.context(), 100 + 900 + 50 + 450 + 20);
        assert!((totals.cost - 2.25).abs() < 1e-9);
        // Largest single request, not a sum: 100 input + 900 cached.
        assert_eq!(store.max_context(&all()), 1000);
        assert_eq!(
            store.max_context(&Query { model: "claude-opus-4-1".into(), ..all() }),
            20,
            "the filter applies"
        );

        let by_source = store.group_by(&all(), "source", 10);
        assert_eq!(by_source.len(), 2);
        assert_eq!(by_source[0].key, "opencode", "largest first");
        assert_eq!(by_source[0].total(), 1515);

        let day_only = Query { from: "2026-01-03".into(), to: "2026-01-03".into(), ..Default::default() };
        assert_eq!(store.totals(&day_only).messages, 1);

        let filtered = Query { model: "claude-opus-4-1".into(), ..all() };
        assert_eq!(store.totals(&filtered).messages, 1);

        // The session filter narrows to one conversation.
        let one_session = Query { session: "ses_a".into(), ..all() };
        assert_eq!(store.totals(&one_session).messages, 2);
        assert_eq!(store.totals(&one_session).sessions, 1);
        assert_eq!(store.totals(&one_session).total(), 1515);

        let days = store.days(&all());
        assert_eq!(days.len(), 2);
        assert_eq!(store.hours(&all())[12], 1539);

        let models = store.distinct("model");
        assert_eq!(models, vec!["claude-opus-4-1".to_string(), "claude-sonnet-4-5".to_string()]);

        drop(store);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn sessions_page_search_and_detail() {
        let (store, path) = temp_store();
        store.upsert(&[
            row("opencode:1", "opencode", "ses_a", "claude-sonnet-4-5", "2026-01-02", 100, 10, 0, 0.5),
            row("opencode:2", "opencode", "ses_a", "claude-sonnet-4-5", "2026-01-02", 50, 5, 0, 0.25),
            row("claude:1", "claude-code", "ses_b", "claude-opus-4-1", "2026-01-03", 20, 4, 0, 1.5),
        ]);
        let q = all();
        assert_eq!(store.session_count(&q, ""), 2);
        assert_eq!(store.session_count(&q, "opus"), 1);

        let rows = store.sessions(&q, "", 10, 0);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].messages, 1, "newest session first");

        let hit = store.sessions(&q, "ses_a", 10, 0);
        assert_eq!(hit.len(), 1);
        assert_eq!(hit[0].id, "ses_a");
        assert_eq!(hit[0].messages, 2);

        // paging must not overlap
        let page1 = store.sessions(&q, "", 1, 0);
        let page2 = store.sessions(&q, "", 1, 1);
        assert_eq!(page1.len(), 1);
        assert_eq!(page2.len(), 1);
        assert_ne!(page1[0].id, page2[0].id);

        let (totals, days, models) = store.session_detail("ses_a");
        assert_eq!(totals.messages, 2);
        assert_eq!(totals.total(), 165);
        assert_eq!(days.len(), 1);
        assert_eq!(models.len(), 1);

        drop(store);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn agent_state_defaults_on_and_remembers_results() {
        let (store, path) = temp_store();
        assert!(store.agent_enabled("opencode"), "a new agent is enabled by default");
        store.set_agent_enabled("opencode", false);
        assert!(!store.agent_enabled("opencode"));
        store.set_agent_result("opencode", 42, Some("db locked"));
        let state = store.agent_state("opencode").expect("state");
        assert_eq!(state.last_rows, 42);
        assert_eq!(state.last_error, "db locked");
        assert!(!state.enabled, "setting a result must not silently re-enable");
        store.set_agent_result("opencode", 0, None);
        assert_eq!(store.agent_state("opencode").unwrap().last_error, "");

        store.record_scan(120, 7, true);
        let scans = store.last_scans(5);
        assert_eq!(scans.len(), 1);
        assert_eq!(scans[0].1, 120);
        assert!(scans[0].3);

        drop(store);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn meta_and_file_cursor_roundtrip() {
        let (store, path) = temp_store();
        assert_eq!(store.meta_get("cursor:opencode"), None);
        store.meta_set("cursor:opencode", "1700000000000");
        assert_eq!(store.meta_get("cursor:opencode").as_deref(), Some("1700000000000"));
        store.meta_set("cursor:opencode", "1700000009999");
        assert_eq!(store.meta_get("cursor:opencode").as_deref(), Some("1700000009999"));

        assert_eq!(store.file_state("C:/a.jsonl"), None);
        store.file_set("C:/a.jsonl", 900, 1234);
        assert_eq!(store.file_state("C:/a.jsonl"), Some((900, 1234)));
        store.file_set("C:/a.jsonl", 1200, 9999);
        assert_eq!(store.file_state("C:/a.jsonl"), Some((1200, 9999)));

        drop(store);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn remove_source_drops_only_that_source() {
        let (store, path) = temp_store();
        store.upsert(&[
            row("opencode:1", "opencode", "ses_a", "m", "2026-01-02", 1, 1, 0, 0.0),
            row("claude:1", "claude-code", "ses_b", "m", "2026-01-02", 1, 1, 0, 0.0),
        ]);
        assert_eq!(store.remove_source("opencode"), 1);
        assert_eq!(store.count(), 1);
        assert_eq!(store.source_stats()[0].id, "claude-code");
        drop(store);
        let _ = std::fs::remove_file(path);
    }
}
