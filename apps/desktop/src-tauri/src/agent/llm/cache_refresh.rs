//! Which prompt caches can be kept alive while a turn waits: how long a cache lives, and how to
//! refresh it without paying for output. Used by the spend pause (`chat/runtime/keep_warm.rs`).
//!
//! **An entry exists only where the provider DOCUMENTS both.** Everything else is `None`, which
//! means no warming at all, because a wrong guess costs the user money: a refresh that comes too
//! late pays for a full cache write. So OpenAI before GPT-5.6 ("typically" 5 to 10 minutes),
//! Gemini, OpenRouter, a custom endpoint, and local models have no entry, and ❌ no entry may
//! rest on a measured or guessed lifetime. Why each is in or out: `DETAILS.md` § Keeping a cache
//! alive.

use std::time::Duration;

use url::Url;

use super::types::ProviderTag;
use crate::agent::pricing::names_model;

/// How to keep one model's prompt cache alive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CacheRefresh {
    /// How long an entry lives, counted from the START of the request that wrote or last read it.
    pub lifetime: Duration,
    pub ask: RefreshAsk,
    /// The provider's page that says so, and when it was last read.
    pub source: &'static str,
    pub verified: &'static str,
}

/// How a request says "read the prompt, answer nothing".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefreshAsk {
    /// Anthropic's `max_tokens: 0`.
    ZeroMaxTokens,
    /// OpenAI's `prompt_cache_options.prewarm: true`, on the Responses API.
    Prewarm,
}

/// One provider's documented cache, on its own endpoint, for the models it names.
struct Documented {
    provider: ProviderTag,
    /// The provider's own API host. Any other host is a gateway or a proxy, whose cache nobody
    /// documented.
    host: &'static str,
    /// Exact ids ([`names_model`]), so a model released later has no entry until someone reads
    /// its page.
    models: &'static [&'static str],
    refresh: CacheRefresh,
}

const DOCUMENTED: &[Documented] = &[
    Documented {
        provider: ProviderTag::Anthropic,
        host: "api.anthropic.com",
        // The page's supported models, less Haiku 4.5: with an effort picked, genai turns its thinking
        // on with `type: "enabled"`, one of the settings a `max_tokens: 0` request is refused for.
        models: &[
            "claude-fable-5-2",
            "claude-mythos-5-2",
            "claude-fable-5-1",
            "claude-mythos-5-1",
            "claude-fable-5",
            "claude-mythos-5",
            "claude-opus-5-6",
            "claude-opus-5-5",
            "claude-opus-5",
            "claude-opus-4-8",
            "claude-opus-4-7",
            "claude-opus-4-6",
            "claude-opus-4-5",
            "claude-sonnet-5-6",
            "claude-sonnet-5-5",
            "claude-sonnet-5",
            "claude-sonnet-4-6",
            "claude-haiku-5-5",
        ],
        refresh: CacheRefresh {
            lifetime: Duration::from_secs(5 * 60),
            ask: RefreshAsk::ZeroMaxTokens,
            source: "platform.claude.com/docs/en/build-with-claude/prompt-caching",
            verified: "2026-12-22",
        },
    },
    Documented {
        provider: ProviderTag::OpenAiResponses,
        host: "api.openai.com",
        // "GPT-5.6 and later", by name.
        models: &[
            "gpt-6.3-astra",
            "gpt-6.2-astra",
            "gpt-6.2-sol",
            "gpt-6.1-sol",
            "gpt-6.1-terra",
            "gpt-6-astra",
            "gpt-6-sol",
            "gpt-6-luna",
            "gpt-5.6-sol",
            "gpt-5.6-terra",
            "gpt-5.6-luna",
        ],
        refresh: CacheRefresh {
            lifetime: Duration::from_secs(30 * 60),
            ask: RefreshAsk::Prewarm,
            source: "developers.openai.com/api/docs/guides/prompt-caching",
            verified: "2026-12-22",
        },
    },
];

