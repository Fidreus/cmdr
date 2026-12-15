//! The bounded lookup: a fresh answer is reused, a slow one is given up on in time and cached
//! for the next call, and a stuck one never starts a second thread.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use super::lookup::Lookup;
use crate::test_support::wait_until;

const LONG: Duration = Duration::from_secs(5);

#[test]
fn a_fresh_answer_is_reused_for_its_key() {
    let lookup: Lookup<u32, &'static str> = Lookup::default();
    let runs = Arc::new(AtomicUsize::new(0));
    for _ in 0..3 {
        let runs = Arc::clone(&runs);
        let answer = lookup.get(1, LONG, move || {
            runs.fetch_add(1, Ordering::SeqCst);
            "apps"
        });
        assert_eq!(answer, Some("apps"));
    }
    assert_eq!(runs.load(Ordering::SeqCst), 1);
}

#[test]
fn another_key_asks_again() {
    let lookup: Lookup<u32, u32> = Lookup::default();
    assert_eq!(lookup.get(1, LONG, || 10), Some(10));
    assert_eq!(lookup.get(2, LONG, || 20), Some(20));
}

/// A lookup stuck on a dead mount: the caller gets nothing within its budget, no second thread
/// starts while it's stuck, and once it answers the next call reads it from the cache.
#[test]
fn a_slow_lookup_is_given_up_on_in_time_and_cached_when_it_lands() {
    let lookup: Lookup<u32, u32> = Lookup::default();
    let (release, wait) = mpsc::channel::<()>();
    let started = Instant::now();
    let answer = lookup.get(1, Duration::from_millis(20), move || {
        let _ = wait.recv();
        7
    });
    assert_eq!(answer, None);
    assert!(started.elapsed() < LONG, "the caller stops waiting at its budget");

    let second_ran = Arc::new(AtomicUsize::new(0));
    let ran = Arc::clone(&second_ran);
    assert_eq!(
        lookup.get(1, LONG, move || {
            ran.fetch_add(1, Ordering::SeqCst);
            8
        }),
        None,
        "a stuck lookup holds its one thread; no second starts"
    );
    assert_eq!(second_ran.load(Ordering::SeqCst), 0);

    release.send(()).expect("the stuck lookup is waiting");
    wait_until(LONG, "the stuck lookup's answer to be cached", || {
        lookup.get(1, Duration::ZERO, || 9) == Some(7)
    });
}

#[test]
fn a_lookup_that_panics_lets_the_next_one_run() {
    let lookup: Lookup<u32, u32> = Lookup::default();
    assert_eq!(lookup.get(1, LONG, || panic!("test lookup gave up")), None);
    wait_until(LONG, "a lookup after the panicked one to answer", || {
        lookup.get(1, LONG, || 3) == Some(3)
    });
}

/// A caller that went without (the lookup ran past its budget) hears when the answer lands, so a
/// window showing "not checked yet" can read again then; the answer is cached for that read.
#[test]
fn a_caller_past_its_budget_hears_when_the_lookup_lands() {
    let lookup: Lookup<u32, u32> = Lookup::default();
    let (release, wait) = mpsc::channel::<()>();
    let (landed_tx, landed_rx) = mpsc::channel::<()>();
    let answer = lookup.get_or_call_back(
        1,
        Duration::from_millis(20),
        move || {
            let _ = wait.recv();
            7
        },
        move || {
            let _ = landed_tx.send(());
        },
    );
    assert_eq!(answer, None);
    assert!(landed_rx.try_recv().is_err(), "not before it lands");

    release.send(()).expect("the lookup is waiting");
    landed_rx.recv_timeout(LONG).expect("the caller hears when it lands");
    assert_eq!(lookup.get(1, Duration::ZERO, || 9), Some(7));
}

/// A caller that found another lookup running hears when that one lands too.
#[test]
fn a_caller_that_found_a_lookup_running_hears_when_it_lands() {
    let lookup: Lookup<u32, u32> = Lookup::default();
    let (release, wait) = mpsc::channel::<()>();
    assert_eq!(
        lookup.get(1, Duration::from_millis(20), move || {
            let _ = wait.recv();
            7
        }),
        None
    );
    let (landed_tx, landed_rx) = mpsc::channel::<()>();
    let answer = lookup.get_or_call_back(
        2,
        LONG,
        || 8,
        move || {
            let _ = landed_tx.send(());
        },
    );
    assert_eq!(answer, None, "the running lookup holds the one thread");

    release.send(()).expect("the lookup is waiting");
    landed_rx.recv_timeout(LONG).expect("the caller hears when it lands");
}

/// A caller that got its answer in time isn't called back.
#[test]
fn a_caller_with_its_answer_isnt_called_back() {
    let lookup: Lookup<u32, u32> = Lookup::default();
    let called = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&called);
    let answer = lookup.get_or_call_back(
        1,
        LONG,
        || 7,
        move || {
            counted.fetch_add(1, Ordering::SeqCst);
        },
    );
    assert_eq!(answer, Some(7));
    assert_eq!(lookup.get(1, LONG, || 8), Some(7));
    assert_eq!(called.load(Ordering::SeqCst), 0);
}
