//! Normalised records. One `UsageRow` is one billable assistant message.

#[derive(Clone, Debug)]
pub struct UsageRow {
    pub id: String,
    pub source: String,
    pub session: String,
    pub project: String,
    pub model: String,
    pub provider: String,
    pub ts: i64,
    pub hour: i64,
    pub day: String,
    pub input: i64,
    pub output: i64,
    pub reasoning: i64,
    pub cache_read: i64,
    pub cache_write: i64,
    pub cost: f64,
}

impl UsageRow {
    /// Used by the reader tests and by anything that needs one row's size.
    #[allow(dead_code)]
    pub fn total(&self) -> i64 {
        self.input + self.output + self.reasoning + self.cache_read + self.cache_write
    }
}

/// Which slice of history a query covers. Empty strings mean "no filter".
#[derive(Clone, Default)]
pub struct Query {
    pub from: String,
    pub to: String,
    pub source: String,
    pub provider: String,
    pub model: String,
    pub project: String,
    pub session: String,
}

#[derive(Clone, Default, Debug)]
pub struct Totals {
    pub input: i64,
    pub output: i64,
    pub reasoning: i64,
    pub cache_read: i64,
    pub cache_write: i64,
    pub cost: f64,
    pub messages: i64,
    pub sessions: i64,
    pub active_days: i64,
}

impl Totals {
    pub fn total(&self) -> i64 {
        self.input + self.output + self.reasoning + self.cache_read + self.cache_write
    }
    pub fn context(&self) -> i64 {
        self.input + self.cache_read + self.cache_write
    }
    pub fn cache_hit(&self) -> f64 {
        let ctx = self.context();
        if ctx == 0 {
            0.0
        } else {
            self.cache_read as f64 / ctx as f64
        }
    }
    pub fn avg_per_message(&self) -> f64 {
        if self.messages == 0 {
            0.0
        } else {
            self.total() as f64 / self.messages as f64
        }
    }
}

#[derive(Clone, Debug)]
pub struct DayStat {
    pub day: String,
    pub input: i64,
    pub output: i64,
    pub reasoning: i64,
    pub cache_read: i64,
    pub cache_write: i64,
    pub cost: f64,
    pub messages: i64,
}

impl DayStat {
    pub fn total(&self) -> i64 {
        self.input + self.output + self.reasoning + self.cache_read + self.cache_write
    }
}

#[derive(Clone, Debug)]
pub struct GroupStat {
    pub key: String,
    pub label: String,
    pub input: i64,
    pub output: i64,
    pub reasoning: i64,
    pub cache_read: i64,
    pub cache_write: i64,
    pub cost: f64,
    pub messages: i64,
    pub sessions: i64,
}

impl GroupStat {
    pub fn total(&self) -> i64 {
        self.input + self.output + self.reasoning + self.cache_read + self.cache_write
    }
}

#[derive(Clone, Debug)]
pub struct SessionStat {
    pub id: String,
    pub source: String,
    pub provider: String,
    pub model: String,
    pub project: String,
    pub first: i64,
    pub last: i64,
    pub input: i64,
    pub output: i64,
    pub reasoning: i64,
    pub cache_read: i64,
    pub cache_write: i64,
    pub cost: f64,
    pub messages: i64,
}

impl SessionStat {
    pub fn total(&self) -> i64 {
        self.input + self.output + self.reasoning + self.cache_read + self.cache_write
    }
    pub fn duration_ms(&self) -> i64 {
        (self.last - self.first).max(0)
    }
}

#[derive(Clone, Debug)]
pub struct RecentRow {
    pub ts: i64,
    pub source: String,
    pub model: String,
    pub project: String,
    pub total: i64,
    pub cost: f64,
}
