//! Local cost estimation. A provider-reported cost always wins; this fills the
//! blanks (transcripts carry no price). Rates are USD per 1M tokens.

use serde::Deserialize;
use std::collections::HashMap;
use std::path::Path;

#[derive(Clone, Copy, Debug)]
pub struct Rate {
    pub input: f64,
    pub output: f64,
    pub cache_read: f64,
    pub cache_write: f64,
}

#[derive(Deserialize)]
struct FileRate {
    input: f64,
    output: f64,
    #[serde(default)]
    cache_read: f64,
    #[serde(default)]
    cache_write: f64,
}

#[derive(Deserialize)]
struct PricingFile {
    #[serde(default)]
    models: HashMap<String, FileRate>,
}

pub struct Pricing {
    rates: HashMap<String, Rate>,
    overrides: usize,
}

impl Clone for Pricing {
    fn clone(&self) -> Self {
        Self { rates: self.rates.clone(), overrides: self.overrides }
    }
}

impl Pricing {
    pub fn new() -> Self {
        let mut rates: HashMap<String, Rate> = HashMap::new();
        let mut add = |m: &str, i: f64, o: f64, cr: f64, cw: f64| {
            rates.insert(m.to_string(), Rate { input: i, output: o, cache_read: cr, cache_write: cw });
        };
        // Anthropic
        add("claude-opus-4-1", 15.0, 75.0, 1.5, 18.75);
        add("claude-opus-4-5", 15.0, 75.0, 1.5, 18.75);
        add("claude-opus-4", 15.0, 75.0, 1.5, 18.75);
        add("claude-sonnet-4-5", 3.0, 15.0, 0.30, 3.75);
        add("claude-sonnet-4", 3.0, 15.0, 0.30, 3.75);
        add("claude-3-7-sonnet", 3.0, 15.0, 0.30, 3.75);
        add("claude-haiku-4-5", 1.0, 5.0, 0.10, 1.25);
        add("claude-3-5-haiku", 0.80, 4.0, 0.08, 1.0);
        // OpenAI
        add("gpt-6-luna", 1.25, 10.0, 0.125, 0.0);
        add("gpt-5-codex", 1.25, 10.0, 0.125, 0.0);
        add("gpt-5-mini", 0.25, 2.0, 0.025, 0.0);
        add("gpt-5", 1.25, 10.0, 0.125, 0.0);
        add("o4", 2.0, 8.0, 0.5, 0.0);
        // DeepSeek and free-tier hosted models
        add("deepseek-v4", 0.28, 0.42, 0.028, 0.0);
        add("deepseek-reasoner", 0.28, 0.42, 0.028, 0.0);
        add("deepseek-chat", 0.28, 0.42, 0.028, 0.0);
        // Google
        add("gemini-3-pro", 2.0, 12.0, 0.5, 0.0);
        add("gemini-2.5-pro", 1.25, 10.0, 0.31, 0.0);
        add("gemini-2.5-flash", 0.30, 2.5, 0.075, 0.0);
        // xAI
        add("grok-4", 3.0, 15.0, 0.75, 0.0);
        add("grok-code", 0.20, 1.5, 0.02, 0.0);
        Self { rates, overrides: 0 }
    }

    /// Merge user-supplied rates so a new model can be priced without a release.
    pub fn load_overrides(&mut self, path: &Path) {
        let Ok(text) = std::fs::read_to_string(path) else { return };
        let Ok(file) = serde_json::from_str::<PricingFile>(&text) else { return };
        for (model, r) in file.models {
            self.rates.insert(
                model.to_lowercase(),
                Rate { input: r.input, output: r.output, cache_read: r.cache_read, cache_write: r.cache_write },
            );
            self.overrides += 1;
        }
    }

    pub fn override_count(&self) -> usize {
        self.overrides
    }

    pub fn model_count(&self) -> usize {
        self.rates.len()
    }

    /// Sorted (model, rate) pairs for the pricing screen.
    pub fn rates_snapshot(&self) -> Vec<(String, Rate)> {
        let mut rows: Vec<(String, Rate)> =
            self.rates.iter().map(|(k, v)| (k.clone(), *v)).collect();
        rows.sort_by(|a, b| a.0.cmp(&b.0));
        rows
    }

