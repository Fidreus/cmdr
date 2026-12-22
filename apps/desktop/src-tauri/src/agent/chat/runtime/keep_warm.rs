//! Keeping the provider's prompt cache alive while a turn waits at the spend pause.
//!
//! A cache outlives its last read by minutes (five on Claude), and people take longer than that to
//! answer. Regression anchor: a 28-minute pause made the next call rewrite all 287,000 tokens,
//! about $1.23 nobody asked for. So while the question is up, the last call's exact prompt goes
//! out again shortly before its cache expires, asking for no output, which costs one cache read.
//!
//! Only where the provider documents it ([`crate::agent::llm::cache_refresh`]), and only while it
//! pays: [`keep_warm`] ends on the first refresh that isn't a clean read, on a deadline that
//! already passed, after [`MAX_WAIT`], or once the refreshes cost half a rewrite. Ending costs the
//! user nothing beyond what a pause always did, so every ending is a log line, never an error.
//!
//! [`answer_while_warm`] races it against the user's answer: Keep going and Stop drop it on the
//! spot, a refresh in flight included.

use std::time::Duration;

use super::LOG_TARGET;
use super::cost::meter_cost;
use super::events::{AgentChatEvent, ChatEventSink, emit};
use super::types::{TurnParams, TurnTally};
use crate::agent::chat::context::AssembledPrompt;
use crate::agent::chat::spend_pause::{PauseOutcome, WallClock};
use crate::agent::llm::AgentLlm;
use crate::agent::llm::types::AgentUsage;
use crate::agent::pricing;

/// How long before expiry a refresh goes out: room for a slow connection to deliver it.
const REFRESH_AHEAD: Duration = Duration::from_secs(45);

/// Closer to expiry than this, a refresh might arrive after it and pay for a full write, so it
/// counts as missed.
const TOO_LATE: Duration = Duration::from_secs(10);

/// How often the wait looks at the clock. Timers stand still while the Mac sleeps, so one long
/// sleep would fire minutes late after a wake; short ones notice in time.
const CHECK_EVERY: Duration = Duration::from_secs(15);

/// The longest a pause is kept warm.
const MAX_WAIT: Duration = Duration::from_secs(60 * 60);

/// How long one refresh may take before it counts as failed.
const REFRESH_TIMEOUT: Duration = Duration::from_secs(60);

/// The turn's last completed call: what a refresh sends again.
pub(super) struct SentCall {
    pub(super) prompt: AssembledPrompt,
    /// When it was sent, on the turn's [`WallClock`]. The cache's lifetime counts from here.
    pub(super) sent_at: Duration,
    pub(super) usage: AgentUsage,
}

/// Why the warming ended before the user answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WarmEnd {
    /// The provider documents no way to refresh this cache.
    Undocumented,
    /// The last call neither read nor wrote a cache, so there's nothing to keep.
    NothingCached,
    /// No price for the model, so nothing says when the refreshes stop paying.
    Unpriced,
    /// The cache expired before the refresh could go out (the Mac slept, a tool ran long).
    Missed,
    WaitedLongEnough,
    /// The refreshes cost half of what they're saving.
    SpentHalf,
    /// The refresh failed or took too long.
    Failed,
    /// The refresh wrote to the cache, so the entry was gone or the prefix didn't match.
    NotARead,
}

/// Wait for `answer` while keeping `last_call`'s cache alive. The answer always wins at once.
#[allow(
    clippy::too_many_arguments,
    reason = "the answer, the seam, the store, the params, the sink, the clock, and the tally are each their own concern"
)]
pub(super) async fn answer_while_warm(
    answer: impl Future<Output = PauseOutcome>,
    last_call: Option<&SentCall>,
    llm: &dyn AgentLlm,
    conn: &rusqlite::Connection,
    params: &TurnParams<'_>,
    sink: &ChatEventSink,
    clock: &WallClock,
    tally: &mut TurnTally,
) -> PauseOutcome {
    let warming = async {
        if let Some(call) = last_call {
            let end = keep_warm(call, llm, conn, params, sink, clock, tally).await;
            log::info!(target: LOG_TARGET, "not keeping the paused turn's prompt cache warm any longer: {end:?}");
        }
        std::future::pending::<PauseOutcome>().await
    };
    tokio::select! {
        biased;
        outcome = answer => outcome,
        outcome = warming => outcome,
    }
}

async fn keep_warm(
    call: &SentCall,
    llm: &dyn AgentLlm,
    conn: &rusqlite::Connection,
    params: &TurnParams<'_>,
    sink: &ChatEventSink,
    clock: &WallClock,
    tally: &mut TurnTally,
) -> WarmEnd {
    let Some(refresh) = llm.cache_refresh().await else {
        return WarmEnd::Undocumented;
    };
    if call.usage.cache_read_tokens == 0 && call.usage.cache_write_tokens == 0 {
        return WarmEnd::NothingCached;
    }
    let Some(rewrite_micros) = pricing::rewrite_cost(params.provider, &params.model, call.usage.prompt_tokens) else {
        return WarmEnd::Unpriced;
    };
    log::debug!(
        target: LOG_TARGET,
        "keeping the paused turn's prompt cache warm: it lives {} s ({}, read {}), and a rewrite would cost {rewrite_micros} micro-USD",
        refresh.lifetime.as_secs(),
        refresh.source, // allowed-log-private: a docs URL from our own table
        refresh.verified
    );

    let paused_at = clock();
    let mut last_read = call.sent_at;
    let mut spent_micros: i64 = 0;
    loop {
        if spent_micros.saturating_mul(2) >= rewrite_micros {
            return WarmEnd::SpentHalf;
        }
        let expires = last_read + refresh.lifetime;
        let due = expires.saturating_sub(REFRESH_AHEAD);
        if due.saturating_sub(paused_at) >= MAX_WAIT {
            return WarmEnd::WaitedLongEnough;
        }
        while let Some(left) = due.checked_sub(clock()).filter(|left| !left.is_zero()) {
            tokio::time::sleep(left.min(CHECK_EVERY)).await;
        }
        let now = clock();
        if now + TOO_LATE > expires {
            return WarmEnd::Missed;
        }

        last_read = now;
        let prompt = &call.prompt;
        let request = llm.refresh_cache(
            &prompt.system,
            &prompt.tools,
            &prompt.messages,
            params.call,
            refresh.ask,
        );
        let usage = match tokio::time::timeout(REFRESH_TIMEOUT, request).await {
            Ok(Ok(usage)) => usage,
            Ok(Err(error)) => {
                log::info!(target: LOG_TARGET, "refreshing the prompt cache didn't work: {error}");
                return WarmEnd::Failed;
            }
            Err(_) => return WarmEnd::Failed,
        };
        let cost_micros = meter_cost(conn, params, usage);
        tally.add_call(usage, cost_micros);
        spent_micros = spent_micros.saturating_add(cost_micros);
        emit(sink, AgentChatEvent::CostMetered);
        if usage.cache_read_tokens == 0 || usage.cache_write_tokens > 0 {
            return WarmEnd::NotARead;
        }
    }
}
