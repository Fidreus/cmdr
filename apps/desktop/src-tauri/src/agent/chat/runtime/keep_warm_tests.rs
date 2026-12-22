//! Keeping the prompt cache alive through a spend pause (`keep_warm.rs`): when refreshes go out,
//! what ends them, that an answer never waits for one, and that each is metered.
//!
//! Everything runs in virtual time under `start_paused`. [`SleepyClock`] follows it and adds what
//! the Mac slept, which tokio's own timers don't see.

use std::sync::Arc;

use tokio::sync::watch;
use tokio::time::{Instant, sleep};

use super::test_support::*;
use super::*;
use crate::agent::chat::spend_pause::{PauseSlot, SpendLimit, SpendPause};

const PROMPT_TOKENS: u32 = 600_000;

/// What the call before the pause reported: its whole prompt cached.
const WROTE: AgentUsage = AgentUsage {
    prompt_tokens: PROMPT_TOKENS,
    completion_tokens: 0,
    cache_read_tokens: 0,
    cache_write_tokens: PROMPT_TOKENS,
};

/// What a refresh of that prompt reports while its cache is alive.
const READ: AgentUsage = AgentUsage {
    prompt_tokens: PROMPT_TOKENS,
    completion_tokens: 0,
    cache_read_tokens: PROMPT_TOKENS,
    cache_write_tokens: 0,
};

/// A wall clock on virtual time, plus the time the Mac slept.
struct SleepyClock {
    start: Instant,
    slept: Mutex<Duration>,
}

impl SleepyClock {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            start: Instant::now(),
            slept: Mutex::new(Duration::ZERO),
        })
    }

    /// The Mac sleeps this long: the clock moves, no timer does.
    fn mac_sleeps(&self, how_long: Duration) {
        *self.slept.lock().expect("lock") += how_long;
    }
}

/// One turn that pauses after its first round, on `model`, answered by `user`.
struct Paused {
    llm: ProgrammableLlm,
    slot: Arc<PauseSlot>,
    limit: watch::Sender<SpendLimit>,
    clock: Arc<SleepyClock>,
    cancel: CancellationToken,
    model: &'static str,
    tool_secs: u64,
}

impl Paused {
    fn new(answers: Vec<RefreshAnswer>) -> Self {
        Self {
            llm: Self::script(WROTE).with_cache_refresh(answers),
            slot: Arc::new(PauseSlot::default()),
            // Under what the first round costs, so the turn pauses right after it.
            limit: watch::Sender::new(Some(1_000_000)),
            clock: SleepyClock::new(),
            cancel: CancellationToken::new(),
            model: "claude-sonnet-5",
            tool_secs: 0,
        }
    }

    fn script(usage: AgentUsage) -> ProgrammableLlm {
        ProgrammableLlm::new(vec![
            Program::Tools {
                calls: vec![(ToolId::ListDir, json!({ "path": "/" }))],
                usage,
            },
            Program::Answer {
                chunks: vec!["done".to_string()],
                usage: READ,
            },
        ])
    }

    /// Run the turn while `user` does what the person at the rail does.
    async fn run(&self, user: impl Future<Output = ()>) -> (TurnResult, Vec<AgentChatEvent>, Connection) {
        let conn = migrated_conn();
        let id = conversation(&conn);
        let clock = self.clock.clone();
        let mut params = params(id, Some("clean up everything"));
        params.provider = ProviderTag::Anthropic;
        params.model = self.model.to_string();
        params.spend_pause = Some(SpendPause {
            limit: self.limit.subscribe(),
            slot: self.slot.clone(),
            clock: Arc::new(move || {
                Duration::from_secs(1_000_000) + clock.start.elapsed() + *clock.slept.lock().expect("lock")
            }),
        });
        let (tx, mut rx) = unbounded_channel();
        let dispatcher = SleepingDispatcher { secs: self.tool_secs };
        let turn = run_turn(&self.llm, &dispatcher, &conn, &[], &params, &tx, &self.cancel);
        let (result, ()) = tokio::join!(turn, user);
        (result, drain(&mut rx), conn)
    }

    /// Wait out `secs` at the question, then press Keep going.
    async fn keep_going_after(&self, secs: u64) {
        sleep(Duration::from_secs(secs)).await;
        assert!(self.slot.keep_going(), "the turn is waiting");
    }

    /// How many seconds into the test each refresh went out.
    fn refresh_times(&self) -> Vec<u64> {
        self.llm
            .refreshes_seen()
            .iter()
            .map(|seen| seen.at.duration_since(self.clock.start).as_secs())
            .collect()
    }
}

fn metered_micros(conn: &Connection) -> i64 {
    conn.query_row("SELECT SUM(cost_micros) FROM cost_meter", [], |row| row.get(0))
        .expect("the meter")
}