    /// Longest matching prefix, so dated variants resolve.
    pub fn lookup(&self, model: &str) -> Option<Rate> {
        if model.trim().is_empty() {
            return None;
        }
        let mut m = model.trim();
        if let Some(slash) = m.rfind('/') {
            if slash + 1 < m.len() {
                m = &m[slash + 1..];
            }
        }
        let lower = m.to_lowercase();
        if let Some(r) = self.rates.get(&lower) {
            return Some(*r);
        }
        let mut best: Option<(&String, &Rate)> = None;
        for (k, v) in self.rates.iter() {
            if lower.starts_with(k.as_str()) {
                if best.map(|(bk, _)| k.len() > bk.len()).unwrap_or(true) {
                    best = Some((k, v));
                }
            }
        }
        if let Some((_, r)) = best {
            return Some(*r);
        }
        if lower.contains("opus") {
            return self.rates.get("claude-opus-4").copied();
        }
        if lower.contains("sonnet") {
            return self.rates.get("claude-sonnet-4-5").copied();
        }
        if lower.contains("haiku") {
            return self.rates.get("claude-haiku-4-5").copied();
        }
        if lower.contains("gemini") {
            return self.rates.get("gemini-2.5-pro").copied();
        }
        if lower.contains("grok") {
            return self.rates.get("grok-4").copied();
        }
        if lower.contains("gpt-5") || lower.contains("codex") {
            return self.rates.get("gpt-5").copied();
        }
        None
    }

    pub fn cost(
        &self,
        model: &str,
        input: i64,
        output: i64,
        reasoning: i64,
        cache_read: i64,
        cache_write: i64,
        reported: f64,
    ) -> f64 {
        if reported > 0.0 {
            return reported;
        }
        let Some(r) = self.lookup(model) else { return 0.0 };
        // reasoning tokens bill at the output rate
        (input as f64 * r.input
            + (output + reasoning) as f64 * r.output
            + cache_read as f64 * r.cache_read
            + cache_write as f64 * r.cache_write)
            / 1_000_000.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_and_dated_models_resolve() {
        let p = Pricing::new();
        let sonnet = p.lookup("claude-sonnet-4-5").expect("sonnet rate");
        assert_eq!(sonnet.input, 3.0);
        assert_eq!(sonnet.output, 15.0);
        // Providers append dates and vendor prefixes; the rate must still apply.
        let dated = p.lookup("claude-sonnet-4-5-20260101").expect("dated rate");
        assert_eq!(dated.input, 3.0);
        let prefixed = p.lookup("anthropic/claude-opus-4-1").expect("vendor prefix");
        assert_eq!(prefixed.output, 75.0);
        assert!(p.lookup("").is_none());
        assert!(p.lookup("   ").is_none());
        assert!(p.lookup("totally-unknown-model").is_none());
    }

    #[test]
    fn family_fallback_beats_nothing() {
        let p = Pricing::new();
        assert!(p.lookup("some-future-opus-variant").is_some());
        assert!(p.lookup("mystery-sonnet").is_some());
        assert!(p.lookup("gemini-unknown").is_some());
    }

    #[test]
    fn cost_math_and_reported_override() {
        let p = Pricing::new();
        // 1M input at $3 plus 1M output at $15.
        let estimated = p.cost("claude-sonnet-4-5", 1_000_000, 1_000_000, 0, 0, 0, 0.0);
        assert!((estimated - 18.0).abs() < 1e-9);

        // Reasoning bills at the output rate.
        let with_reasoning = p.cost("claude-sonnet-4-5", 0, 0, 1_000_000, 0, 0, 0.0);
        assert!((with_reasoning - 15.0).abs() < 1e-9);

        // A provider-reported cost always wins.
        let reported = p.cost("claude-sonnet-4-5", 1_000_000, 1_000_000, 0, 0, 0, 0.42);
        assert!((reported - 0.42).abs() < 1e-12);

        // Unknown model with no reported cost estimates zero, not NaN.
        let unknown = p.cost("nope", 1000, 1000, 0, 0, 0, 0.0);
        assert_eq!(unknown, 0.0);
    }

    #[test]
    fn overrides_load_from_json_file() {
        let path = std::env::temp_dir().join(format!("tg-pricing-{}.json", std::process::id()));
        std::fs::write(
            &path,
            r#"{"models":{"my-local-model":{"input":1.0,"output":2.0,"cache_read":0.1,"cache_write":0.2}}}"#,
        )
        .unwrap();
        let mut p = Pricing::new();
        let before = p.model_count();
        p.load_overrides(&path);
        assert_eq!(p.override_count(), 1);
        assert_eq!(p.model_count(), before + 1);
        let rate = p.lookup("my-local-model").expect("override");
        assert_eq!(rate.input, 1.0);
        assert_eq!(rate.output, 2.0);
        assert_eq!(rate.cache_write, 0.2);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn broken_override_file_is_ignored() {
        let path = std::env::temp_dir().join(format!("tg-pricing-bad-{}.json", std::process::id()));
        std::fs::write(&path, "{ this is not json").unwrap();
        let mut p = Pricing::new();
        let before = p.model_count();
        p.load_overrides(&path);
        assert_eq!(p.override_count(), 0);
        assert_eq!(p.model_count(), before, "a broken file must not wipe rates");
        let _ = std::fs::remove_file(&path);
    }
}
