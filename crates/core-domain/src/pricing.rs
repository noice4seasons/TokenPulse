use crate::models::{PricingPrecision, TokenVector, UnpricedReason, UsageCostEstimate, UsageEntry};
use serde::{Deserialize, Serialize};
use std::sync::{Arc, OnceLock, RwLock};

const PRICE_CUT: i64 = 1785369600000;
const ASTRA_START: i64 = 1788393600000;
const SONNET_START: i64 = 1788220800000;
/// Maximum accepted USD/token in pico-USD (10^-12 USD/token): $1,000 / token.
const MAX_PICO_USD_PER_TOKEN: u64 = 1_000_000_000_000_000;

/// Per-token rates in pico-dollars (10^-12 USD per token).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PriceRatesPico {
    pub input: u64,
    pub output: u64,
    pub cache_write: Option<u64>,
    pub cache_read: Option<u64>,
}

/// Prompt-length tiered pricing override (sorted ascending by `min_prompt_tokens`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PriceTierOverride {
    pub min_prompt_tokens: u64,
    pub rates: PriceRatesPico,
}

/// Owned dynamic price rule loaded from remote catalog or local cache.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DynamicPriceRule {
    pub rule_id: String,
    pub catalog_id: String,
    pub model: String,
    pub rates: PriceRatesPico,
    #[serde(default)]
    pub overrides: Vec<PriceTierOverride>,
}

/// Immutable pricing catalog snapshot fetched from an online source (e.g. OpenRouter).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PricingCatalog {
    pub source: String,
    pub fetched_at_ms: i64,
    pub content_hash: String,
    pub rules: Vec<DynamicPriceRule>,
}

static ACTIVE_CATALOG: OnceLock<RwLock<Option<Arc<PricingCatalog>>>> = OnceLock::new();

fn catalog_lock() -> &'static RwLock<Option<Arc<PricingCatalog>>> {
    ACTIVE_CATALOG.get_or_init(|| RwLock::new(None))
}

pub fn active_catalog() -> Option<Arc<PricingCatalog>> {
    catalog_lock().read().ok().and_then(|g| g.clone())
}

pub fn set_active_catalog(catalog: Option<Arc<PricingCatalog>>) {
    if let Ok(mut g) = catalog_lock().write() {
        *g = catalog;
    }
}

/// Parse a non-negative USD/token decimal string (including scientific notation)
/// into pico-dollars (10^-12 USD/token) with exact half-up rounding and no float loss.
pub fn parse_usd_per_token_pico(raw: &str) -> Option<u64> {
    let s = raw.trim();
    if s.is_empty() || s.starts_with('-') {
        return None;
    }
    let s = s.strip_prefix('+').unwrap_or(s);
    let (mantissa, exp) = match s.find(['e', 'E']) {
        Some(idx) => {
            let e: i32 = s[idx + 1..].parse().ok()?;
            (&s[..idx], e)
        }
        None => (s, 0i32),
    };
    let (int_part, frac_part) = match mantissa.split_once('.') {
        Some((i, f)) => {
            if f.contains('.') {
                return None;
            }
            (i, f)
        }
        None => (mantissa, ""),
    };
    if (int_part.is_empty() && frac_part.is_empty())
        || !int_part.bytes().all(|b| b.is_ascii_digit())
        || !frac_part.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let mut digits = Vec::with_capacity(int_part.len() + frac_part.len());
    digits.extend_from_slice(int_part.as_bytes());
    digits.extend_from_slice(frac_part.as_bytes());
    let first_nz = digits.iter().position(|&b| b != b'0');
    let Some(first_nz) = first_nz else {
        return Some(0);
    };
    let sig = &digits[first_nz..];
    // Value = sig * 10^(exp - frac_part.len()) USD; in pico-USD multiply by 10^12.
    let shift = i64::from(exp) - (frac_part.len() as i64) + 12;
    let total_len = (sig.len() as i64) + shift;
    if total_len > 18 {
        return None;
    }
    if total_len < 0 {
        return Some(0);
    }
    let pico: u128 = if shift >= 0 {
        let mut val: u128 = 0;
        for &b in sig {
            val = val.checked_mul(10)?.checked_add(u128::from(b - b'0'))?;
        }
        for _ in 0..shift {
            val = val.checked_mul(10)?;
        }
        val
    } else {
        let drop_digits = (-shift) as usize;
        if drop_digits > sig.len() {
            return Some(0);
        }
        let keep = sig.len() - drop_digits;
        let mut val: u128 = 0;
        for &b in &sig[..keep] {
            val = val.checked_mul(10)?.checked_add(u128::from(b - b'0'))?;
        }
        let round_up = sig[keep] >= b'5';
        if round_up {
            val = val.checked_add(1)?;
        }
        val
    };
    let pico_u64 = u64::try_from(pico).ok()?;
    if pico_u64 > MAX_PICO_USD_PER_TOKEN {
        return None;
    }
    Some(pico_u64)
}

