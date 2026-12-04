//! A frozen wall clock reads the same instant on every thread until thawed.

use std::time::{Duration, UNIX_EPOCH};

use super::{freeze_wall_clock, wall_now};

#[test]
fn a_frozen_wall_clock_reads_its_instant_everywhere() {
    let at = UNIX_EPOCH + Duration::from_secs(4_102_444_800);
    freeze_wall_clock(Some(at));
    assert_eq!(wall_now(), at);
    assert_eq!(std::thread::spawn(wall_now).join().unwrap(), at);
    freeze_wall_clock(None);
    assert!(wall_now() < at, "thawed, it reads the real clock again");
}
