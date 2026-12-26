use super::*;

fn plain(prompt_tokens: u32, completion_tokens: u32) -> AgentUsage {
    AgentUsage {
        prompt_tokens,
        completion_tokens,
        ..AgentUsage::default()
    }
}

#[test]
fn local_is_free_and_priced() {
    let cost = price_call(ProviderTag::Local, "any-local-model", plain(1000, 500));
    assert_eq!(
        cost,
        PricedCost {
            cost_micros: 0,
            priced: true
        }
    );
}

#[test]
fn unknown_cloud_model_is_unpriced_never_zero_cost_silently() {
    // The honest miss-path: an unknown cloud model records tokens (elsewhere) but its
    // cost is UNKNOWN, flagged `priced = false`, never a silent $0.
    let cost = price_call(ProviderTag::OpenAi, "some-future-model-9000", plain(1000, 500));
    assert!(!cost.priced, "an unknown model must be flagged unpriced");
    assert_eq!(cost.cost_micros, 0);
}

#[test]
fn known_openai_model_estimates_cost() {
    // gpt-4o-mini: $0.15/Mtok prompt, $0.60/Mtok completion.
    // 1000 * 0.15 + 500 * 0.60 = 150 + 300 = 450 micro-USD ($0.00045).
    let cost = price_call(ProviderTag::OpenAi, "gpt-4o-mini", plain(1000, 500));
    assert!(cost.priced);
    assert_eq!(cost.cost_micros, 450);
}

#[test]
fn a_variant_never_prices_as_its_stem() {
    let mini = price_call(ProviderTag::OpenAi, "gpt-4o-mini-2024-07-18", plain(1_000_000, 0));
    assert_eq!(mini.cost_micros, 150_000, "gpt-4o-mini prompt is $0.15/Mtok");
    let base = price_call(ProviderTag::OpenAi, "gpt-4o-2024-11-20", plain(1_000_000, 0));
    assert_eq!(base.cost_micros, 2_500_000, "gpt-4o prompt is $2.50/Mtok");
}

/// Each Claude generation hits its own row, not its family's catch-all: Opus 5.5 once
/// priced at the $15 Opus 4.1 rate, almost four times its real cost.
#[test]
fn claude_generations_price_apart_within_a_family() {
    let prompt_cost = |model| price_call(ProviderTag::Anthropic, model, plain(1_000_000, 0)).cost_micros;
    assert_eq!(prompt_cost("claude-opus-5-6"), 4_000_000);
    assert_eq!(prompt_cost("claude-opus-5-5"), 4_000_000);
    assert_eq!(prompt_cost("claude-opus-5"), 5_000_000);
    assert_eq!(prompt_cost("claude-opus-4-5-20251101"), 5_000_000);
    assert_eq!(prompt_cost("claude-opus-4-1"), 15_000_000);
    assert_eq!(prompt_cost("claude-sonnet-5-6"), 2_000_000);
    assert_eq!(prompt_cost("claude-sonnet-5-5"), 2_000_000);
    assert_eq!(prompt_cost("claude-sonnet-4-6"), 3_000_000);
    assert_eq!(prompt_cost("claude-haiku-4-5-20251001"), 1_000_000);
    assert_eq!(prompt_cost("claude-fable-5-2"), 8_000_000);
    assert_eq!(prompt_cost("claude-fable-5-1"), 10_000_000);
}

#[test]
fn known_anthropic_and_gemini_models_are_priced() {
    assert!(price_call(ProviderTag::Anthropic, "claude-sonnet-4-5", plain(100, 100)).priced);
    assert!(price_call(ProviderTag::Gemini, "gemini-2.5-flash", plain(100, 100)).priced);
}

/// A second call in a thread reads the first one's prompt back from the cache, and the meter
/// prices that share at the cache rate (#770). Without it a cached chat priced as if every
/// round re-billed the whole thread.
#[test]
fn cache_reads_and_writes_price_at_their_own_rates() {
    // Sonnet 4.6: $3 input, reads 0.1x ($0.30), 5-minute writes 1.25x ($3.75).
    let sonnet = |read, write| {
        let usage = AgentUsage {
            prompt_tokens: 1_000_000,
            completion_tokens: 0,
            cache_read_tokens: read,
            cache_write_tokens: write,
        };
        price_call(ProviderTag::Anthropic, "claude-sonnet-4-6", usage).cost_micros
    };
    assert_eq!(sonnet(1_000_000, 0), 300_000);
    assert_eq!(sonnet(0, 1_000_000), 3_750_000);
    // The uncached remainder still pays plain input: 600K read, 100K written, 300K plain.
    assert_eq!(sonnet(600_000, 100_000), 180_000 + 375_000 + 900_000);
}

