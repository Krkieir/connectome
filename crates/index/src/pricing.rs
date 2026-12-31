//! Reference API token pricing (USD per 1M tokens) used for archive cost estimates.
//!
//! Prices are approximate standard API list rates; archived chats from web apps do not
//! record billing data, so estimates use `chars / 4` and bill thinking tokens at output rate.

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ModelPricing {
    /// Human-readable tariff tier that matched (e.g. `"claude-sonnet-4"`, `"gemini-default"`).
    pub tier: &'static str,
    pub input_per_1m: f64,
    pub cached_input_per_1m: f64,
    pub output_per_1m: f64,
    /// `true` when the model name was empty or unrecognized and a provider default was used.
    pub is_fallback: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct TokenCostEstimate {
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub thinking_tokens: i64,
    /// Cumulative input tokens sent on active-branch assistant turns (history re-sent each turn).
    pub context_input_tokens: i64,
    /// Single-pass cost: every message counted once (input = user/system/tool, output = assistant + thinking).
    pub direct_usd: f64,
    /// Multi-turn API cost assuming repeated history hits prompt cache.
    pub cached_usd: f64,
    /// Upper-bound multi-turn API cost with no prompt caching.
    pub context_usd: f64,
}

impl ModelPricing {
    pub const fn new(
        tier: &'static str,
        input_per_1m: f64,
        cached_input_per_1m: f64,
        output_per_1m: f64,
        is_fallback: bool,
    ) -> Self {
        Self {
            tier,
            input_per_1m,
            cached_input_per_1m,
            output_per_1m,
            is_fallback,
        }
    }

    pub fn estimate_cost(
        &self,
        input_tokens: i64,
        output_tokens: i64,
        thinking_tokens: i64,
        context_input_tokens: i64,
    ) -> TokenCostEstimate {
        let inp = input_tokens.max(0) as f64;
        let out = output_tokens.max(0) as f64;
        let ctx = context_input_tokens.max(input_tokens.max(0)) as f64;
        let cached_repeated = (ctx - inp).max(0.0);

        let direct_usd = (inp * self.input_per_1m + out * self.output_per_1m) / 1_000_000.0;
        let cached_usd = (inp * self.input_per_1m
            + cached_repeated * self.cached_input_per_1m
            + out * self.output_per_1m)
            / 1_000_000.0;
        let context_usd = (ctx * self.input_per_1m + out * self.output_per_1m) / 1_000_000.0;

        TokenCostEstimate {
            input_tokens: input_tokens.max(0),
            output_tokens: output_tokens.max(0),
            thinking_tokens: thinking_tokens.max(0),
            context_input_tokens: context_input_tokens.max(input_tokens.max(0)),
            direct_usd,
            cached_usd,
            context_usd,
        }
    }
}

/// Normalizes a model identifier (lowercases, strips provider prefix like `anthropic/`).
fn normalize_model_name(model: &str) -> String {
    let trimmed = model.trim().to_ascii_lowercase();
    let stripped = trimmed
        .rsplit_once('/')
        .map(|(_, rest)| rest)
        .unwrap_or(&trimmed);
    stripped.replace('_', "-")
}

/// Resolves approximate API pricing for a `(model, provider)` pair.
/// More specific patterns are checked before broader family names.
pub fn resolve_model_pricing(model: &str, provider: &str) -> ModelPricing {
    let m = normalize_model_name(model);
    let p = provider.trim().to_ascii_lowercase();

    if !m.is_empty() && m != "unknown" {
        // --- Anthropic Claude ---
        if m.contains("claude") || m.starts_with("opus") || m.starts_with("sonnet") || m.starts_with("haiku") || m.contains("fable") || m.contains("mythos") {
            if m.contains("fable") || m.contains("mythos") {
                return ModelPricing::new("claude-fable", 8.0, 0.80, 40.0, false);
            }
            if m.contains("opus") {
                if m.contains("5-6") || m.contains("5.6") || m.contains("5-5") || m.contains("5.5") {
                    return ModelPricing::new("claude-opus-5.5", 4.0, 0.20, 20.0, false);
                }
                if m.contains("4-5") || m.contains("4.5") || m.contains("4-6") || m.contains("4.6") || m.contains("4-8") || m.contains("4.8") || m.contains("opus-5") || m.contains("opus-4") {
                    return ModelPricing::new("claude-opus-4/5", 5.0, 0.50, 25.0, false);
                }
                return ModelPricing::new("claude-opus", 5.0, 0.50, 25.0, false);
            }
            if m.contains("sonnet") {
                if m.contains("5-6") || m.contains("5.6") || m.contains("5-5") || m.contains("5.5") {
                    return ModelPricing::new("claude-sonnet-5.5", 2.0, 0.10, 10.0, false);
                }
                return ModelPricing::new("claude-sonnet", 3.0, 0.30, 15.0, false);
            }
            if m.contains("haiku") {
                if m.contains("5-5") || m.contains("5.5") {
                    return ModelPricing::new("claude-haiku-5.5", 0.10, 0.01, 0.50, false);
                }
                if m.contains("4-5") || m.contains("4.5") {
                    return ModelPricing::new("claude-haiku-4.5", 1.0, 0.10, 5.0, false);
                }
                return ModelPricing::new("claude-haiku", 0.80, 0.08, 4.0, false);
            }
        }

        // --- OpenAI / ChatGPT ---
        if m.contains("gpt-5") {
            if m.contains("nano") {
                return ModelPricing::new("gpt-5-nano", 0.05, 0.005, 0.40, false);
            }
            if m.contains("mini") {
                return ModelPricing::new("gpt-5-mini", 0.25, 0.025, 2.0, false);
            }
            if m.contains("pro") {
                return ModelPricing::new("gpt-5-pro", 15.0, 1.50, 120.0, false);
            }
            return ModelPricing::new("gpt-5", 1.25, 0.125, 10.0, false);
        }
        if m.contains("gpt-4.1") || m.contains("gpt-4-1") {
            if m.contains("nano") {
                return ModelPricing::new("gpt-4.1-nano", 0.10, 0.025, 0.40, false);
            }
            if m.contains("mini") {
                return ModelPricing::new("gpt-4.1-mini", 0.40, 0.10, 1.60, false);
            }
            return ModelPricing::new("gpt-4.1", 2.0, 0.50, 8.0, false);
        }
        if m.contains("gpt-4o-mini") {
            return ModelPricing::new("gpt-4o-mini", 0.15, 0.075, 0.60, false);
        }
        if m.contains("gpt-4o") || m.contains("chatgpt-4o") {
            return ModelPricing::new("gpt-4o", 2.50, 1.25, 10.0, false);
        }
        if m.contains("o4-mini") {
            return ModelPricing::new("o4-mini", 1.10, 0.275, 4.40, false);
        }
        if m.contains("o3-mini") {
            return ModelPricing::new("o3-mini", 1.10, 0.55, 4.40, false);
        }
        if m.starts_with("o3") || m.contains("-o3") {
            if m.contains("pro") {
                return ModelPricing::new("o3-pro", 20.0, 2.0, 80.0, false);
            }
            return ModelPricing::new("o3", 2.0, 0.50, 8.0, false);
        }
        if m.contains("o1-mini") {
            return ModelPricing::new("o1-mini", 1.10, 0.55, 4.40, false);
        }
        if m.starts_with("o1") || m.contains("-o1") {
            return ModelPricing::new("o1", 15.0, 7.50, 60.0, false);
        }
        if m.contains("gpt-4") {
            return ModelPricing::new("gpt-4", 2.50, 1.25, 10.0, false);
        }
        if m.contains("gpt-3.5") {
            return ModelPricing::new("gpt-3.5", 0.50, 0.25, 1.50, false);
        }

        // --- Google Gemini ---
        if m.contains("gemini") || p == "gemini" || p == "antigravity" {
            if m.contains("3.8-flash") || m.contains("3-8-flash") || m.contains("3.7-flash") || m.contains("3-7-flash") {
                return ModelPricing::new("gemini-3.8-flash", 0.75, 0.075, 3.75, false);
            }
            if m.contains("3.1-flash-lite") || m.contains("3-1-flash-lite") {
                return ModelPricing::new("gemini-3.1-flash-lite", 0.25, 0.025, 1.50, false);
            }
            if m.contains("2.5-flash-lite") || m.contains("2-5-flash-lite") {
                return ModelPricing::new("gemini-2.5-flash-lite", 0.10, 0.01, 0.40, false);
            }
            if m.contains("3.1-pro") || m.contains("3-1-pro") || m.contains("3-pro") || m.contains("3.0-pro") {
                return ModelPricing::new("gemini-3.1-pro", 2.0, 0.20, 12.0, false);
            }
            if m.contains("3-flash") || m.contains("3.0-flash") {
                return ModelPricing::new("gemini-3-flash", 0.50, 0.05, 3.0, false);
            }
            if m.contains("2.5-flash") || m.contains("2-5-flash") {
                return ModelPricing::new("gemini-2.5-flash", 0.30, 0.03, 2.50, false);
            }
            if m.contains("2.5-pro") || m.contains("2-5-pro") {
                return ModelPricing::new("gemini-2.5-pro", 1.25, 0.125, 10.0, false);
            }
            if m.contains("2.0-flash") || m.contains("2-0-flash") || m.contains("1.5-flash") || m.contains("1-5-flash") {
                return ModelPricing::new("gemini-flash-legacy", 0.10, 0.01, 0.40, false);
            }
            if m.contains("1.5-pro") || m.contains("1-5-pro") {
                return ModelPricing::new("gemini-1.5-pro", 1.25, 0.125, 10.0, false);
            }
            if m.contains("flash-lite") {
                return ModelPricing::new("gemini-flash-lite", 0.20, 0.02, 1.0, false);
            }
            if m.contains("flash") {
                return ModelPricing::new("gemini-flash", 0.50, 0.05, 3.0, false);
            }
            if m.contains("pro") {
                return ModelPricing::new("gemini-pro", 2.0, 0.20, 12.0, false);
            }
        }

        // --- DeepSeek ---
        if m.contains("deepseek") || p == "deepseek" {
            if m.contains("v4-pro") || m.contains("v4.pro") {
                return ModelPricing::new("deepseek-v4-pro", 0.99, 0.033, 2.97, false);
            }
            if m.contains("flash") {
                return ModelPricing::new("deepseek-flash", 0.225, 0.005, 0.90, false);
            }
            if m.contains("reasoner") || m.contains("r1") {
                return ModelPricing::new("deepseek-reasoner", 0.55, 0.14, 2.19, false);
            }
            if m.contains("chat") || m.contains("v3") {
                return ModelPricing::new("deepseek-chat", 0.27, 0.07, 1.10, false);
            }
        }

        // --- Perplexity Sonar ---
        if m.contains("sonar") || p == "perplexity" {
            if m.contains("reasoning") || m.contains("deep-research") {
                return ModelPricing::new("sonar-reasoning-pro", 2.0, 0.20, 8.0, false);
            }
            if m.contains("pro") {
                return ModelPricing::new("sonar-pro", 3.0, 0.30, 15.0, false);
            }
            if m.contains("sonar") {
                return ModelPricing::new("sonar", 1.0, 0.10, 1.0, false);
            }
        }
    }

    // --- Provider-level fallbacks ---
    match p.as_str() {
        "gemini" => ModelPricing::new("gemini-default", 0.50, 0.05, 3.0, true),
        "chatgpt" | "openai" => ModelPricing::new("chatgpt-default", 2.50, 1.25, 10.0, true),
        "claude" | "anthropic" => ModelPricing::new("claude-default", 3.0, 0.30, 15.0, true),
        "deepseek" => ModelPricing::new("deepseek-default", 0.27, 0.07, 1.10, true),
        "perplexity" => ModelPricing::new("perplexity-default", 2.0, 0.20, 8.0, true),
        "grok" | "xai" => ModelPricing::new("grok-default", 3.0, 0.75, 15.0, true),
        "antigravity" => ModelPricing::new("antigravity-default", 2.0, 0.20, 12.0, true),
        _ => ModelPricing::new("default", 2.0, 0.20, 10.0, true),
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq)]
pub struct WhatIfCostItem {
    pub label: String,
    pub provider: String,
    pub model: String,
    pub input_per_1m: f64,
    pub output_per_1m: f64,
    pub direct_usd: f64,
    pub cached_usd: f64,
    pub context_usd: f64,
}

/// Computes what the entire archive volume would cost on a curated set of reference models.
pub fn compute_what_if_costs(
    input_tokens: i64,
    output_tokens: i64,
    thinking_tokens: i64,
    context_input_tokens: i64,
) -> Vec<WhatIfCostItem> {
    let presets: &[(&str, &str, &str)] = &[
        ("DeepSeek Flash", "deepseek", "deepseek-flash"),
        ("DeepSeek V3", "deepseek", "deepseek-chat"),
        ("Gemini 2.5 Flash", "gemini", "gemini-2.5-flash"),
        ("Gemini 3 Flash", "gemini", "gemini-3-flash"),
        ("GPT-4o mini", "chatgpt", "gpt-4o-mini"),
        ("GPT-5 mini", "chatgpt", "gpt-5-mini"),
        ("DeepSeek V4 Pro", "deepseek", "deepseek-v4-pro"),
        ("Gemini 2.5 Pro", "gemini", "gemini-2.5-pro"),
        ("GPT-5", "chatgpt", "gpt-5"),
        ("Gemini 3.1 Pro", "gemini", "gemini-3.1-pro"),
        ("Claude Sonnet 5.5", "claude", "claude-sonnet-5.5"),
        ("GPT-4o", "chatgpt", "gpt-4o"),
        ("Claude Sonnet 4", "claude", "claude-sonnet-4"),
        ("Claude Opus 4/5", "claude", "claude-opus-4.5"),
    ];
    let mut out: Vec<WhatIfCostItem> = presets
        .iter()
        .map(|(label, provider, model)| {
            let p = resolve_model_pricing(model, provider);
            let est = p.estimate_cost(input_tokens, output_tokens, thinking_tokens, context_input_tokens);
            WhatIfCostItem {
                label: (*label).to_string(),
                provider: (*provider).to_string(),
                model: (*model).to_string(),
                input_per_1m: p.input_per_1m,
                output_per_1m: p.output_per_1m,
                direct_usd: est.direct_usd,
                cached_usd: est.cached_usd,
                context_usd: est.context_usd,
            }
        })
        .collect();
    out.sort_by(|a, b| {
        a.cached_usd
            .partial_cmp(&b.cached_usd)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_known_models_and_provider_prefixes() {
        let p = resolve_model_pricing("anthropic/claude-sonnet-4-6", "connectome");
        assert_eq!(p.tier, "claude-sonnet");
        assert!(!p.is_fallback);

        let g = resolve_model_pricing("gemini-3.1-pro-high", "antigravity");
        assert_eq!(g.tier, "gemini-3.1-pro");
        assert!(!g.is_fallback);

        let o = resolve_model_pricing("gpt-4o-mini-2024-07-18", "chatgpt");
        assert_eq!(o.tier, "gpt-4o-mini");
        assert!(!o.is_fallback);

        let ds = resolve_model_pricing("deepseek-reasoner", "deepseek");
        assert_eq!(ds.tier, "deepseek-reasoner");
        assert!(!ds.is_fallback);
    }

    #[test]
    fn falls_back_for_unknown_model() {
        let p = resolve_model_pricing("unknown", "gemini");
        assert!(p.is_fallback);
        assert_eq!(p.tier, "gemini-default");
    }

    #[test]
    fn estimate_cost_orders_direct_cached_context() {
        let p = resolve_model_pricing("claude-sonnet-4", "claude");
        let est = p.estimate_cost(1_000_000, 1_000_000, 200_000, 5_000_000);
        // direct = 3 + 15 = 18
        assert!((est.direct_usd - 18.0).abs() < 1e-6);
        // cached = 3 + 4 * 0.3 + 15 = 19.2
        assert!((est.cached_usd - 19.2).abs() < 1e-6);
        // context = 5 * 3 + 15 = 30
        assert!((est.context_usd - 30.0).abs() < 1e-6);
    }
}
