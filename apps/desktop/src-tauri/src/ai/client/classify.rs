//! Turns a failed provider call into a typed [`AiError`]: by HTTP status, plus the response's
//! request-limit headers for a 429 and `Retry-After` for a 503, never by the provider's wording. Pure functions,
//! apart from the one warn that logs what answered when it isn't an AI API; `client_unit_test.rs` pins them without
//! a network.

use std::fmt::Display;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::Value;

use super::AiError;
use crate::ai::custom_headers::CloudCredentials;

/// Classifies a provider HTTP error status into the right [`AiError`] so the frontend can
/// show a specific toast (key rejected vs. out of quota vs. generic server error). Branches
/// on the numeric status, never the message body. 429 covers both rate-limiting and
/// OpenAI's `insufficient_quota`; 413 is a request past what the provider (or the account's
/// plan) takes in one go; 401/403 is a rejected key; 404 is a model id the provider
/// doesn't serve (a typo, or one it decommissioned) or a base URL with the wrong path; 503 (and
/// Anthropic's 529) is a provider overloaded right now, the one server-side status worth a retry.
/// Every other 4xx but 408 is the provider rejecting this request, which it will do again.
pub(super) fn ai_error_for_status(status: u16, detail: String) -> AiError {
    match status {
        401 | 403 => AiError::AuthFailed(detail),
        404 => AiError::NotFound(detail),
        413 => AiError::RequestTooLarge(detail),
        429 => AiError::RateLimited(detail),
        503 | 529 => AiError::Overloaded {
            detail,
            retry_after: None,
        },
        408 => AiError::ServerError(detail),
        400..=499 => AiError::BadRequest(detail),
        _ => AiError::ServerError(detail),
    }
}

/// [`ai_error_for_status`], plus what only the headers can tell: a 429 whose response says the
/// account may send NO requests to this model ([`plan_allows_no_requests`]), which is a plan
/// without the model rather than a busy provider or a spent quota, and an overloaded provider's
/// `Retry-After`.
fn ai_error_for_response(status: u16, headers: &reqwest::header::HeaderMap, detail: String) -> AiError {
    if status == 429 && plan_allows_no_requests(headers) {
        return AiError::ModelNotInPlan(detail);
    }
    match ai_error_for_status(status, detail) {
        AiError::Overloaded { detail, .. } => AiError::Overloaded {
            detail,
            retry_after: headers
                .get(reqwest::header::RETRY_AFTER)
                .and_then(|value| value.to_str().ok())
                .and_then(|value| parse_retry_after(value, SystemTime::now())),
        },
        other => other,
    }
}

/// A provider's failed response as an [`AiError`]: [`ai_error_for_response`] on its status and
/// headers, except a 404 or 405 whose body isn't JSON. That's no AI API at this address at all
/// (a website's "Not Found" page, a proxy's notice), so it says so instead of passing the page
/// off as a missing model (`ERR-V6AR3`). A JSON 404 stays [`AiError::NotFound`]: an API
/// answered, about the model.
pub(super) fn ai_error_for_failed_response(
    status: reqwest::StatusCode,
    headers: &reqwest::header::HeaderMap,
    body: &str,
) -> AiError {
    if matches!(status.as_u16(), 404 | 405) {
        let content_type = headers
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default();
        if let Some(not_an_api) = not_an_ai_api(status, content_type, body) {
            return not_an_api;
        }
    }
    ai_error_for_response(status.as_u16(), headers, provider_error_detail(status, body))
}

/// A successful answer to a streaming request that isn't server-sent events (`genai`'s
/// `StreamResponseNotSse`). A web page or plain text means no AI API at this address (a gateway's
/// sign-in page after a redirect). A JSON body is an API that ignored `stream: true`, so its body
/// reaches the rail as the detail, the same as a JSON error body does.
fn ai_error_for_not_sse(status: reqwest::StatusCode, content_type: &str, body: &str) -> AiError {
    not_an_ai_api(status, content_type, body)
        .unwrap_or_else(|| ai_error_for_status(status.as_u16(), provider_error_detail(status, body)))
}