/// Each refresh goes out 45 s before the five minutes are up, counted from when the last request
/// was SENT, and carries that call's exact prompt and settings.
#[tokio::test(start_paused = true)]
async fn a_paused_turn_refreshes_its_cache_shortly_before_each_expiry() {
    let paused = Paused::new(vec![RefreshAnswer::Usage(READ)]);
    let (result, ..) = paused.run(paused.keep_going_after(800)).await;

    assert!(matches!(result, TurnResult::Answered { .. }), "got {result:?}");
    assert_eq!(paused.refresh_times(), vec![255, 510, 765]);
    let sent = &paused.llm.calls_seen()[0];
    let (system, tools) = &paused.llm.prefixes_seen()[0];
    for seen in paused.llm.refreshes_seen() {
        assert_eq!(&seen.messages, sent);
        assert_eq!(&seen.system, system);
        assert_eq!(&seen.tools, tools);
        assert_eq!(seen.call, crate::agent::llm::CallSettings::default());
    }
}

/// The time a tool ran between the call and the pause counts against the cache too.
#[tokio::test(start_paused = true)]
async fn the_lifetime_counts_from_the_call_not_from_the_pause() {
    let mut paused = Paused::new(vec![RefreshAnswer::Usage(READ)]);
    paused.tool_secs = 200;
    paused.run(paused.keep_going_after(300)).await;
    assert_eq!(paused.refresh_times(), vec![255]);

    // Past the deadline before the question even came up: nothing to keep.
    let mut paused = Paused::new(vec![RefreshAnswer::Usage(READ)]);
    paused.tool_secs = 400;
    paused.run(paused.keep_going_after(1_000)).await;
    assert_eq!(paused.refresh_times(), Vec::<u64>::new());
}

/// The Mac slept through the deadline: refreshing now would pay for the full write, so nothing
/// goes out, then or later.
#[tokio::test(start_paused = true)]
async fn a_deadline_missed_in_sleep_ends_the_refreshing() {
    let paused = Paused::new(vec![RefreshAnswer::Usage(READ)]);
    let user = async {
        sleep(Duration::from_secs(60)).await;
        paused.clock.mac_sleeps(Duration::from_secs(28 * 60));
        paused.keep_going_after(1_200).await;
    };
    let (result, ..) = paused.run(user).await;
    assert!(matches!(result, TurnResult::Answered { .. }), "got {result:?}");
    assert_eq!(paused.refresh_times(), Vec::<u64>::new());
}

/// A nap that ends before the deadline still makes it: the wait looks at the clock every 15 s
/// rather than trusting one long timer.
#[tokio::test(start_paused = true)]
async fn a_short_sleep_moves_the_refresh_up() {
    let paused = Paused::new(vec![RefreshAnswer::Usage(READ)]);
    let user = async {
        sleep(Duration::from_secs(61)).await;
        paused.clock.mac_sleeps(Duration::from_secs(120));
        paused.keep_going_after(150).await;
    };
    paused.run(user).await;
    assert_eq!(paused.refresh_times(), vec![135], "255 s on the wall clock");
}

/// Sonnet 5 rereads its cache at 0.1x of input and writes it at 1.25x, so the seventh refresh is
/// the one that reaches half a rewrite.
#[tokio::test(start_paused = true)]
async fn refreshing_stops_once_it_cost_half_a_rewrite() {
    let paused = Paused::new(vec![RefreshAnswer::Usage(READ)]);
    paused.run(paused.keep_going_after(3_500)).await;
    assert_eq!(paused.refresh_times().len(), 7);
}

/// Fable 5.2's reads are so cheap (0.025x) that the hour comes first.
#[tokio::test(start_paused = true)]
async fn refreshing_stops_after_an_hour() {
    let mut paused = Paused::new(vec![RefreshAnswer::Usage(READ)]);
    paused.model = "claude-fable-5-2";
    paused.run(paused.keep_going_after(3 * 3_600)).await;
    let times = paused.refresh_times();
    assert_eq!(times.len(), 14);
    assert!(times.iter().all(|secs| *secs < 3_600), "{times:?}");
}

/// A refresh that fails, hangs, or finds the cache gone (a write, or no read) is the last one,
/// and the turn never hears of it.
#[tokio::test(start_paused = true)]
async fn a_refresh_that_is_not_a_clean_read_is_the_last() {
    for answer in [
        RefreshAnswer::Fails(AgentLlmError::Timeout),
        RefreshAnswer::Hangs,
        RefreshAnswer::Usage(WROTE),
        RefreshAnswer::Usage(AgentUsage {
            cache_read_tokens: 4_000,
            cache_write_tokens: PROMPT_TOKENS - 4_000,
            ..READ
        }),
        RefreshAnswer::Usage(AgentUsage {
            cache_read_tokens: 0,
            ..READ
        }),
    ] {
        let paused = Paused::new(vec![answer, RefreshAnswer::Usage(READ)]);
        let (result, ..) = paused.run(paused.keep_going_after(2_000)).await;
        assert!(matches!(result, TurnResult::Answered { .. }), "got {result:?}");
        assert_eq!(paused.refresh_times(), vec![255]);
    }
}

