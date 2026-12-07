use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cmdr_fs::rt::Runtime;
use cmdr_fs::volume::{StreamLength, Volume};
use tokio_util::sync::CancellationToken;

use super::*;
use crate::model::{ContentOutcome, ItemId, PlanAction, SyncItem, SyncPairs, SyncSide, Verdict};
use crate::test_volume::{ReadScript, ScriptedVolume, path};

#[allow(
    clippy::disallowed_methods,
    reason = "a test runs on tokio's runtime; the host hands the real pass its own"
)]
fn runtime() -> Runtime {
    tokio::runtime::Handle::current()
}

const TEXT: &[u8] = b"the quick brown fox jumps over the lazy dog";

/// Compares `/a` on `left` with `/b` on `right`, listed at `size`; the answer and
/// the bytes reported.
async fn compare_sized(
    left: &Arc<ScriptedVolume>,
    right: &Arc<ScriptedVolume>,
    size: u64,
) -> (Option<ContentOutcome>, u64) {
    compare_cancelling(left, right, size, &CancellationToken::new()).await
}

async fn compare_cancelling(
    left: &Arc<ScriptedVolume>,
    right: &Arc<ScriptedVolume>,
    size: u64,
    cancel: &CancellationToken,
) -> (Option<ContentOutcome>, u64) {
    let reported = AtomicU64::new(0);
    let on_bytes = |bytes: u64| {
        reported.fetch_add(bytes, Ordering::SeqCst);
    };
    let left: Arc<dyn Volume> = Arc::clone(left) as Arc<dyn Volume>;
    let right: Arc<dyn Volume> = Arc::clone(right) as Arc<dyn Volume>;
    let outcome = compare_content(
        (&left, &path("/a")),
        (&right, &path("/b")),
        size,
        &runtime(),
        cancel,
        &on_bytes,
    )
    .await;
    (outcome, reported.load(Ordering::SeqCst))
}

async fn side(at: &str, bytes: &[u8], chunks: &[usize]) -> Arc<ScriptedVolume> {
    ScriptedVolume::new()
        .file(at, bytes)
        .await
        .read(
            at,
            ReadScript {
                chunks: chunks.to_vec(),
                ..ReadScript::default()
            },
        )
        .shared()
}

#[tokio::test]
async fn the_same_bytes_in_differently_sized_chunks_are_the_same() {
    let left = side("/a", TEXT, &[3]).await;
    let right = side("/b", TEXT, &[7, 1, 16]).await;

    let (outcome, reported) = compare_sized(&left, &right, TEXT.len() as u64).await;

    assert_eq!(outcome, Some(ContentOutcome::Same));
    assert_eq!(reported, TEXT.len() as u64, "every byte compared once");
}

#[tokio::test]
async fn one_differing_byte_anywhere_differs() {
    for at in [0, TEXT.len() / 2, TEXT.len() - 1] {
        let mut changed = TEXT.to_vec();
        changed[at] ^= 0x20;
        let left = side("/a", TEXT, &[5]).await;
        let right = side("/b", &changed, &[4]).await;

        let (outcome, reported) = compare_sized(&left, &right, TEXT.len() as u64).await;

        assert_eq!(outcome, Some(ContentOutcome::Differs), "byte {at}");
        assert!(
            reported <= at as u64,
            "stops at the first difference ({at}: {reported})"
        );
    }
}

#[tokio::test]
async fn a_declared_length_other_than_the_listed_size_differs_without_reading() {
    let left = side("/a", TEXT, &[]).await;
    let right = ScriptedVolume::new()
        .file("/b", TEXT)
        .await
        .read(
            "/b",
            ReadScript {
                declares: Some(StreamLength::Known(TEXT.len() as u64 + 1)),
                ..ReadScript::default()
            },
        )
        .shared();

    let (outcome, reported) = compare_sized(&left, &right, TEXT.len() as u64).await;

    assert_eq!(outcome, Some(ContentOutcome::Differs));
    assert_eq!(reported, 0);
    assert_eq!(left.seen.chunks_read.load(Ordering::SeqCst), 0);
    assert_eq!(right.seen.chunks_read.load(Ordering::SeqCst), 0);
}

/// The file shrank after it was listed: it ends while the other still has bytes.
#[tokio::test]
async fn a_stream_that_ends_early_differs() {
    let left = side("/a", TEXT, &[8]).await;
    let right = ScriptedVolume::new()
        .file("/b", &TEXT[..10])
        .await
        .read(
            "/b",
            ReadScript {
                declares: Some(StreamLength::Unknown),
                chunks: vec![4],
                ..ReadScript::default()
            },
        )
        .shared();

    let (outcome, _) = compare_sized(&left, &right, TEXT.len() as u64).await;

    assert_eq!(outcome, Some(ContentOutcome::Differs));
}

#[tokio::test]
async fn a_side_that_cant_be_read_is_unreadable_never_differs() {
    let left = side("/a", TEXT, &[]).await;
    let missing = ScriptedVolume::new().shared();
    let (outcome, _) = compare_sized(&left, &missing, TEXT.len() as u64).await;
    assert_eq!(outcome, Some(ContentOutcome::Unreadable(SyncSide::Right)));

    let failing = ScriptedVolume::new()
        .file("/a", TEXT)
        .await
        .read(
            "/a",
            ReadScript {
                chunks: vec![10],
                fail_after: Some(20),
                ..ReadScript::default()
            },
        )
        .shared();
    let right = side("/b", TEXT, &[10]).await;
    let (outcome, reported) = compare_sized(&failing, &right, TEXT.len() as u64).await;
    assert_eq!(outcome, Some(ContentOutcome::Unreadable(SyncSide::Left)));
    assert_eq!(reported, 20);
}

