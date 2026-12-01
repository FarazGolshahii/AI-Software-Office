//! Cost accounting from the editable pricing table (`technical_prd.md` §4.3).

use std::collections::HashMap;

use office_protocol::{ModelPrice, ProviderKind, RuleSource};

use crate::types::Usage;

/// Conservative price for models missing from the table (USD per million tokens:
/// input, cached input, output). Unknown models never look free to the budget guard.
pub const UNKNOWN_MODEL_PRICE: (f64, f64, f64) = (3.0, 0.3, 15.0);

/// The cost of one call.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cost {
    pub usd: f64,
    /// The model was not in the table; the conservative default was used.
    pub estimated: bool,
}

/// Prices by model id.
#[derive(Debug, Clone, Default)]
pub struct PricingTable {
    prices: HashMap<String, ModelPrice>,
}

impl PricingTable {
    pub fn new(prices: impl IntoIterator<Item = ModelPrice>) -> Self {
        Self {
            prices: prices
                .into_iter()
                .map(|p| (p.model_id.clone(), p))
                .collect(),
        }
    }

    pub fn upsert(&mut self, price: ModelPrice) {
        self.prices.insert(price.model_id.clone(), price);
    }

    pub fn all(&self) -> Vec<ModelPrice> {
        let mut v: Vec<_> = self.prices.values().cloned().collect();
        v.sort_by(|a, b| a.model_id.cmp(&b.model_id));
        v
    }

    /// Exact id, then without a `provider:` prefix, then without the vendor prefix.
    pub fn lookup(&self, model: &str) -> Option<&ModelPrice> {
        if let Some(p) = self.prices.get(model) {
            return Some(p);
        }
        let bare = model.split_once(':').map_or(model, |(_, m)| m);
        if let Some(p) = self.prices.get(bare) {
            return Some(p);
        }
        let short = bare.rsplit_once('/').map_or(bare, |(_, m)| m);
        self.prices.get(short).or_else(|| {
            self.prices
                .values()
                .find(|p| p.model_id.rsplit_once('/').is_some_and(|(_, m)| m == short))
        })
    }

    /// Cost of `usage` on `model`. Local providers are free.
    pub fn cost(&self, model: &str, usage: Usage, free: bool) -> Cost {
        if free || model.starts_with("ollama/") {
            return Cost {
                usd: 0.0,
                estimated: false,
            };
        }
        let (input, cached, output, estimated) = match self.lookup(model) {
            Some(p) => (
                p.input_per_mtok,
                p.cached_input_per_mtok,
                p.output_per_mtok,
                false,
            ),
            None => {
                let (i, c, o) = UNKNOWN_MODEL_PRICE;
                (i, c, o, true)
            }
        };
        let cached_tokens = usage.cached_tokens.min(usage.prompt_tokens);
        let fresh = usage.prompt_tokens - cached_tokens;
        let usd = (fresh as f64 * input
            + cached_tokens as f64 * cached
            + usage.completion_tokens as f64 * output)
            / 1_000_000.0;
        Cost { usd, estimated }
    }

    /// A zero-priced row for a local model.
    pub fn free_price(model_id: &str, now: i64) -> ModelPrice {
        ModelPrice {
            model_id: model_id.to_owned(),
            provider_kind: ProviderKind::Ollama,
            input_per_mtok: 0.0,
            cached_input_per_mtok: 0.0,
            output_per_mtok: 0.0,
            updated_at: now,
            source: RuleSource::Seed,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn price(id: &str, i: f64, c: f64, o: f64) -> ModelPrice {
        ModelPrice {
            model_id: id.into(),
            provider_kind: ProviderKind::OpenRouter,
            input_per_mtok: i,
            cached_input_per_mtok: c,
            output_per_mtok: o,
            updated_at: 0,
            source: RuleSource::Seed,
        }
    }

    /// The seeded prices reproduce the golden scenario's ledger (fixtures/saas_mvp, 14:09–14:11).
    #[test]
    fn golden_ledger_costs() {
        let table = PricingTable::new([
            price("anthropic/claude-sonnet-5", 2.0, 0.25, 12.4),
            price("deepseek/deepseek-v4", 0.5, 0.05, 5.8),
            price("deepseek/deepseek-v4-pro", 0.6, 0.15, 4.8),
            price("google/gemini-flash-lite", 0.12, 0.03, 0.5),
        ]);
        let cases = [
            ("google/gemini-flash-lite", 6_420, 0, 310, 0.001),
            ("deepseek/deepseek-v4", 24_180, 16_500, 1_240, 0.012),
            ("anthropic/claude-sonnet-5", 31_900, 27_300, 2_050, 0.041),
            ("deepseek/deepseek-v4", 22_760, 15_900, 980, 0.010),
            ("google/gemini-flash-lite", 12_300, 0, 640, 0.002),
            ("deepseek/deepseek-v4-pro", 23_950, 0, 1_180, 0.020),
        ];
        for (model, prompt, cached, out, expected) in cases {
            let cost = table.cost(
                model,
                Usage {
                    prompt_tokens: prompt,
                    cached_tokens: cached,
                    completion_tokens: out,
                },
                false,
            );
            assert!(!cost.estimated);
            assert_eq!(
                format!("{:.3}", cost.usd),
                format!("{expected:.3}"),
                "{model}: {}",
                cost.usd
            );
        }
    }

    #[test]
    fn lookups_unknown_and_free() {
        let table = PricingTable::new([price("anthropic/claude-sonnet-5", 2.0, 0.25, 12.4)]);
        assert!(table.lookup("claude-sonnet-5").is_some());
        assert!(
            table
                .lookup("openrouter:anthropic/claude-sonnet-5")
                .is_some()
        );
        let u = Usage {
            prompt_tokens: 1_000_000,
            cached_tokens: 0,
            completion_tokens: 0,
        };
        let unknown = table.cost("acme/new-model", u, false);
        assert!(unknown.estimated);
        assert_eq!(unknown.usd, 3.0);
        assert_eq!(table.cost("ollama/qwen3", u, false).usd, 0.0);
        assert_eq!(table.cost("anthropic/claude-sonnet-5", u, true).usd, 0.0);
    }
}
