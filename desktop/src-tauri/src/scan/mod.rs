//! Provider adapters. Each one owns detection, source discovery, parsing and
//! incremental sync for a single agent, and feeds the same normalised store.

use crate::agents::{self, Parser};
use crate::paths;
use crate::pricing::Pricing;
use crate::store::Store;
use std::path::{Path, PathBuf};

pub mod claude;
pub mod codex;
pub mod opencode;
pub mod universal;

#[derive(Clone, Debug, Default)]
pub struct SourceResult {
    pub id: String,
    pub name: String,
    pub detected: bool,
    pub supported: bool,
    pub rows: i64,
    pub ms: i64,
    pub error: String,
    pub location: String,
}

#[derive(Clone, Debug, Default)]
pub struct ScanReport {
    pub rows: i64,
    pub ms: i64,
    pub cold: bool,
    pub sources: Vec<SourceResult>,
}

pub fn scan_all(store: &Store, pricing: &Pricing, force: bool) -> ScanReport {
    let started = std::time::Instant::now();
    let cold = store.meta_get("cursor:opencode").is_none();
    let mut report = ScanReport { cold, ..Default::default() };

    for agent in agents::AGENTS {
        if agent.parser == Parser::Unsupported {
            continue;
        }
        if !store.agent_enabled(agent.id) {
            report.sources.push(SourceResult {
                id: agent.id.into(),
                name: agent.name.into(),
                supported: true,
                location: first_root(agent).map(|p| p.to_string_lossy().to_string()).unwrap_or_default(),
                ..Default::default()
            });
            continue;
        }
        let result = scan_one(store, pricing, agent, force);
        store.set_agent_result(
            agent.id,
            result.rows,
            if result.error.is_empty() { None } else { Some(&result.error) },
        );
        report.sources.push(result);
    }

    report.rows = report.sources.iter().map(|s| s.rows).sum();
    report.ms = started.elapsed().as_millis() as i64;
    store.meta_set("last_scan", &(crate::time::now_ms() / 1000).to_string());
    store.record_scan(report.ms, report.rows, report.cold);
    report
}

/// Import a single agent, for the per-card rescan button.
pub fn scan_agent(store: &Store, pricing: &Pricing, agent: &'static agents::Agent, force: bool) -> SourceResult {
    let result = scan_one(store, pricing, agent, force);
    store.set_agent_result(
        agent.id,
        result.rows,
        if result.error.is_empty() { None } else { Some(&result.error) },
    );
    result
}

fn scan_one(store: &Store, pricing: &Pricing, agent: &'static agents::Agent, force: bool) -> SourceResult {
    let mut out = SourceResult {
        id: agent.id.into(),
        name: agent.name.into(),
        supported: true,
        location: first_root(agent).map(|p| p.to_string_lossy().to_string()).unwrap_or_default(),
        ..Default::default()
    };
    let started = std::time::Instant::now();
    let result = match agent.parser {
        Parser::OpenCode => opencode::scan(store, pricing, force),
        Parser::Claude => claude::scan(store, pricing, force),
        Parser::Codex => codex::scan(store, pricing, force),
        Parser::Universal => universal::scan(store, pricing, agent, force),
        Parser::Unsupported => Ok((0, false)),
    };
    match result {
        Ok((rows, detected)) => {
            out.rows = rows;
            out.detected = detected;
        }
        Err(err) => {
            out.error = err;
            out.detected = !out.location.is_empty();
        }
    }
    out.ms = started.elapsed().as_millis() as i64;
    out
}

/// Existing roots for an agent, with nested duplicates removed.
pub fn first_root(agent: &agents::Agent) -> Option<PathBuf> {
    roots(agent).into_iter().next()
}

pub fn roots(agent: &agents::Agent) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    for raw in agent.roots {
        let expanded = paths::expand(raw);
        if expanded.is_empty() {
            continue;
        }
        let p = PathBuf::from(expanded.trim_end_matches(['\\', '/']));
        if !p.exists() {
            continue;
        }
        if out.iter().any(|r| p.starts_with(r)) {
            continue;
        }
        out.push(p);
    }
    out
}

pub struct FileEntry {
    pub path: PathBuf,
    pub len: i64,
    pub mtime: i64,
}

pub fn candidate(path: &Path) -> bool {
    match path.extension().and_then(|e| e.to_str()) {
        Some(ext) => {
            let e = ext.to_ascii_lowercase();
            e == "jsonl" || e == "ndjson" || e == "json"
        }
        None => false,
    }
}

/// Depth-first file collection with hard caps so one huge folder cannot stall a
/// scan or eat memory.
pub fn collect_files(dir: &Path, out: &mut Vec<FileEntry>, depth: usize, max: usize) {
    if depth > 7 || out.len() >= max {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        if out.len() >= max {
            return;
        }
        let path = entry.path();
        let Ok(meta) = entry.metadata() else { continue };
        if meta.is_dir() {
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            if matches!(name.as_str(), "node_modules" | ".git" | "bin" | "obj" | "target") {
                continue;
            }
            collect_files(&path, out, depth + 1, max);
        } else if candidate(&path) {
            let mtime = meta
                .modified()
                .map(crate::time::ticks_from_system_time)
                .unwrap_or(0);
            out.push(FileEntry { path, len: meta.len() as i64, mtime });
        }
    }
}
