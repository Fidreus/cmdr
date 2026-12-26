//! A minimal per-model price table for honest cost estimation (spec §2.4, plan §5).
//!
//! Prices are USD per **million tokens**, quoted the way providers publish them, split into
//! prompt (input), completion (output), and the two prompt-cache rates: a cache READ (a prefix
//! the provider already holds, billed at a fraction of input) and a cache WRITE (input the call
//! stored for the next one, which Claude and GPT-5.6+ bill above plain input). Matched by
//! exact model id, a dated snapshot of it included.
//!
//! **A model release never inherits its predecessor's price.** Prefix matching did that:
//! `claude-opus-5-6` read as `claude-opus-5` and showed $4.98 for about $3.78. Now an id the
//! table doesn't name is unpriced until somebody adds its row ([`names_model`]).
//!
//! **PRICES DRIFT — verify against each provider's pricing page at release time.** A model NOT in the table is
//! UNPRICED: the meter records its tokens with cost 0 and `priced = false`, so the UI shows
//! the token counts with cost "unknown", never a silent $0. A local model is free/on-device:
//! cost 0 and `priced = true`. This honest miss-path is the point — an approximate estimate
//! for known models, and an explicit "unknown" (never a fake zero) for everything else.

use crate::llm::types::{AgentUsage, ProviderTag};

mod assumed;
pub(crate) use assumed::assumed_cost;

/// The outcome of pricing one completed call.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PricedCost {
    /// Integer micro-USD estimate (0 when local or unpriced).
    pub cost_micros: i64,
    /// False when the model wasn't in the table (an unknown cloud model): the cost is
    /// unknown, shown as such, never a silent $0.
    pub priced: bool,
}

/// One model's price, USD per million tokens. Matched by [`names_model`].
struct ModelPrice {
    id: &'static str,
    prompt_usd_per_mtok: f64,
    completion_usd_per_mtok: f64,
    /// A prompt token read back from the provider's cache.
    cache_read_usd_per_mtok: f64,
    /// A prompt token written to the cache. Plain input where the provider charges nothing extra.
    cache_write_usd_per_mtok: f64,
    /// What a long prompt does to the rates, `None` where every prompt costs the same.
    long_prompt: Option<LongPrompt>,
}

/// Some models bill a WHOLE request (the cached share and the output too) at higher rates once
/// its prompt passes a size. Every published case multiplies all three input rates alike.
#[derive(Clone, Copy)]
struct LongPrompt {
    /// The largest prompt, cached tokens included, that still pays the base rates.
    past_tokens: u32,
    input_times: f64,
    output_times: f64,
}

/// OpenAI's flagships past 272,000 prompt tokens, and Gemini Pro past 200,000: double the input
/// rates, 1.5x the output.
const fn doubled_past(past_tokens: u32) -> LongPrompt {
    LongPrompt {
        past_tokens,
        input_times: 2.0,
        output_times: 1.5,
    }
}

const OPENAI_LONG: LongPrompt = doubled_past(272_000);
const GEMINI_PRO_LONG: LongPrompt = doubled_past(200_000);
/// Haiku 5.5 past 100,000 prompt tokens: five times every rate.
const HAIKU_LONG: LongPrompt = LongPrompt {
    past_tokens: 100_000,
    input_times: 5.0,
    output_times: 5.0,
};

impl ModelPrice {
    const fn with_long(mut self, long_prompt: LongPrompt) -> Self {
        self.long_prompt = Some(long_prompt);
        self
    }
}

/// A Claude row. Every Claude bills a 5-minute cache write at 1.25x input (the TTL Cmdr asks
/// for) and a cache read at `read_share` of input.
const fn claude(id: &'static str, input: f64, output: f64, read_share: f64) -> ModelPrice {
    rates(id, input, output, input * read_share, input * 1.25)
}

/// A row whose cache writes cost plain input (OpenAI before GPT-5.6, Gemini's implicit
/// caching), with its published cached-input rate. A model with no cached rate (`*-pro`) reads
/// at full input, `cached = input`.
const fn free_writes(id: &'static str, input: f64, output: f64, cached: f64) -> ModelPrice {
    rates(id, input, output, cached, input)
}