#[derive(Debug)]
pub struct PriceRule {
    pub rule_id: &'static str,
    pub model: &'static str,
    pub effective_from_ms: i64,
    pub effective_until_ms: Option<i64>,
    pub long_context_tiered: bool,
    // Pico-USD per token: input, output, cache write, cache read.
    rates: [u32; 4],
}
const fn rule(
    rule_id: &'static str,
    model: &'static str,
    effective_from_ms: i64,
    effective_until_ms: Option<i64>,
    long_context_tiered: bool,
    rates: [u32; 4],
) -> PriceRule {
    PriceRule {
        rule_id,
        model,
        effective_from_ms,
        effective_until_ms,
        long_context_tiered,
        rates,
    }
}
#[rustfmt::skip]
pub static RULES:&[PriceRule]=&[
    rule("gpt-6-astra-standard-2026-09-03-v1", "gpt-6-astra", ASTRA_START, None, true, [10_000_000, 50_000_000, 12_500_000, 1_000_000]),
    rule("gpt-5.6-sol-v1", "gpt-5.6-sol", i64::MIN, None, true, [5_000_000, 30_000_000, 6_250_000, 500_000]),
    rule("gpt-5.6-terra-launch-v1", "gpt-5.6-terra", i64::MIN, Some(PRICE_CUT), true, [2_500_000, 15_000_000, 3_125_000, 250_000]),
    rule("gpt-5.6-terra-2026-07-30-v1", "gpt-5.6-terra", PRICE_CUT, None, true, [2_000_000, 12_000_000, 2_500_000, 200_000]),
    rule("gpt-5.6-luna-launch-v1", "gpt-5.6-luna", i64::MIN, Some(PRICE_CUT), true, [1_000_000, 6_000_000, 1_250_000, 100_000]),
    rule("gpt-5.6-luna-2026-07-30-v1", "gpt-5.6-luna", PRICE_CUT, None, true, [200_000, 1_200_000, 250_000, 20_000]),
    rule("gpt-5.4-mini-v1", "gpt-5.4-mini", i64::MIN, None, false, [750_000, 4_500_000, 750_000, 75_000]),
    rule("gpt-5.4-nano-v1", "gpt-5.4-nano", i64::MIN, None, false, [200_000, 1_250_000, 200_000, 20_000]),
    rule("gpt-5.4-v1", "gpt-5.4", i64::MIN, None, false, [2_500_000, 15_000_000, 2_500_000, 250_000]),
    rule("gpt-5.3-codex-v1", "gpt-5.3-codex", i64::MIN, None, false, [1_750_000, 14_000_000, 1_750_000, 175_000]),
    rule("gpt-5.2-codex-v1", "gpt-5.2-codex", i64::MIN, None, false, [1_750_000, 14_000_000, 1_750_000, 175_000]),
    rule("gpt-5.1-codex-mini-v1", "gpt-5.1-codex-mini", i64::MIN, None, false, [250_000, 2_000_000, 250_000, 25_000]),
    rule("gpt-5.1-codex-v1", "gpt-5.1-codex", i64::MIN, None, false, [1_250_000, 10_000_000, 1_250_000, 125_000]),
    rule("gpt-5-codex-v1", "gpt-5-codex", i64::MIN, None, false, [1_250_000, 10_000_000, 1_250_000, 125_000]),
    rule("codex-mini-latest-v1", "codex-mini-latest", i64::MIN, None, false, [1_500_000, 6_000_000, 1_500_000, 375_000]),
    rule("gpt-4o-v1", "gpt-4o", i64::MIN, None, false, [2_500_000, 10_000_000, 0, 1_250_000]),
    rule("gpt-4-v1", "gpt-4", i64::MIN, None, false, [2_000_000, 8_000_000, 0, 500_000]),
    rule("claude-fable-5-v1", "claude-fable-5", i64::MIN, None, false, [10_000_000, 50_000_000, 12_500_000, 1_000_000]),
    rule("claude-opus-5-v1", "claude-opus-5", i64::MIN, None, false, [5_000_000, 25_000_000, 6_250_000, 500_000]),
    rule("claude-opus-4-v1", "claude-opus-4", i64::MIN, None, false, [15_000_000, 75_000_000, 18_750_000, 1_500_000]),
    rule("claude-sonnet-4-v1", "claude-sonnet-4", i64::MIN, None, false, [3_000_000, 15_000_000, 3_750_000, 300_000]),
    rule("claude-haiku-4-v1", "claude-haiku-4", i64::MIN, None, false, [1_000_000, 5_000_000, 1_250_000, 100_000]),
    rule("claude-haiku-v1", "claude-haiku", i64::MIN, None, false, [800_000, 4_000_000, 1_000_000, 80_000]),
    rule("claude-sonnet-5-promo-v1", "claude-sonnet-5", i64::MIN, Some(SONNET_START), false, [2_000_000, 10_000_000, 2_500_000, 200_000]),
    rule("claude-sonnet-5-standard-v1", "claude-sonnet-5", SONNET_START, None, false, [3_000_000, 15_000_000, 3_750_000, 300_000]),
    rule("gemini-4-hydrogen-v1", "gemini-4-hydrogen", i64::MIN, None, false, [1_500_000, 7_500_000, 83_333, 75_000]),
];

