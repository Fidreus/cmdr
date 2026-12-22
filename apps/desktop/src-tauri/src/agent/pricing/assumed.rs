//! What a model with no price is assumed to cost at most, so the spend pause still checks in on it.
//!
//! ⚠️ For that decision only. It's a ceiling picked to ask rather soon than late, ❌ never an
//! estimate to store, show, or stop cache warming by: everywhere else the cost stays "unknown".

use super::{ModelPrice, cost_micros, lookup_price};
use crate::agent::llm::types::{AgentUsage, ProviderTag};

/// A model maker's families, each with the row its unknown members count as.
struct Maker {
    /// Whose table the rows are in.
    table: ProviderTag,
    /// `(words, row)`: a model whose id has all the words counts as `row`, the family's dearest
    /// current price (`every_stand_in_is_its_familys_dearest_current_row`). First match wins.
    families: &'static [(&'static [&'static str], &'static str)],
    /// For a family nobody has heard of: the maker's dearest row a new model could plausibly
    /// replace, which leaves out the `-pro` tier and limited-access Mythos.
    unknown_family: &'static str,
}

/// Opus 4 and 4.1 don't count: retired, at three times what any current Opus costs, so they'd bring
/// the question up absurdly early.
const ANTHROPIC: Maker = Maker {
    table: ProviderTag::Anthropic,
    families: &[
        (&["opus"], "claude-opus-5"),
        (&["sonnet"], "claude-sonnet-4-6"),
        (&["haiku"], "claude-haiku-4-5"),
        (&["fable"], "claude-fable-5"),
        (&["mythos"], "claude-mythos-5"),
    ],
    unknown_family: "claude-fable-5",
};

const OPENAI: Maker = Maker {
    table: ProviderTag::OpenAiResponses,
    families: &[
        (&["pro"], "gpt-5.5-pro"),
        (&["astra"], "gpt-6-astra"),
        (&["sol"], "gpt-5.6-sol"),
        (&["terra"], "gpt-5.6-terra"),
        (&["luna"], "gpt-5.6-luna"),
        (&["mini"], "gpt-5.4-mini"),
        (&["nano"], "gpt-5.4-nano"),
    ],
    unknown_family: "gpt-6-astra",
};

const GEMINI: Maker = Maker {
    table: ProviderTag::Gemini,
    families: &[
        (&["carbon"], "gemini-4-carbon"),
        (&["neon"], "gemini-4-neon"),
        (&["hydrogen"], "gemini-4-hydrogen"),
        (&["helium"], "gemini-helium"),
        (&["pro"], "gemini-3.1-pro-preview"),
        (&["flash", "lite"], "gemini-3.5-flash-lite"),
        (&["flash"], "gemini-3.8-flash"),
    ],
    unknown_family: "gemini-4-carbon",
};

/// What the spend pause counts for one call of a model with no price: the same tokens at the price
/// of [`stand_in`]. `None` for a model that has a price, a local one, and one nothing here can place.
pub fn assumed_cost(provider: ProviderTag, model: &str, usage: AgentUsage) -> Option<i64> {
    if lookup_price(provider, model).is_some() {
        return None;
    }
    stand_in(provider, model).map(|price| cost_micros(price, usage))
}

/// The row an unpriced model counts as, or `None` when its id doesn't say who makes it.
fn stand_in(provider: ProviderTag, model: &str) -> Option<&'static ModelPrice> {
    if provider == ProviderTag::Local || model.ends_with(":free") {
        return None;
    }
    // OpenRouter's `maker/model`, its `~maker/model-latest` alias included. Any other `x/model` is
    // some host's own naming, whose prices nobody here knows.
    let id = match model.trim_start_matches('~').split_once('/') {
        Some(("anthropic" | "openai" | "google", id)) => id,
        Some(_) => return None,
        None => model,
    };
    let maker = maker_of(id)?;
    let words: Vec<&str> = id.split('-').collect();
    let row = maker
        .families
        .iter()
        .find(|(family, _)| family.iter().all(|word| words.contains(word)))
        .map_or(maker.unknown_family, |(_, row)| row);
    lookup_price(maker.table, row)
}

/// Who makes a model, by how its id starts. Open-weight models have no answer: any host serves them,
/// at a fraction of the maker's flagship price (`gpt-oss`, `gemma`).
fn maker_of(id: &str) -> Option<&'static Maker> {
    let o_series = id
        .strip_prefix('o')
        .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()));
    if id.starts_with("claude-") {
        Some(&ANTHROPIC)
    } else if id.starts_with("gemini-") {
        Some(&GEMINI)
    } else if (id.starts_with("gpt-") && !id.starts_with("gpt-oss")) || id.starts_with("chatgpt-") || o_series {
        Some(&OPENAI)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::super::{ANTHROPIC_PRICES, GEMINI_PRICES, OPENAI_PRICES};
    use super::*;

    /// Adding a dearer row to a family without moving its stand-in would let new models of that
    /// family check in too late.
    #[test]
    fn every_stand_in_is_its_familys_dearest_current_row() {
        // Gone, or going before any new model could stand beside them.
        const RETIRED: &[&str] = &[
            "claude-opus-4",
            "claude-opus-4-1",
            "gpt-4.1-mini",
            "gpt-4.1-nano",
            "o4-mini",
        ];
        for (maker, table) in [
            (&ANTHROPIC, ANTHROPIC_PRICES),
            (&OPENAI, OPENAI_PRICES),
            (&GEMINI, GEMINI_PRICES),
        ] {
            assert!(lookup_price(maker.table, maker.unknown_family).is_some());
            for row in table.iter().filter(|row| !RETIRED.contains(&row.id)) {
                let words: Vec<&str> = row.id.split('-').collect();
                let Some((_, stand_in)) = maker
                    .families
                    .iter()
                    .find(|(family, _)| family.iter().all(|word| words.contains(word)))
                else {
                    continue;
                };
                let stand_in = lookup_price(maker.table, stand_in).expect("a stand-in has a row");
                assert!(
                    stand_in.prompt_usd_per_mtok >= row.prompt_usd_per_mtok
                        && stand_in.completion_usd_per_mtok >= row.completion_usd_per_mtok
                        && stand_in.cache_read_usd_per_mtok >= row.cache_read_usd_per_mtok,
                    "{} is dearer than {}, which stands in for its family",
                    row.id,
                    stand_in.id
                );
            }
        }
    }
}