/// [`AiError::NotAnAiApi`] when `body` isn't JSON, logging what answered. `None` for a JSON body:
/// an API answered.
fn not_an_ai_api(status: reqwest::StatusCode, content_type: &str, body: &str) -> Option<AiError> {
    let answer = crate::ai::endpoint_answer::non_json_answer(content_type, body)?;
    let summary = crate::ai::endpoint_answer::summary(status.as_u16(), content_type);
    log::warn!(
        "the AI endpoint doesn't answer like an AI API ({answer:?}, {summary}), detail={:?}",
        cmdr_fs::log_detail::LogDetail(&crate::ai::connection_check::scrub_bearer_tokens(body))
    );
    Some(AiError::NotAnAiApi(summary))
}

/// A `Retry-After` value as a wait from `now`: whole seconds, or an HTTP date (RFC 9110 §10.2.3;
/// a date already past is no wait at all). `None` for anything else.
pub(super) fn parse_retry_after(value: &str, now: SystemTime) -> Option<Duration> {
    let value = value.trim();
    if let Ok(secs) = value.parse::<u64>() {
        return Some(Duration::from_secs(secs));
    }
    let at = jiff::fmt::rfc2822::DateTimeParser::new().parse_timestamp(value).ok()?;
    let at = UNIX_EPOCH + Duration::from_secs(u64::try_from(at.as_second()).ok()?);
    Some(at.duration_since(now).unwrap_or(Duration::ZERO))
}

/// Request-limit headers that state the account's per-window CAP (not what's left of it).
/// Mistral sends `x-ratelimit-limit-req-minute`; OpenAI, Groq, and most OpenAI-compatible
/// hosts send `x-ratelimit-limit-requests`.
const REQUEST_LIMIT_HEADERS: [&str; 2] = ["x-ratelimit-limit-req-minute", "x-ratelimit-limit-requests"];

/// Whether a failed response says the account's request limit for this model is zero. A free
/// Mistral workspace answers `mistral-small-latest` (and `mistral-medium-*`, `magistral-small-*`,
/// `devstral-small-*`) with a 429 carrying `x-ratelimit-limit-req-minute: 0` (verified by `curl`
/// on a free key, 2026-11-03). A zero `remaining` count is a used-up limit, so it's not read.
fn plan_allows_no_requests(headers: &reqwest::header::HeaderMap) -> bool {
    REQUEST_LIMIT_HEADERS.iter().any(|name| {
        headers
            .get(*name)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.trim().parse::<u64>().ok())
            == Some(0)
    })
}

/// Builds the display detail for a failed provider response: `HTTP <status>: <message>`.
/// The message is the JSON body's `error.message` when present (OpenAI, OpenRouter,
/// Anthropic, and Gemini all put the human sentence there), else the raw body, capped so
/// an HTML error page (a proxy, Cloudflare) can't flood the UI or the logs. Display only,
/// never control flow: classification stays on the numeric status (`ai_error_for_status`).
pub(super) fn provider_error_detail(status: impl Display, body: &str) -> String {
    format!("HTTP {status}: {}", provider_error_message(body))
}

/// The human sentence in a failed provider response: the JSON body's `error.message`, else the
/// raw body, capped at 400 chars. Shared with the key check, which shows it as a detail line.
pub(in crate::ai) fn provider_error_message(body: &str) -> String {
    const MAX_CHARS: usize = 400;
    let message = serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|value| Some(value.get("error")?.get("message")?.as_str()?.to_string()))
        .unwrap_or_else(|| body.to_string());
    let message = message.trim();
    if message.chars().count() > MAX_CHARS {
        let capped: String = message.chars().take(MAX_CHARS).collect();
        format!("{capped}…")
    } else {
        message.to_string()
    }
}

/// Maps `genai`'s rich error tree to our flat [`AiError`]. Pattern-matches on the
/// known transport variants instead of grepping the `Display` output. Shared with
/// the agent LLM (`crate::agent::llm`), which maps `AiError` on to its own typed
/// error, so the status-based classification lives in one place.
///
/// `secrets` is the backend's key and custom headers: they're scrubbed out of a provider's body
/// before it's logged or classified, and out of the result, because a gateway may echo the
/// request's headers back (`AiError::scrubbed`).
pub(crate) fn map_genai_error(e: genai::Error, secrets: &CloudCredentials) -> AiError {
    map_unscrubbed(e, secrets).scrubbed(secrets)
}