/// Remove one recognized suffix so a more specific rule can win at each step.
fn strip_model_suffix(model: &str) -> Option<&str> {
    let (base, suffix) = model.rsplit_once('-')?;
    if matches!(
        suffix,
        "tiered" | "thinking" | "minimal" | "low" | "medium" | "high" | "xhigh"
    ) || (suffix.len() == 8 && suffix.bytes().all(|c| c.is_ascii_digit()))
    {
        return Some(base);
    }
    let bytes = model.as_bytes();
    if let Some(n) = bytes.len().checked_sub(11) {
        if bytes[n..].iter().enumerate().all(|(i, c)| {
            if matches!(i, 0 | 5 | 8) {
                *c == b'-'
            } else {
                c.is_ascii_digit()
            }
        }) {
            return Some(&model[..n]);
        }
    }
    None
}

fn match_model<T>(raw: &str, mut lookup: impl FnMut(Option<&str>, &str) -> Option<T>) -> Option<T> {
    let lower = raw.trim().to_ascii_lowercase();
    let (vendor, mut model) = match lower.split_once('/') {
        Some((vendor, model)) => (Some(vendor), model),
        None => (None, lower.as_str()),
    };
    let dotted = hyphen_to_dot_minor(model);
    while !model.is_empty() {
        if let Some(found) = lookup(vendor, model) {
            return Some(found);
        }
        if let Some(dotted) = &dotted {
            // Replacing a hyphen with a dot preserves every suffix boundary.
            if let Some(found) = lookup(vendor, &dotted[..model.len()]) {
                return Some(found);
            }
        }
        if model == "gpt-5.6" {
            if let Some(found) = lookup(vendor, "gpt-5.6-sol") {
                return Some(found);
            }
        }
        model = strip_model_suffix(model)?;
    }
    None
}

fn static_rule(vendor: Option<&str>, model: &str, timestamp_ms: i64) -> Option<&'static PriceRule> {
    if vendor.is_some() && vendor != preferred_vendor(model) {
        return None;
    }
    // These historical built-in mappings do not identify a remote catalog entry.
    let model = match model {
        "gpt-5.1-codex-max" => "gpt-5.1-codex",
        "claude-opus-4-5" | "claude-opus-4-6" | "claude-opus-4-7" | "claude-opus-4-8" => {
            "claude-opus-5"
        }
        "claude-sonnet" => "claude-sonnet-4",
        other => other,
    };
    RULES.iter().find(|r| {
        r.model == model
            && timestamp_ms >= r.effective_from_ms
            && r.effective_until_ms.map_or(true, |end| timestamp_ms < end)
    })
}

pub fn resolve_rule(raw: &str, timestamp_ms: i64) -> Option<&'static PriceRule> {
    match_model(raw, |vendor, model| {
        static_rule(vendor, model, timestamp_ms)
    })
}

fn unpriced(reason: UnpricedReason) -> PricingPrecision {
    PricingPrecision::Unpriced { reason }
}

fn validate_tokens(t: &TokenVector) -> Result<(), PricingPrecision> {
    if t.reasoning_output_tokens > t.output_tokens
        || u128::from(t.input_tokens)
            != u128::from(t.non_cached_input_tokens) + u128::from(t.cache_read_tokens)
    {
        return Err(unpriced(UnpricedReason::InvalidTokenCount));
    }
    Ok(())
}