#[test]
fn claude_cache_reads_follow_each_models_own_share() {
    let read_cost = |model| {
        let usage = AgentUsage {
            prompt_tokens: 1_000_000,
            cache_read_tokens: 1_000_000,
            ..AgentUsage::default()
        };
        price_call(ProviderTag::Anthropic, model, usage).cost_micros
    };
    assert_eq!(read_cost("claude-opus-5-6"), 200_000, "0.05x of $4");
    assert_eq!(read_cost("claude-opus-5-5"), 200_000, "0.05x of $4");
    assert_eq!(read_cost("claude-sonnet-5-6"), 100_000, "0.05x of $2");
    assert_eq!(read_cost("claude-fable-5-2"), 200_000, "0.025x of $8");
    assert_eq!(read_cost("claude-sonnet-5-5"), 100_000, "0.05x of $2");
    assert_eq!(read_cost("claude-sonnet-5"), 200_000, "0.1x of $2");
    assert_eq!(read_cost("claude-fable-5-1"), 250_000, "0.025x of $10");
    assert_eq!(read_cost("claude-fable-5"), 1_000_000, "0.1x of $10");
}

#[test]
fn gpt_5_6_and_later_pay_for_cache_writes_and_earlier_ones_do_not() {
    let usage = |read, write| AgentUsage {
        prompt_tokens: 1_000_000,
        cache_read_tokens: read,
        cache_write_tokens: write,
        ..AgentUsage::default()
    };
    let sol = |usage| price_call(ProviderTag::OpenAiResponses, "gpt-6.1-sol", usage).cost_micros;
    assert_eq!(sol(usage(1_000_000, 0)), 200_000, "long cached input $0.20");
    assert_eq!(sol(usage(0, 1_000_000)), 5_000_000, "long 30-minute write $5.00");
    let older = |usage| price_call(ProviderTag::OpenAiResponses, "gpt-5.5", usage).cost_micros;
    assert_eq!(older(usage(1_000_000, 0)), 1_000_000, "long cached input $1.00");
    assert_eq!(older(usage(0, 1_000_000)), 10_000_000, "a write is plain input");
}

#[test]
fn new_openai_families_are_priced() {
    for model in [
        "gpt-6.3-astra",
        "gpt-6.2-astra",
        "gpt-6.2-sol",
        "gpt-6.1-sol",
        "gpt-6-luna",
        "gpt-5.6-terra",
        "gpt-5.5",
        "gpt-5.4-mini",
        "gpt-5",
    ] {
        assert!(
            price_call(ProviderTag::OpenAiResponses, model, plain(100, 100)).priced,
            "{model}"
        );
    }
    let prompt_cost = |model| price_call(ProviderTag::OpenAiResponses, model, plain(100_000, 0)).cost_micros;
    assert_eq!(prompt_cost("gpt-6.1-terra"), 100_000, "not the gpt-6 rows ahead of it");
    assert_eq!(prompt_cost("gpt-5.4-mini-2026-03-17"), 75_000, "not gpt-5.4");
    assert_eq!(prompt_cost("gpt-5-mini"), 25_000, "not gpt-5");
}