fn map_unscrubbed(e: genai::Error, secrets: &CloudCredentials) -> AiError {
    use genai::Error as G;
    use genai::webc::Error as W;

    // A failure on the STREAMING path arrives differently: `genai` wraps the response error in
    // `WebStream { error: BoxError }`, where the box holds a `genai::Error::HttpError` carrying
    // the status. Without this arm every streaming failure fell through to the catch-all below,
    // so a rejected key or an exhausted quota reached the UI as a generic server error — on the
    // path the agent and folder suggestions actually use.
    // The same box holds `StreamResponseNotSse` when a 2xx answer isn't a stream at all.
    if let G::WebStream { error, .. } = &e {
        match error.downcast_ref::<G>() {
            Some(G::HttpError {
                status, body, headers, ..
            }) => return ai_error_for_failed_response(*status, headers, &secrets.scrub(body)),
            Some(G::StreamResponseNotSse {
                status,
                content_type,
                body,
            }) => return ai_error_for_not_sse(*status, content_type, &secrets.scrub(body)),
            _ => {}
        }
    }
    if let G::StreamResponseNotSse {
        status,
        content_type,
        body,
    } = &e
    {
        return ai_error_for_not_sse(*status, content_type, &secrets.scrub(body));
    }

    let webc = match &e {
        G::WebAdapterCall { webc_error, .. } | G::WebModelCall { webc_error, .. } => Some(webc_error),
        _ => None,
    };

    if let Some(webc) = webc {
        match webc {
            W::Reqwest(req) if req.is_timeout() => return AiError::Timeout,
            W::Reqwest(req) if req.is_connect() => return AiError::Unavailable,
            W::Reqwest(req) => return AiError::ServerError(format!("network error: {req}")),
            W::ResponseFailedStatus { status, body, headers } => {
                return ai_error_for_failed_response(*status, headers, &secrets.scrub(body));
            }
            W::ResponseFailedNotJson { content_type, body } => {
                return AiError::ParseError(format!(
                    "expected JSON response, got content-type {content_type}: {body}"
                ));
            }
            W::ResponseFailedInvalidJson { body, cause } => {
                return AiError::ParseError(format!("invalid JSON ({cause}): {body}"));
            }
            W::JsonValueExt(err) => {
                return AiError::ParseError(format!("JSON shape mismatch: {err}"));
            }
        }
    }

    AiError::ServerError(e.to_string())
}

impl AiError {
    /// This error with every secret in `credentials` taken out of its provider text. A gateway
    /// that echoes the request's headers into an error body would otherwise put a key or a
    /// custom header value on screen, in the log, and in an error report.
    pub(crate) fn scrubbed(self, credentials: &CloudCredentials) -> Self {
        if !credentials.carries_secret() {
            return self;
        }
        let scrub = |text: String| credentials.scrub(&text);
        match self {
            Self::AuthFailed(text) => Self::AuthFailed(scrub(text)),
            Self::RateLimited(text) => Self::RateLimited(scrub(text)),
            Self::ModelNotInPlan(text) => Self::ModelNotInPlan(scrub(text)),
            Self::RequestTooLarge(text) => Self::RequestTooLarge(scrub(text)),
            Self::Overloaded { detail, retry_after } => Self::Overloaded {
                detail: scrub(detail),
                retry_after,
            },
            Self::NotFound(text) => Self::NotFound(scrub(text)),
            Self::NotAnAiApi(text) => Self::NotAnAiApi(scrub(text)),
            Self::BadRequest(text) => Self::BadRequest(scrub(text)),
            Self::ServerError(text) => Self::ServerError(scrub(text)),
            Self::ParseError(text) => Self::ParseError(scrub(text)),
            other @ (Self::Unavailable | Self::Timeout | Self::EmptyResponse | Self::Managed(_)) => other,
        }
    }
}