fn hyphen_to_dot_minor(model: &str) -> Option<String> {
    let mut version = model;
    while let Some(base) = strip_model_suffix(version) {
        version = base;
    }
    let suffix = &model[version.len()..];
    let (prefix, minor) = version.rsplit_once('-')?;
    let (head, major) = prefix.rsplit_once('-')?;
    if !head.is_empty()
        && !major.is_empty()
        && major.len() <= 2
        && !minor.is_empty()
        && minor.len() <= 2
        && major.bytes().all(|b| b.is_ascii_digit())
        && minor.bytes().all(|b| b.is_ascii_digit())
    {
        Some(format!("{head}-{major}.{minor}{suffix}"))
    } else {
        None
    }
}

fn preferred_vendor(bare: &str) -> Option<&'static str> {
    if bare.starts_with("gpt-")
        || bare.starts_with("codex-")
        || bare.starts_with("o1")
        || bare.starts_with("o3")
        || bare.starts_with("o4")
    {
        Some("openai")
    } else if bare.starts_with("gemini-") {
        Some("google")
    } else if bare.starts_with("claude-") {
        Some("anthropic")
    } else {
        None
    }
}

impl PricingCatalog {
    fn find_unique_bare(&self, bare: &str) -> Option<&DynamicPriceRule> {
        if let Some(vendor) = preferred_vendor(bare) {
            let expected = format!("{vendor}/{bare}");
            if let Some(found) = self.rules.iter().find(|r| r.catalog_id == expected) {
                return Some(found);
            }
        }
        let mut matches = self.rules.iter().filter(|r| r.model == bare);
        let first = matches.next()?;
        if matches.all(|other| other.rates == first.rates && other.overrides == first.overrides) {
            Some(first)
        } else {
            None
        }
    }

    fn lookup(&self, vendor: Option<&str>, model: &str) -> Option<&DynamicPriceRule> {
        if let Some(vendor) = vendor {
            let id = format!("{vendor}/{model}");
            return self.rules.iter().find(|r| r.catalog_id == id);
        }
        self.rules
            .iter()
            .find(|r| r.catalog_id == model)
            .or_else(|| self.find_unique_bare(model))
    }

    pub fn resolve(&self, raw: &str) -> Option<&DynamicPriceRule> {
        match_model(raw, |vendor, model| self.lookup(vendor, model))
    }

    /// Bump the version when local matching or built-in pricing changes.
    pub fn repricing_key(&self) -> String {
        const PRICING_VERSION: u32 = 2;
        format!("v{PRICING_VERSION}:{}", self.content_hash)
    }
}

fn estimate_static_rule(
    rule: &'static PriceRule,
    t: &TokenVector,
    single_request_evidence: bool,
) -> Result<UsageCostEstimate, PricingPrecision> {
    let invalid = || unpriced(UnpricedReason::InvalidTokenCount);
    validate_tokens(t)?;
    let long = rule.long_context_tiered && t.prompt_tokens() > 272_000;
    if long && !single_request_evidence {
        return Err(unpriced(
            UnpricedReason::MissingSingleRequestEvidenceForLongContext,
        ));
    }
    let [input, output, write, read] = rule.rates.map(u128::from);
    // Keep half-rate output multipliers exact; round once per final amount.
    let input_factor = if long { 4 } else { 2 };
    let output_factor = if long { 3 } else { 2 };
    let prompt = input * u128::from(t.non_cached_input_tokens)
        + write * u128::from(t.cache_creation_tokens)
        + read * u128::from(t.cache_read_tokens);
    let cost = prompt * input_factor + output * u128::from(t.output_tokens) * output_factor;
    let savings = input.saturating_sub(read) * u128::from(t.cache_read_tokens) * input_factor;
    let round = |n: u128| i64::try_from((n + 1_000_000) / 2_000_000).map_err(|_| invalid());
    Ok(UsageCostEstimate {
        cost_micro_usd: round(cost)?,
        cache_savings_micro_usd: round(savings)?,
        precision: PricingPrecision::Exact {
            rule_id: rule.rule_id.to_owned(),
        },
    })
}