/// #801: an OpenRouter call to Claude names the maker in its id and writes the version with
/// dots, and OpenRouter passes the maker's price through, so it prices off Anthropic's row.
#[test]
fn openrouter_ids_price_off_their_makers_table() {
    let usage = AgentUsage {
        prompt_tokens: 1_000_000,
        cache_read_tokens: 1_000_000,
        ..AgentUsage::default()
    };
    let claude = price_call(ProviderTag::OpenAi, "anthropic/claude-sonnet-5.5", usage);
    assert_eq!(claude.cost_micros, 100_000, "Sonnet 5.5's 0.05x cache read");
    assert!(price_call(ProviderTag::OpenAi, "openai/gpt-6.1-sol", plain(100, 100)).priced);
    assert!(price_call(ProviderTag::OpenAi, "google/gemini-2.5-flash", plain(100, 100)).priced);
    // An alias names no version, and an open-weight id is no maker's table.
    assert!(!price_call(ProviderTag::OpenAi, "~anthropic/claude-sonnet-latest", plain(100, 100)).priced);
    assert!(!price_call(ProviderTag::OpenAi, "openai/gpt-oss-120b", plain(100, 100)).priced);
}

/// A release the table doesn't know yet is unpriced, never its predecessor's price: Opus 5.6 once
/// read as `claude-opus-5` and showed a third too much.
#[test]
fn an_unlisted_generation_or_variant_is_unpriced() {
    for (provider, model) in [
        (ProviderTag::Anthropic, "claude-opus-5-9"),
        (ProviderTag::Anthropic, "claude-opus-6"),
        (ProviderTag::Anthropic, "claude-sonnet-5-10"),
        (ProviderTag::OpenAiResponses, "gpt-6.9-sol"),
        (ProviderTag::OpenAiResponses, "gpt-6-sol-mini"),
        (ProviderTag::Gemini, "gemini-3.8-flash-lite"),
        (ProviderTag::OpenAi, "anthropic/claude-opus-5.9"),
    ] {
        assert!(!price_call(provider, model, plain(100, 100)).priced, "{model}");
    }
}

#[test]
fn a_snapshot_or_a_latest_alias_is_its_model() {
    for (id, model) in [
        ("claude-opus-4-5", "claude-opus-4-5-20251101"),
        ("gpt-5.4-mini", "gpt-5.4-mini-2026-03-17"),
        ("gemini-2.0-flash", "gemini-2.0-flash-001"),
        ("claude-3-5-haiku", "claude-3-5-haiku-latest"),
        ("claude-opus-4", "claude-opus-4-20250514"),
    ] {
        assert!(names_model(id, model), "{model}");
    }
    assert!(!names_model("claude-opus-4", "claude-opus-4-8"));
    assert!(!names_model("gpt-6", "gpt-6.1"));
    assert!(!names_model("gpt-6", "gpt-6-"));
}

/// Some models bill the whole request at higher rates once its prompt passes a size, the cached
/// share counting toward it.
#[test]
fn a_long_prompt_pays_its_own_rates_past_the_threshold() {
    let cost = |provider, model, prompt_tokens, cache_read_tokens| {
        let usage = AgentUsage {
            prompt_tokens,
            completion_tokens: 10_000,
            cache_read_tokens,
            ..AgentUsage::default()
        };
        price_call(provider, model, usage).cost_micros
    };
    let haiku = |prompt, read| cost(ProviderTag::Anthropic, "claude-haiku-5-5", prompt, read);
    assert_eq!(haiku(100_000, 0), 10_000 + 5_000, "$0.10 and $0.50 up to 100K");
    assert_eq!(haiku(200_000, 0), 100_000 + 25_000, "$0.50 and $2.50 past it");
    assert_eq!(
        haiku(200_000, 200_000),
        10_000 + 25_000,
        "a cache hit still counts, at $0.05"
    );
    let sol = |prompt| cost(ProviderTag::OpenAiResponses, "gpt-6.2-sol", prompt, 0);
    assert_eq!(sol(272_000), 544_000 + 100_000);
    assert_eq!(sol(300_000), 1_200_000 + 150_000);
    let pro = |prompt| cost(ProviderTag::Gemini, "gemini-3.1-pro-preview", prompt, 0);
    assert_eq!(pro(200_000), 400_000 + 120_000);
    assert_eq!(pro(300_000), 1_200_000 + 180_000);
    // Opus has one price for its whole window.
    assert_eq!(
        cost(ProviderTag::Anthropic, "claude-opus-5-6", 900_000, 0),
        3_600_000 + 200_000
    );
}

