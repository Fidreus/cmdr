//! The HTTP transport every AI client sends through: Cmdr's client builder plus `genai`'s
//! defaults, a remote backend's custom headers, and the redirect guard (the managed policy, and
//! the same-origin rule while custom headers are set). `connection_check` builds its probe client
//! on the same redirect guard.

use crate::ai::custom_headers::CloudCredentials;
use crate::managed_policy::AiDestination;

/// How many redirects a remote request follows, matching reqwest's default policy.
const MAX_REDIRECTS: usize = 10;

/// The HTTP client remote backends send through: `genai`'s defaults, plus a redirect policy that
/// stops at any hop the managed policy refuses (and, while custom headers are set, any hop off the
/// endpoint's origin). Without it, a 3xx from an allowed host would carry the request (and its
/// key) to any host.
///
/// The custom headers ride as the client's DEFAULT headers, so every request it makes carries them
/// (chat, streaming or not, for every adapter), and a provider adapter's own auth header still
/// wins: reqwest fills a default only when the request didn't set that name. `ChatOptions` extra
/// headers would override instead, and Cmdr builds `ChatOptions` in four places, easy to miss one.
pub(super) fn policy_guarded_http_client(credentials: &CloudCredentials) -> reqwest::Client {
    let builder = cmdr_http::client_builder().redirect(policy_guarded_redirects(credentials));
    let mut web_config = genai::WebConfig::default();
    if !credentials.headers().is_empty() {
        web_config = web_config.with_default_headers(credentials.headers().header_map().clone());
    }
    web_config.apply_to_builder(builder).build().expect(
        "a reqwest client fails to build only when its TLS backend can't start, which genai treats as fatal too",
    )
}

/// A gateway with a non-Bearer scheme and no API key: genai's OpenAI adapters send
/// `Authorization: Bearer ` even for an empty key, which would beat the custom `Authorization`
/// default header. A client-level extra header overrides the adapter's (genai merges it over the
/// adapter's headers by the exact name `Authorization`, which every adapter that sends one uses).
/// `None` when there's a key (it wins, `CloudCredentials::new`) or no custom `Authorization`.
pub(super) fn keyless_authorization_override(credentials: &CloudCredentials) -> Option<(String, String)> {
    if !credentials.api_key().is_empty() {
        return None;
    }
    let value = credentials.headers().authorization()?.to_str().ok()?;
    Some((String::from("Authorization"), value.to_string()))
}

/// The HTTP client for the on-device llama-server: `genai`'s defaults on Cmdr's client builder.
/// ❗ Without it `genai` builds its own reqwest client, which would send `127.0.0.1` through a
/// system proxy that can't reach it (`crates/cmdr-http/DETAILS.md`).
pub(super) fn local_http_client() -> reqwest::Client {
    genai::WebConfig::default()
        .apply_to_builder(cmdr_http::client_builder())
        .build()
        .expect(
            "a reqwest client fails to build only when its TLS backend can't start, which genai treats as fatal too",
        )
}

/// The redirect policy every HTTP client that talks to an AI endpoint uses (the LLM client above
/// and the connection probe): it follows a hop only when the managed policy allows its host, and,
/// while `credentials` carry custom headers, only when it stays on the endpoint's origin.
pub(in crate::ai) fn policy_guarded_redirects(credentials: &CloudCredentials) -> reqwest::redirect::Policy {
    let same_origin_only = !credentials.allows_cross_origin_redirects();
    reqwest::redirect::Policy::custom(move |attempt| follow_allowed_hop(attempt, same_origin_only))
}

/// One redirect hop: followed only when the policy allows its destination. Synchronous, so it
/// reads the cached policy, which the request's own egress check refreshed moments before.
///
/// `same_origin_only`: reqwest strips only `Authorization`, `Cookie`, `Proxy-Authorization`, and
/// `WWW-Authenticate` on a cross-host hop, so a custom secret header (`Ocp-Apim-Subscription-Key`)
/// would ride a 3xx to another host. With custom headers set, a hop must keep the scheme, host,
/// and port the request started on.
fn follow_allowed_hop(attempt: reqwest::redirect::Attempt, same_origin_only: bool) -> reqwest::redirect::Action {
    if attempt.previous().len() >= MAX_REDIRECTS {
        return attempt.error("too many redirects");
    }
    if same_origin_only && !stays_on_origin(&attempt) {
        log::info!("AI request: not following a redirect to another host while custom headers are set");
        return attempt.stop();
    }
    let destination = AiDestination::Remote(attempt.url().clone());
    match crate::managed_policy::current().ai_destination(&destination) {
        Ok(()) => attempt.follow(),
        Err(refusal) => {
            log::info!("AI request: not following a redirect the organization's policy refuses ({refusal:?})");
            attempt.stop()
        }
    }
}

/// Whether this hop keeps the origin (scheme, host, port) of the request's first URL.
fn stays_on_origin(attempt: &reqwest::redirect::Attempt) -> bool {
    attempt
        .previous()
        .first()
        .is_some_and(|start| start.origin() == attempt.url().origin())
}