#[tokio::test(start_paused = true)]
async fn a_read_that_goes_silent_is_unreadable_after_the_stall_limit() {
    let left = side("/a", TEXT, &[]).await;
    let right = ScriptedVolume::new()
        .file("/b", TEXT)
        .await
        .read(
            "/b",
            ReadScript {
                silent: true,
                ..ReadScript::default()
            },
        )
        .shared();

    let (outcome, _) = compare_sized(&left, &right, TEXT.len() as u64).await;

    assert_eq!(outcome, Some(ContentOutcome::Unreadable(SyncSide::Right)));
}

#[tokio::test]
async fn two_empty_files_are_the_same_without_opening_either() {
    let left = side("/a", b"", &[]).await;
    let right = side("/b", b"", &[]).await;

    let (outcome, _) = compare_sized(&left, &right, 0).await;

    assert_eq!(outcome, Some(ContentOutcome::Same));
    assert_eq!(left.seen.chunks_read.load(Ordering::SeqCst), 0);
}

#[tokio::test(start_paused = true)]
async fn cancel_answers_nothing() {
    let left = side("/a", TEXT, &[]).await;
    let right = ScriptedVolume::new()
        .file("/b", TEXT)
        .await
        .read(
            "/b",
            ReadScript {
                silent: true,
                ..ReadScript::default()
            },
        )
        .shared();
    let cancel = CancellationToken::new();
    let canceller = cancel.clone();
    drop(runtime().spawn(async move {
        // allowed-test-sleep: the canceller's head start is the subject: the cancel must land mid-comparison (a silent stream never ends on its own)
        cmdr_fs::rt::time::sleep(Duration::from_secs(1)).await;
        canceller.cancel();
    }));

    let (outcome, _) = compare_cancelling(&left, &right, TEXT.len() as u64, &cancel).await;

    assert_eq!(outcome, None);
    let (outcome, _) = compare_cancelling(&left, &left, TEXT.len() as u64, &cancel).await;
    assert_eq!(outcome, None, "already cancelled");
}

/// Stopping at a difference lets go of both streams (MTP's session) rather than
/// leaving them for the drop.
#[tokio::test]
async fn a_comparison_that_stops_early_releases_both_streams() {
    let big = vec![7u8; 64 * 1024];
    let mut other = big.clone();
    other[0] = 8;
    let left = side("/a", &big, &[16]).await;
    let right = side("/b", &other, &[16]).await;

    let (outcome, _) = compare_sized(&left, &right, big.len() as u64).await;

    assert_eq!(outcome, Some(ContentOutcome::Differs));
    cmdr_fs::testing::wait_until_async(Duration::from_secs(5), "both streams released", || {
        left.seen.streams_released.load(Ordering::SeqCst) == 1
            && right.seen.streams_released.load(Ordering::SeqCst) == 1
    })
    .await;
}

fn item_ids(count: usize) -> Vec<ItemId> {
    let mut pairs = SyncPairs::new();
    (0..count)
        .map(|_| {
            pairs
                .push(SyncItem {
                    parent: None,
                    left: None,
                    right: None,
                    verdict: Verdict::ContentPending,
                    time_order: None,
                    default_action: PlanAction::Nothing,
                    action: PlanAction::Nothing,
                })
                .expect("a row")
        })
        .collect()
}

#[tokio::test]
async fn the_batch_settles_every_pair_on_a_single_pipe_volume() {
    let left = ScriptedVolume::new()
        .ops(1)
        .file("/same", TEXT)
        .await
        .file("/differs", TEXT)
        .await
        .file("/gone", TEXT)
        .await
        .shared();
    let mut changed = TEXT.to_vec();
    changed[3] = b'!';
    let right = ScriptedVolume::new()
        .file("/same", TEXT)
        .await
        .file("/differs", &changed)
        .await
        .shared();
    let ids = item_ids(3);
    let pairs = ["/same", "/differs", "/gone"]
        .iter()
        .zip(&ids)
        .map(|(name, item)| ContentPair {
            item: *item,
            left: path(name),
            right: path(name),
            size: TEXT.len() as u64,
        })
        .collect();
    let events = Mutex::new(Vec::new());
    let on_event = |event: ContentEvent| {
        if let ContentEvent::Settled { item, outcome } = event {
            events.lock().expect("events").push((item, outcome));
        }
    };
    let (left, right): (Arc<dyn Volume>, Arc<dyn Volume>) = (left, right);

    compare_contents(&left, &right, pairs, &runtime(), &CancellationToken::new(), &on_event).await;

    let mut settled = events.into_inner().expect("events");
    settled.sort_by_key(|(item, _)| *item);
    assert_eq!(
        settled,
        [
            (ids[0], ContentOutcome::Same),
            (ids[1], ContentOutcome::Differs),
            (ids[2], ContentOutcome::Unreadable(SyncSide::Right)),
        ]
    );
}

#[tokio::test]
async fn a_cancelled_batch_settles_nothing_more() {
    let left = ScriptedVolume::new().file("/a", TEXT).await.shared();
    let right = ScriptedVolume::new().file("/a", TEXT).await.shared();
    let cancel = CancellationToken::new();
    cancel.cancel();
    let settled = Mutex::new(0);
    let on_event = |event: ContentEvent| {
        if matches!(event, ContentEvent::Settled { .. }) {
            *settled.lock().expect("settled") += 1;
        }
    };
    let pairs = vec![ContentPair {
        item: item_ids(1)[0],
        left: path("/a"),
        right: path("/a"),
        size: TEXT.len() as u64,
    }];
    let (left, right): (Arc<dyn Volume>, Arc<dyn Volume>) = (left, right);

    compare_contents(&left, &right, pairs, &runtime(), &cancel, &on_event).await;

    assert_eq!(*settled.lock().expect("settled"), 0);
}
