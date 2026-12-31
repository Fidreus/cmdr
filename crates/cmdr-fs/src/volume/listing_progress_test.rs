//! `report_while`: a slow listing's running count reaches the pane on a timer,
//! a zero count never does, and the listing's own answer comes back untouched.

use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use super::ListingProgress;
use super::listing_progress::{Pace, report_while};

#[tokio::test(start_paused = true)]
async fn a_slow_listing_reports_its_running_count_and_then_its_answer() {
    let listed = AtomicUsize::new(0);
    let seen = Mutex::new(Vec::new());
    let on_progress = |p: ListingProgress| seen.lock().unwrap().push(p.dirs);

    let listing = async {
        // Nothing yet for the first tick, then a count that climbs. The sleeps ARE the
        // slow listing, on paused time, so they cost nothing.
        // allowed-test-sleep: simulated listing latency under start_paused
        tokio::time::sleep(Duration::from_millis(250)).await;
        listed.store(10, Ordering::Relaxed);
        // allowed-test-sleep: simulated listing latency under start_paused
        tokio::time::sleep(Duration::from_millis(200)).await;
        listed.store(20, Ordering::Relaxed);
        // allowed-test-sleep: simulated listing latency under start_paused
        tokio::time::sleep(Duration::from_millis(200)).await;
        "done"
    };
    let answer = report_while(
        listing,
        Duration::from_millis(200),
        || ListingProgress {
            files: 0,
            dirs: listed.load(Ordering::Relaxed),
            bytes: 0,
            ..ListingProgress::default()
        },
        Some(&on_progress),
    )
    .await;

    assert_eq!(answer, "done");
    assert_eq!(
        *seen.lock().unwrap(),
        [10, 20],
        "a zero count would render as 'Loaded 0 items'"
    );
}

#[tokio::test]
async fn with_nobody_listening_it_only_awaits_the_listing() {
    let samples = AtomicUsize::new(0);
    let answer = report_while(
        async { 7 },
        Duration::from_millis(1),
        || {
            samples.fetch_add(1, Ordering::Relaxed);
            ListingProgress::default()
        },
        None,
    )
    .await;

    assert_eq!(answer, 7);
    assert_eq!(samples.load(Ordering::Relaxed), 0);
}

/// A mounted share can send names for a long while before the first one's details are read.
#[tokio::test(start_paused = true)]
async fn what_came_in_is_reported_before_the_first_entry_counts() {
    let seen = Mutex::new(Vec::new());
    let on_progress = |p: ListingProgress| seen.lock().unwrap().push((p.answered, p.entries()));
    // allowed-test-sleep: simulated listing latency under start_paused
    let listing = tokio::time::sleep(Duration::from_millis(250));
    let sample = || ListingProgress::answering(7);
    report_while(listing, Duration::from_millis(200), sample, Some(&on_progress)).await;
    assert_eq!(*seen.lock().unwrap(), [(7, 0)]);
}

#[tokio::test(start_paused = true)]
async fn a_pace_is_due_once_per_interval() {
    let mut pace = Pace::of(Duration::from_millis(200));
    assert!(!pace.is_due(), "nothing to say yet");
    tokio::time::advance(Duration::from_millis(200)).await;
    assert!(pace.is_due());
    assert!(!pace.is_due(), "it has just said it");
}
