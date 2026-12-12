//! Tests for Quick Look's kept copies (`copy_cache.rs`), on a clock the test moves.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use super::super::source_stamp::SourceStamp;
use super::{CopyCache, CopyKey, TTL, budget_for};
use crate::file_viewer::host::pulls::{PreviewTemp, TempRemoval};

/// A copy whose temp file is real (so a reuse finds it) and whose removal flips `removed`.
struct TestCopy {
    removed: Arc<AtomicBool>,
    _dir: tempfile::TempDir,
}

impl TestCopy {
    fn is_removed(&self) -> bool {
        self.removed.load(Ordering::Relaxed)
    }
}

#[derive(Debug)]
struct FlagOnDrop(Arc<AtomicBool>);
impl TempRemoval for FlagOnDrop {}
impl Drop for FlagOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

fn a_copy() -> (PreviewTemp, TestCopy) {
    let dir = tempfile::tempdir().expect("temp dir");
    let file: PathBuf = dir.path().join("a.jpg");
    std::fs::write(&file, b"x").expect("seed");
    let removed = Arc::new(AtomicBool::new(false));
    let temp = PreviewTemp::unkeyed(file, Box::new(FlagOnDrop(Arc::clone(&removed))));
    (temp, TestCopy { removed, _dir: dir })
}

fn key(path: &str) -> CopyKey {
    CopyKey::new("mtp-1", path, SourceStamp::of(10, Some(1_700_000_000), None))
}

const ROOMY: u64 = 1_000_000;

/// Inserts a copy under `key` and lets the panel move off it at `now`.
fn shown_then_left(cache: &mut CopyCache, key: &CopyKey, size: u64, now: Instant) -> TestCopy {
    let (temp, probe) = a_copy();
    let (held, released) = cache.insert(key.clone(), temp, size, ROOMY).expect("fits");
    drop(released);
    drop(held);
    drop(cache.release(key, now));
    probe
}

#[test]
fn going_back_within_two_minutes_reuses_the_copy() {
    let mut cache = CopyCache::default();
    let start = Instant::now();
    let a = key("/DCIM/a.jpg");
    let probe = shown_then_left(&mut cache, &a, 10, start);

    drop(cache.expire(start + TTL - Duration::from_secs(1)));
    assert!(cache.take(&a).is_some(), "still kept just before its time runs out");
    assert!(!probe.is_removed());
}

#[test]
fn an_idle_copy_goes_two_minutes_after_its_last_use() {
    let mut cache = CopyCache::default();
    let start = Instant::now();
    let a = key("/DCIM/a.jpg");
    let probe = shown_then_left(&mut cache, &a, 10, start);

    assert_eq!(
        cache.next_deadline(),
        Some(start + TTL),
        "the one timer aims at its deadline"
    );
    drop(cache.expire(start + TTL));
    assert!(probe.is_removed(), "its temp is removed");
    assert!(!cache.holds(&a));
    assert_eq!(cache.next_deadline(), None, "nothing left to wait for");
}

#[test]
fn a_copy_on_screen_never_expires_and_its_time_starts_when_the_panel_moves_off() {
    let mut cache = CopyCache::default();
    let start = Instant::now();
    let a = key("/DCIM/a.jpg");
    let (temp, probe) = a_copy();
    let (held, _) = cache.insert(a.clone(), temp, 10, ROOMY).expect("fits");

    drop(cache.expire(start + TTL * 10));
    assert!(cache.holds(&a), "on screen for twenty minutes, still kept");
    assert_eq!(cache.next_deadline(), None, "no deadline while it shows");

    let left_at = start + TTL * 10;
    drop(held);
    drop(cache.release(&a, left_at));
    drop(cache.expire(left_at + TTL - Duration::from_secs(1)));
    assert!(!probe.is_removed(), "its two minutes start when the panel moves off");
    drop(cache.expire(left_at + TTL));
    assert!(probe.is_removed());
}

#[test]
fn showing_a_copy_again_resets_its_two_minutes() {
    let mut cache = CopyCache::default();
    let start = Instant::now();
    let a = key("/DCIM/a.jpg");
    let probe = shown_then_left(&mut cache, &a, 10, start);

    let back_at = start + Duration::from_secs(90);
    let held = cache.take(&a).expect("kept");
    drop(held);
    drop(cache.release(&a, back_at));

    drop(cache.expire(start + TTL));
    assert!(!probe.is_removed(), "the reuse moved its deadline");
    assert_eq!(cache.next_deadline(), Some(back_at + TTL));
}