/// A row with every rate spelled out, as GPT-5.6 and later publish them (30-minute cache write).
const fn rates(id: &'static str, input: f64, output: f64, cached: f64, write: f64) -> ModelPrice {
    ModelPrice {
        id,
        prompt_usd_per_mtok: input,
        completion_usd_per_mtok: output,
        cache_read_usd_per_mtok: cached,
        cache_write_usd_per_mtok: write,
        long_prompt: None,
    }
}

/// Anthropic's first-party rates (verified 2026-12-22 against
/// platform.claude.com/docs/en/about-claude/pricing, base prices, cache multipliers, and Haiku
/// 5.5's long-prompt rates). The Claude 3 rows are no longer listed there and keep their last
/// published price.
const ANTHROPIC_PRICES: &[ModelPrice] = &[
    claude("claude-fable-5-2", 8.00, 40.00, 0.025),
    claude("claude-mythos-5-2", 8.00, 40.00, 0.025),
    claude("claude-fable-5-1", 10.00, 50.00, 0.025),
    claude("claude-mythos-5-1", 10.00, 50.00, 0.025),
    claude("claude-fable-5", 10.00, 50.00, 0.1),
    claude("claude-mythos-5", 10.00, 50.00, 0.1),
    claude("claude-opus-5-6", 4.00, 20.00, 0.05),
    claude("claude-opus-5-5", 4.00, 20.00, 0.05),
    claude("claude-opus-5", 5.00, 25.00, 0.1),
    claude("claude-opus-4-8", 5.00, 25.00, 0.1),
    claude("claude-opus-4-7", 5.00, 25.00, 0.1),
    claude("claude-opus-4-6", 5.00, 25.00, 0.1),
    claude("claude-opus-4-5", 5.00, 25.00, 0.1),
    claude("claude-opus-4-1", 15.00, 75.00, 0.1),
    claude("claude-opus-4", 15.00, 75.00, 0.1),
    claude("claude-sonnet-5-6", 2.00, 10.00, 0.05),
    claude("claude-sonnet-5-5", 2.00, 10.00, 0.05),
    claude("claude-sonnet-5", 2.00, 10.00, 0.1),
    claude("claude-sonnet-4-6", 3.00, 15.00, 0.1),
    claude("claude-sonnet-4-5", 3.00, 15.00, 0.1),
    claude("claude-sonnet-4", 3.00, 15.00, 0.1),
    claude("claude-haiku-5-5", 0.10, 0.50, 0.1).with_long(HAIKU_LONG),
    claude("claude-haiku-4-5", 1.00, 5.00, 0.1),
    claude("claude-3-5-haiku", 0.80, 4.00, 0.1),
    claude("claude-3-7-sonnet", 3.00, 15.00, 0.1),
    claude("claude-3-5-sonnet", 3.00, 15.00, 0.1),
];