fn estimate_dynamic_rule(
    rule: &DynamicPriceRule,
    t: &TokenVector,
    single_request_evidence: bool,
) -> Result<UsageCostEstimate, PricingPrecision> {
    let invalid = || unpriced(UnpricedReason::InvalidTokenCount);
    validate_tokens(t)?;
    let prompt_tokens = t.prompt_tokens();
    let active_override = rule
        .overrides
        .iter()
        .filter(|ov| prompt_tokens >= u128::from(ov.min_prompt_tokens))
        .max_by_key(|ov| ov.min_prompt_tokens);
    if active_override.is_some() && !single_request_evidence {
        return Err(unpriced(
            UnpricedReason::MissingSingleRequestEvidenceForLongContext,
        ));
    }
    let (input_rate, output_rate, write_rate, read_rate) = match active_override {
        Some(ov) => (
            ov.rates.input,
            ov.rates.output,
            ov.rates.cache_write.or(rule.rates.cache_write),
            ov.rates.cache_read.or(rule.rates.cache_read),
        ),
        None => (
            rule.rates.input,
            rule.rates.output,
            rule.rates.cache_write,
            rule.rates.cache_read,
        ),
    };
    let read_pico = if t.cache_read_tokens > 0 {
        u128::from(read_rate.ok_or_else(|| unpriced(UnpricedReason::UnknownModel))?)
    } else {
        0
    };
    let write_pico = if t.cache_creation_tokens > 0 {
        u128::from(write_rate.ok_or_else(|| unpriced(UnpricedReason::UnknownModel))?)
    } else {
        0
    };
    let input_pico = u128::from(input_rate);
    let output_pico = u128::from(output_rate);

    let cost_pico = input_pico
        .checked_mul(u128::from(t.non_cached_input_tokens))
        .and_then(|acc| {
            acc.checked_add(write_pico.checked_mul(u128::from(t.cache_creation_tokens))?)
        })
        .and_then(|acc| acc.checked_add(read_pico.checked_mul(u128::from(t.cache_read_tokens))?))
        .and_then(|acc| acc.checked_add(output_pico.checked_mul(u128::from(t.output_tokens))?))
        .ok_or_else(invalid)?;
    let savings_pico = if t.cache_read_tokens > 0 {
        input_pico
            .saturating_sub(read_pico)
            .checked_mul(u128::from(t.cache_read_tokens))
            .ok_or_else(invalid)?
    } else {
        0
    };
    let round = |pico: u128| {
        pico.checked_add(500_000)
            .and_then(|n| i64::try_from(n / 1_000_000).ok())
            .ok_or_else(invalid)
    };
    Ok(UsageCostEstimate {
        cost_micro_usd: round(cost_pico)?,
        cache_savings_micro_usd: round(savings_pico)?,
        precision: PricingPrecision::Exact {
            rule_id: rule.rule_id.clone(),
        },
    })
}

pub fn estimate_usage_cost_with_catalog(
    model: &str,
    timestamp_ms: i64,
    t: &TokenVector,
    single_request_evidence: bool,
    catalog: Option<&PricingCatalog>,
) -> Result<UsageCostEstimate, PricingPrecision> {
    let mut fallback = None;
    let estimate = match_model(model, |vendor, candidate| {
        if let Some(rule) = static_rule(vendor, candidate, timestamp_ms) {
            if catalog.is_none() || rule.effective_until_ms.is_some() {
                return Some(estimate_static_rule(rule, t, single_request_evidence));
            }
            fallback.get_or_insert(rule);
        }
        catalog?
            .lookup(vendor, candidate)
            .map(|rule| estimate_dynamic_rule(rule, t, single_request_evidence))
    });
    if let Some(estimate) = estimate {
        return estimate;
    }
    let rule = fallback.ok_or_else(|| unpriced(UnpricedReason::UnknownModel))?;
    estimate_static_rule(rule, t, single_request_evidence)
}

pub fn estimate_usage_cost(
    model: &str,
    timestamp_ms: i64,
    t: &TokenVector,
    single_request_evidence: bool,
) -> Result<UsageCostEstimate, PricingPrecision> {
    let catalog = active_catalog();
    estimate_usage_cost_with_catalog(
        model,
        timestamp_ms,
        t,
        single_request_evidence,
        catalog.as_deref(),
    )
}

impl UsageEntry {
    pub fn reprice_with_catalog(&mut self, catalog: Option<&PricingCatalog>) {
        let result = estimate_usage_cost_with_catalog(
            &self.raw_model,
            self.timestamp_ms,
            &self.tokens,
            self.single_request_evidence,
            catalog,
        );
        self.cost_micro_usd = result.as_ref().ok().map(|v| v.cost_micro_usd);
        self.cache_savings_micro_usd = result.as_ref().ok().map(|v| v.cache_savings_micro_usd);
        self.pricing_precision = result.map_or_else(|p| p, |v| v.precision);
        self.price_rule_id = match &self.pricing_precision {
            PricingPrecision::Exact { rule_id } => Some(rule_id.clone()),
            PricingPrecision::Unpriced { .. } => None,
        };
    }

    pub fn reprice(&mut self) {
        let catalog = active_catalog();
        self.reprice_with_catalog(catalog.as_deref());
    }
}