/// Keep going while a refresh is in flight runs the turn on at that moment, and Stop ends it.
#[tokio::test(start_paused = true)]
async fn an_answer_never_waits_for_a_refresh_in_flight() {
    let paused = Paused::new(vec![RefreshAnswer::Hangs]);
    let (result, ..) = paused.run(paused.keep_going_after(260)).await;
    assert!(matches!(result, TurnResult::Answered { .. }), "got {result:?}");
    assert_eq!(paused.refresh_times(), vec![255]);
    assert_eq!(paused.clock.start.elapsed().as_secs(), 260);

    let paused = Paused::new(vec![RefreshAnswer::Hangs]);
    let user = async {
        sleep(Duration::from_secs(260)).await;
        paused.cancel.cancel();
    };
    let (result, ..) = paused.run(user).await;
    assert_eq!(result, TurnResult::Cancelled);
    assert_eq!(paused.clock.start.elapsed().as_secs(), 260);
    assert_eq!(paused.llm.calls_seen().len(), 1, "no further call");
}

/// Raising the limit in Settings ends the pause like Keep going does: the turn runs on at once,
/// past a refresh in flight, and no refresh follows.
#[tokio::test(start_paused = true)]
async fn raising_the_limit_ends_the_warming_too() {
    let paused = Paused::new(vec![RefreshAnswer::Hangs]);
    let user = async {
        sleep(Duration::from_secs(260)).await;
        paused.limit.send_replace(None);
        sleep(Duration::from_secs(1_000)).await;
        // Whatever still waits is stuck; end it so the test reports rather than hangs.
        paused.cancel.cancel();
    };
    let (result, ..) = paused.run(user).await;
    assert!(matches!(result, TurnResult::Answered { .. }), "got {result:?}");
    assert_eq!(paused.refresh_times(), vec![255]);
}

/// Every refresh lands in the cost meter and the turn's own numbers, and moves the footer. What it
/// adds never asks a second question: the turn paused at $1.50 with the next question due at $2,
/// the refreshes alone took it to $2.10, and the round after Keep going still asks nothing.
#[tokio::test(start_paused = true)]
async fn refreshes_are_metered_and_never_pause_the_turn_themselves() {
    let mut paused = Paused::new(vec![]);
    let round = |path, usage| Program::Tools {
        calls: vec![(ToolId::ListDir, json!({ "path": path }))],
        usage,
    };
    paused.llm = ProgrammableLlm::new(vec![
        round("/a", WROTE),
        round("/b", AgentUsage::default()),
        Program::Answer {
            chunks: vec!["done".to_string()],
            usage: READ,
        },
    ])
    .with_cache_refresh(vec![RefreshAnswer::Usage(READ)]);
    let (_, events, conn) = paused.run(paused.keep_going_after(1_300)).await;

    assert_eq!(paused.refresh_times().len(), 5);
    // $1.50 to write the prompt, then six reads at $0.12: five refreshes and the final call.
    let expected = 1_500_000 + 6 * 120_000;
    assert_eq!(metered_micros(&conn), expected);
    let pauses = events
        .iter()
        .filter(|event| matches!(event, AgentChatEvent::SpendPaused { .. }))
        .count();
    assert_eq!(pauses, 1);
    let metered = events
        .iter()
        .filter(|event| matches!(event, AgentChatEvent::CostMetered))
        .count();
    assert_eq!(metered, 8, "three calls and five refreshes");
    let stats = events
        .iter()
        .find_map(|event| match event {
            AgentChatEvent::Done { turn, .. } => *turn,
            _ => None,
        })
        .expect("stats");
    assert_eq!(stats.prompt_tokens, 7 * PROMPT_TOKENS);
    assert_eq!(stats.cache_read_tokens, 6 * PROMPT_TOKENS);
}

/// No documented refresh, or no cached prompt: nothing goes out.
#[tokio::test(start_paused = true)]
async fn without_a_documented_priced_cache_nothing_is_refreshed() {
    let mut undocumented = Paused::new(vec![]);
    undocumented.llm = Paused::script(WROTE);
    undocumented.run(undocumented.keep_going_after(1_000)).await;
    assert_eq!(undocumented.refresh_times(), Vec::<u64>::new());

    // The pause counts an unpriced model at an assumed ceiling, which is no basis for spending.
    let mut unpriced = Paused::new(vec![RefreshAnswer::Usage(READ)]);
    unpriced.model = "claude-opus-9";
    unpriced.run(unpriced.keep_going_after(1_000)).await;
    assert_eq!(unpriced.refresh_times(), Vec::<u64>::new());

    let uncached = AgentUsage {
        cache_write_tokens: 0,
        ..WROTE
    };
    let mut nothing_cached = Paused::new(vec![]);
    nothing_cached.llm = Paused::script(uncached).with_cache_refresh(vec![RefreshAnswer::Usage(READ)]);
    nothing_cached.run(nothing_cached.keep_going_after(1_000)).await;
    assert_eq!(nothing_cached.refresh_times(), Vec::<u64>::new());
}