/// OpenAI's standard-tier rates (verified 2026-12-22 against
/// developers.openai.com/api/docs/pricing.md, the long-context columns included). GPT-5.6 and
/// later bill a 30-minute cache write at 1.25x input; earlier models write for free. The rows
/// under the second comment have left that page (retired or retiring) and keep the price it
/// listed on 2026-10-29.
const OPENAI_PRICES: &[ModelPrice] = &[
    rates("gpt-6.3-astra", 8.00, 40.00, 0.40, 10.00).with_long(OPENAI_LONG),
    rates("gpt-6.2-astra", 8.00, 40.00, 0.40, 10.00).with_long(OPENAI_LONG),
    rates("gpt-6.2-sol", 2.00, 10.00, 0.10, 2.50).with_long(OPENAI_LONG),
    rates("gpt-6.1-sol", 2.00, 10.00, 0.10, 2.50).with_long(OPENAI_LONG),
    rates("gpt-6.1-terra", 1.00, 5.00, 0.05, 1.25).with_long(OPENAI_LONG),
    rates("gpt-6-astra", 10.00, 50.00, 1.00, 12.50).with_long(OPENAI_LONG),
    rates("gpt-6-sol", 2.00, 10.00, 0.20, 2.50).with_long(OPENAI_LONG),
    rates("gpt-6-luna", 0.10, 0.50, 0.01, 0.125).with_long(OPENAI_LONG),
    rates("gpt-5.6-sol", 5.00, 30.00, 0.50, 6.25).with_long(OPENAI_LONG),
    rates("gpt-5.6-terra", 2.00, 12.00, 0.20, 2.50).with_long(OPENAI_LONG),
    rates("gpt-5.6-luna", 0.20, 1.20, 0.02, 0.25).with_long(OPENAI_LONG),
    free_writes("gpt-5.5-pro", 30.00, 180.00, 30.00).with_long(OPENAI_LONG),
    free_writes("gpt-5.5", 5.00, 30.00, 0.50).with_long(OPENAI_LONG),
    free_writes("gpt-5.4-pro", 30.00, 180.00, 30.00).with_long(OPENAI_LONG),
    free_writes("gpt-5.4", 2.50, 15.00, 0.25).with_long(OPENAI_LONG),
    free_writes("gpt-5.4-mini", 0.75, 4.50, 0.075),
    free_writes("gpt-5.4-nano", 0.20, 1.25, 0.02),
    free_writes("gpt-5.2-pro", 21.00, 168.00, 21.00),
    free_writes("gpt-5.2", 1.75, 14.00, 0.175),
    free_writes("gpt-5.1", 1.25, 10.00, 0.125),
    free_writes("gpt-4o-mini", 0.15, 0.60, 0.075),
    free_writes("gpt-4o", 2.50, 10.00, 1.25),
    free_writes("gpt-4.1-mini", 0.40, 1.60, 0.10),
    free_writes("gpt-4.1", 2.00, 8.00, 0.50),
    // Off the page.
    free_writes("gpt-5.3-codex", 1.75, 14.00, 0.175),
    free_writes("gpt-5-mini", 0.25, 2.00, 0.025),
    free_writes("gpt-5-nano", 0.05, 0.40, 0.005),
    free_writes("gpt-5-pro", 15.00, 120.00, 15.00),
    free_writes("gpt-5", 1.25, 10.00, 0.125),
    free_writes("gpt-4.1-nano", 0.10, 0.40, 0.025),
    free_writes("o4-mini", 1.10, 4.40, 0.275),
];

/// Gemini's paid-tier text rates (verified 2026-12-22 against
/// ai.google.dev/gemini-api/docs/pricing). Implicit caching writes nothing extra. Gemini 3.6 and
/// 3.8 Flash carry their price from 2027-01-01; until then Google charges half, so an estimate
/// before that date reads high. The rows under the second comment have left that page and keep
/// the price it listed on 2026-10-29. 2.0 Flash's cached rate wasn't on it, so its reads price at
/// full input: a high estimate rather than a guessed discount.
const GEMINI_PRICES: &[ModelPrice] = &[
    free_writes("gemini-4-carbon", 4.00, 20.00, 0.20),
    free_writes("gemini-4-neon", 3.00, 15.00, 0.15),
    free_writes("gemini-4-hydrogen", 1.50, 7.50, 0.075),
    free_writes("gemini-helium", 1.50, 7.50, 0.075),
    free_writes("gemini-3.8-flash", 1.50, 7.50, 0.15),
    free_writes("gemini-3.6-flash", 1.50, 7.50, 0.15),
    free_writes("gemini-3.5-flash-lite", 0.30, 2.50, 0.03),
    free_writes("gemini-3.1-flash-lite", 0.25, 1.50, 0.025),
    free_writes("gemini-3.1-pro-preview", 2.00, 12.00, 0.20).with_long(GEMINI_PRO_LONG),
    free_writes("gemini-3.1-pro-preview-customtools", 2.00, 12.00, 0.20).with_long(GEMINI_PRO_LONG),
    free_writes("gemini-3-flash-preview", 0.50, 3.00, 0.05),
    free_writes("gemini-2.5-flash-lite", 0.10, 0.40, 0.01),
    // Off the page.
    free_writes("gemini-2.5-flash", 0.30, 2.50, 0.03),
    free_writes("gemini-2.5-pro", 1.25, 10.00, 0.125),
    free_writes("gemini-2.0-flash", 0.10, 0.40, 0.10),
];

/// Price ONE completed call's usage (❌ never a sum of calls: a long prompt's rates turn on each
/// call's own size). Local ⇒ free + priced; a known cloud model ⇒
/// estimated + priced; an unknown cloud model ⇒ 0 + unpriced (shown "unknown", never $0).
///
/// `usage.prompt_tokens` is the whole input, the cached share included (genai normalizes every
/// adapter that way), so the plain-input part is what's left after the cache reads and writes.
pub fn price_call(provider: ProviderTag, model: &str, usage: AgentUsage) -> PricedCost {
    if provider == ProviderTag::Local {
        return PricedCost {
            cost_micros: 0,
            priced: true,
        };
    }
    let Some(price) = lookup_price(provider, model) else {
        return PricedCost {
            cost_micros: 0,
            priced: false,
        };
    };
    PricedCost {
        cost_micros: cost_micros(price, usage),
        priced: true,
    }
}