/// Ask Cmdr's default Gemini model, and the current generation.
#[test]
fn current_gemini_models_are_priced() {
    for model in [
        "gemini-3.8-flash",
        "gemini-4-carbon",
        "gemini-4-neon",
        "gemini-4-hydrogen",
        "gemini-helium",
    ] {
        assert!(
            price_call(ProviderTag::Gemini, model, plain(100, 100)).priced,
            "{model}"
        );
    }
}

/// A model the table doesn't know counts at its family's dearest current price, for the spend pause
/// only. Opus 4 and 4.1 are left out: retired, at three times what any Opus costs now.
#[test]
fn an_unpriced_model_is_assumed_to_cost_what_its_dearest_relative_does() {
    let usage = plain(100_000, 10_000);
    for (provider, model, stands_in) in [
        (ProviderTag::Anthropic, "claude-opus-5-9", "claude-opus-5"),
        (ProviderTag::Anthropic, "claude-sonnet-6", "claude-sonnet-4-6"),
        (ProviderTag::Anthropic, "claude-haiku-6", "claude-haiku-4-5"),
        (ProviderTag::Anthropic, "claude-fable-6", "claude-fable-5"),
        // A family nobody has heard of yet.
        (ProviderTag::Anthropic, "claude-saga-1", "claude-fable-5"),
        (ProviderTag::OpenAi, "gpt-6.9-sol", "gpt-5.6-sol"),
        (ProviderTag::OpenAi, "gpt-7-astra", "gpt-6-astra"),
        (ProviderTag::OpenAi, "gpt-7-terra", "gpt-5.6-terra"),
        (ProviderTag::OpenAi, "gpt-7-luna", "gpt-5.6-luna"),
        (ProviderTag::OpenAi, "gpt-7-pro", "gpt-5.5-pro"),
        (ProviderTag::OpenAi, "gpt-7", "gpt-6-astra"),
        (ProviderTag::OpenAiResponses, "gpt-7-sol", "gpt-5.6-sol"),
        (ProviderTag::Gemini, "gemini-5-pro", "gemini-3.1-pro-preview"),
        (ProviderTag::Gemini, "gemini-5-flash", "gemini-3.8-flash"),
        (ProviderTag::Gemini, "gemini-5-flash-lite", "gemini-3.5-flash-lite"),
        (ProviderTag::Gemini, "gemini-5-xenon", "gemini-4-carbon"),
        // OpenRouter names the maker, and its `-latest` alias names no version.
        (ProviderTag::OpenAi, "anthropic/claude-opus-5.9", "claude-opus-5"),
        (
            ProviderTag::OpenAi,
            "~anthropic/claude-sonnet-latest",
            "claude-sonnet-4-6",
        ),
    ] {
        assert!(
            !price_call(provider, model, usage).priced,
            "{model} should have no price"
        );
        let table = [
            ProviderTag::Anthropic,
            ProviderTag::OpenAiResponses,
            ProviderTag::Gemini,
        ];
        let expected = table
            .into_iter()
            .map(|provider| price_call(provider, stands_in, usage))
            .find(|cost| cost.priced)
            .unwrap_or_else(|| panic!("{stands_in} has a row"));
        assert_eq!(
            assumed_cost(provider, model, usage),
            Some(expected.cost_micros),
            "{model}"
        );
    }
}

/// Where nothing says who makes the model or who bills for it, there's nothing to assume. An
/// open-weight model costs what its host asks, a fraction of its maker's flagship.
#[test]
fn nothing_is_assumed_for_a_priced_local_or_unplaceable_model() {
    let usage = plain(100_000, 10_000);
    for (provider, model) in [
        (ProviderTag::Anthropic, "claude-opus-5-6"),
        (ProviderTag::Local, "claude-opus-9"),
        (ProviderTag::OpenAi, "my-gateway-model"),
        (ProviderTag::OpenAi, "deepseek-chat"),
        (ProviderTag::OpenAi, "openai/gpt-oss-120b"),
        (ProviderTag::OpenAi, "gpt-oss-20b"),
        (ProviderTag::OpenAi, "google/gemma-4-31b-it"),
        (ProviderTag::OpenAi, "meta-llama/llama-4-maverick"),
        (ProviderTag::OpenAi, "google/gemini-5-flash:free"),
    ] {
        assert_eq!(assumed_cost(provider, model, usage), None, "{model}");
    }
}