/// How to keep `model`'s cache alive at `endpoint`, or `None` when its provider doesn't document
/// how. `endpoint` is where the requests go, `None` for the on-device server.
pub fn documented_refresh(provider: ProviderTag, model: &str, endpoint: Option<&Url>) -> Option<CacheRefresh> {
    let endpoint = endpoint?;
    DOCUMENTED
        .iter()
        .find(|entry| {
            entry.provider == provider
                && endpoint.scheme() == "https"
                && endpoint.host_str() == Some(entry.host)
                && endpoint.port_or_known_default() == Some(443)
                && entry.models.iter().any(|id| names_model(id, model))
        })
        .map(|entry| entry.refresh)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(provider: ProviderTag, model: &str, endpoint: &str) -> Option<CacheRefresh> {
        let endpoint = Url::parse(endpoint).expect("a URL");
        documented_refresh(provider, model, Some(&endpoint))
    }

    const ANTHROPIC: &str = "https://api.anthropic.com/v1/";

    #[test]
    fn claude_on_anthropics_own_endpoint_lives_five_minutes() {
        for model in [
            "claude-opus-5-6",
            "claude-sonnet-5-6",
            "claude-haiku-5-5",
            "claude-opus-4-5-20251101",
        ] {
            let refresh = at(ProviderTag::Anthropic, model, ANTHROPIC).unwrap_or_else(|| panic!("{model}"));
            assert_eq!(refresh.lifetime, Duration::from_secs(300), "{model}");
            assert_eq!(refresh.ask, RefreshAsk::ZeroMaxTokens, "{model}");
        }
    }

    #[test]
    fn gpt_5_6_and_later_on_openais_own_endpoint_live_thirty_minutes() {
        let openai = "https://api.openai.com/v1/";
        for model in ["gpt-6.3-astra", "gpt-6.2-sol", "gpt-6-luna", "gpt-5.6-terra"] {
            let refresh = at(ProviderTag::OpenAiResponses, model, openai).unwrap_or_else(|| panic!("{model}"));
            assert_eq!(refresh.lifetime, Duration::from_secs(1_800), "{model}");
            assert_eq!(refresh.ask, RefreshAsk::Prewarm, "{model}");
        }
        // The chat-completions protocol has no prewarm, and Azure is another host.
        assert_eq!(at(ProviderTag::OpenAi, "gpt-6.2-sol", openai), None);
        let azure = "https://example.openai.azure.com/openai/v1/";
        assert_eq!(at(ProviderTag::OpenAiResponses, "gpt-6.2-sol", azure), None);
    }

    /// A gateway speaking Anthropic's protocol keeps whatever cache it likes.
    #[test]
    fn claude_anywhere_else_is_never_warmed() {
        for endpoint in [
            "https://gateway.example.com/v1/",
            "https://api.anthropic.com.example.com/v1/",
            "https://api.anthropic.com:8443/v1/",
            "http://api.anthropic.com/v1/",
            "http://127.0.0.1:18080/v1/",
        ] {
            assert_eq!(
                at(ProviderTag::Anthropic, "claude-opus-5-6", endpoint),
                None,
                "{endpoint}"
            );
        }
        assert_eq!(
            at(
                ProviderTag::OpenAi,
                "anthropic/claude-opus-5.6",
                "https://openrouter.ai/api/v1/"
            ),
            None
        );
    }

    #[test]
    fn a_model_the_page_does_not_cover_is_never_warmed() {
        for model in ["claude-opus-5-9", "claude-haiku-4-5", "claude-3-5-haiku-latest"] {
            assert_eq!(at(ProviderTag::Anthropic, model, ANTHROPIC), None, "{model}");
        }
    }

    #[test]
    fn providers_that_document_no_refresh_are_never_warmed() {
        let openai = "https://api.openai.com/v1/";
        assert_eq!(at(ProviderTag::OpenAiResponses, "gpt-5.5", openai), None);
        assert_eq!(at(ProviderTag::OpenAi, "gpt-4.1-mini", openai), None);
        assert_eq!(
            at(
                ProviderTag::Gemini,
                "gemini-3.8-flash",
                "https://generativelanguage.googleapis.com/v1beta/"
            ),
            None
        );
        assert_eq!(documented_refresh(ProviderTag::Local, "any", None), None);
    }
}