/// One call's tokens at `price`'s rates, in micro-USD.
fn cost_micros(price: &ModelPrice, usage: AgentUsage) -> i64 {
    let read = f64::from(usage.cache_read_tokens);
    let write = f64::from(usage.cache_write_tokens);
    let plain = f64::from(
        usage
            .prompt_tokens
            .saturating_sub(usage.cache_read_tokens)
            .saturating_sub(usage.cache_write_tokens),
    );
    // cost_micros = tokens * usd_per_mtok (derivation: micro-USD = USD * 1e6, and
    // USD = tokens/1e6 * usd_per_mtok, so the 1e6 factors cancel). Round to the nearest
    // micro-USD.
    let input = plain * price.prompt_usd_per_mtok
        + read * price.cache_read_usd_per_mtok
        + write * price.cache_write_usd_per_mtok;
    let output = f64::from(usage.completion_tokens) * price.completion_usd_per_mtok;
    let micros = match price.long_prompt {
        Some(long) if usage.prompt_tokens > long.past_tokens => input * long.input_times + output * long.output_times,
        _ => input + output,
    };
    micros.round() as i64
}

/// What sending a cached prompt of `prompt_tokens` again would cost with its cache gone: all of
/// it written anew. `None` for a model without a price. What keeping the cache alive is worth.
pub(crate) fn rewrite_cost(provider: ProviderTag, model: &str, prompt_tokens: u32) -> Option<i64> {
    let usage = AgentUsage {
        prompt_tokens,
        cache_write_tokens: prompt_tokens,
        ..AgentUsage::default()
    };
    let cost = price_call(provider, model, usage);
    cost.priced.then_some(cost.cost_micros)
}

/// Find the price for a provider+model, or `None` for a model the tables don't name.
fn lookup_price(provider: ProviderTag, model: &str) -> Option<&'static ModelPrice> {
    let (table, model) = match provider {
        ProviderTag::Anthropic => (ANTHROPIC_PRICES, model.to_string()),
        // The Responses API is the same OpenAI catalog, priced identically.
        ProviderTag::OpenAiResponses => (OPENAI_PRICES, model.to_string()),
        ProviderTag::OpenAi => vendor_routed(model).unwrap_or((OPENAI_PRICES, model.to_string())),
        ProviderTag::Gemini => (GEMINI_PRICES, model.to_string()),
        ProviderTag::Local => return None,
    };
    table.iter().find(|price| names_model(price.id, &model))
}

/// Whether `model` is the model `id` names: the id itself, its `-latest` alias, or a snapshot of
/// it (`-20251101`, `-2026-03-17`, `-001`). A one- or two-digit tail is a later version
/// (`claude-opus-5` against `claude-opus-5-6`) and a word is a variant (`gpt-4o-mini`), each with
/// a price of its own.
pub(super) fn names_model(id: &str, model: &str) -> bool {
    let Some(rest) = model.strip_prefix(id) else {
        return false;
    };
    if rest.is_empty() || rest == "-latest" {
        return true;
    }
    let Some(snapshot) = rest.strip_prefix('-') else {
        return false;
    };
    let is_digits = |part: &str| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit());
    snapshot.split('-').all(is_digits) && snapshot.split('-').next().is_some_and(|first| first.len() >= 3)
}

/// A chat-completions id that names its maker the way OpenRouter does (`anthropic/claude-sonnet-5.5`,
/// `openai/gpt-6.1-sol`, `google/gemini-2.5-flash`), as that maker's table and id. OpenRouter
/// passes the maker's own price through. Its Claude ids write versions with dots where
/// Anthropic's use dashes. A `~anthropic/…-latest` alias names no version, so it stays unpriced.
fn vendor_routed(model: &str) -> Option<(&'static [ModelPrice], String)> {
    let (vendor, id) = model.split_once('/')?;
    match vendor {
        "anthropic" => Some((ANTHROPIC_PRICES, id.replace('.', "-"))),
        "openai" => Some((OPENAI_PRICES, id.to_string())),
        "google" => Some((GEMINI_PRICES, id.to_string())),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