#[test]
fn a_changed_source_misses() {
    let mut cache = CopyCache::default();
    let a = key("/DCIM/a.jpg");
    let _probe = shown_then_left(&mut cache, &a, 10, Instant::now());

    let rewritten = CopyKey::new("mtp-1", "/DCIM/a.jpg", SourceStamp::of(10, Some(1_700_000_999), None));
    assert!(cache.take(&rewritten).is_none(), "a new modified time is a new file");
    let archive_changed = CopyKey::new(
        "root",
        "/x/photos.zip/a.jpg",
        SourceStamp::of(10, Some(1), Some((500, 1_700_000_999))),
    );
    let archive_was = CopyKey::new(
        "root",
        "/x/photos.zip/a.jpg",
        SourceStamp::of(10, Some(1), Some((500, 1))),
    );
    assert_ne!(
        archive_changed, archive_was,
        "a rewritten archive changes its entries' keys"
    );
}

#[test]
fn past_the_budget_the_least_recently_used_idle_copy_goes_first() {
    let mut cache = CopyCache::default();
    let now = Instant::now();
    let (a, b, c) = (key("/a.jpg"), key("/b.jpg"), key("/c.jpg"));
    let probe_a = shown_then_left(&mut cache, &a, 40, now);
    let probe_b = shown_then_left(&mut cache, &b, 40, now);
    // Going back to `a` makes `b` the least recently used.
    drop(cache.take(&a));
    drop(cache.release(&a, now));

    let (temp, _probe_c) = a_copy();
    let (_held, released) = cache.insert(c.clone(), temp, 40, 100).expect("fits");
    drop(released);

    assert!(probe_b.is_removed(), "the least recently used goes");
    assert!(!probe_a.is_removed());
    assert_eq!(cache.total_bytes(), 80);
}

#[test]
fn a_copy_on_screen_is_never_evicted_for_room() {
    let mut cache = CopyCache::default();
    let (a, b) = (key("/a.jpg"), key("/b.jpg"));
    let (temp_a, probe_a) = a_copy();
    let (_held_a, _) = cache.insert(a.clone(), temp_a, 60, 100).expect("fits");
    let (temp_b, _probe_b) = a_copy();
    let (_held_b, released) = cache.insert(b, temp_b, 60, 100).expect("fits");
    drop(released);

    assert!(!probe_a.is_removed(), "a held copy stays over the budget");
}

#[test]
fn a_copy_bigger_than_the_whole_budget_isnt_kept() {
    let mut cache = CopyCache::default();
    let (temp, probe) = a_copy();
    let refused = cache.insert(key("/huge.mov"), temp, 101, 100);
    assert!(refused.is_err(), "handed back to go with the panel");
    assert!(!probe.is_removed(), "still the caller's to show");
    assert_eq!(cache.total_bytes(), 0);
}

#[test]
fn a_copy_whose_temp_went_missing_misses() {
    let mut cache = CopyCache::default();
    let a = key("/DCIM/a.jpg");
    let (temp, _probe) = a_copy();
    let file = temp.temp_file.clone();
    let (held, _) = cache.insert(a.clone(), temp, 10, ROOMY).expect("fits");
    drop(held);
    drop(cache.release(&a, Instant::now()));
    std::fs::remove_file(&file).expect("remove by hand");

    assert!(cache.take(&a).is_none());
    assert_eq!(cache.total_bytes(), 0);
}

#[test]
fn quitting_lets_go_of_every_copy() {
    let mut cache = CopyCache::default();
    let probe = shown_then_left(&mut cache, &key("/a.jpg"), 10, Instant::now());
    drop(cache.clear());
    assert!(probe.is_removed());
    assert_eq!(cache.total_bytes(), 0);
}

#[test]
fn the_budget_is_the_smaller_of_one_percent_of_the_drive_and_ten_percent_of_its_free_space() {
    // A 1 TB drive with 500 GB free: 10 GB (1% of the drive).
    assert_eq!(budget_for(1_000_000_000_000, 500_000_000_000), 10_000_000_000);
    // The same drive with 20 GB free: 2 GB (10% of free).
    assert_eq!(budget_for(1_000_000_000_000, 20_000_000_000), 2_000_000_000);
}
