//! Several asides taken from one name: the last one taken settles first, and the others after it.

use std::path::{Path, PathBuf};
use std::time::Duration;

use cmdr_fs::testing::TestDir;

use super::*;
use crate::testing::TestOperations;

/// A run that set `asides` aside from `report.txt`, in this order, each for a replacement of the
/// bytes it's paired with, and ended with the name free.
fn a_run_that_left(dir: &Path, data_dir: &Path, asides: &[(&str, &[u8], &[u8])]) -> Vec<PathBuf> {
    let ledger = Ledger::recording_in(data_dir);
    let state = TestOperations::new().new_operation_state(Duration::from_millis(50));
    let state = state.with_in_flight_ledger(ledger.clone());
    let destination = dir.join("report.txt");
    let paths = asides.iter().map(|(name, holds, replacement)| {
        let aside = dir.join(format!("report.txt.cmdr-temp-{name}"));
        std::fs::write(&aside, holds).expect("the aside");
        let kind = ItemKind::FileAside {
            destination: destination.clone(),
            expected_size: replacement.len() as u64,
            only: None,
        };
        track(&state, kind, &aside);
        aside
    });
    let paths = paths.collect();
    ledger.die();
    paths
}

/// The names sort against the order they were taken in, and both replacements are of one size, so
/// nothing but the turn tells which held the name last.
#[test]
fn of_two_asides_from_one_name_the_last_one_taken_goes_back() {
    let dir = TestDir::new("ledger-turns");
    let data_dir = dir.join("data");
    std::fs::create_dir(&data_dir).expect("the data dir");
    let asides = a_run_that_left(
        &dir,
        &data_dir,
        &[("bbbb", b"first ", b"second"), ("aaaa", b"second", b"third!")],
    );

    let tally = Ledger::for_test().launch_in(&data_dir, &TestOperations::new()).wait();

    assert_eq!(std::fs::read(dir.join("report.txt")).expect("the file"), b"second");
    assert!(asides.iter().all(|aside| !aside.exists()), "{tally:?}");
    assert_eq!((tally.restored, tally.swept, tally.recovered), (1, 1, 0));
}

/// While the last one taken is still on record, an earlier one stays where it is.
#[test]
fn an_earlier_aside_waits_for_the_later_one() {
    let dir = TestDir::new("ledger-turns-wait");
    let data_dir = dir.join("data");
    std::fs::create_dir(&data_dir).expect("the data dir");
    a_run_that_left(&dir, &data_dir, &[("1", b"first", b"2"), ("2", b"second", b"3")]);
    let ledger = Ledger::for_test();
    let records = Ledger::replay_log(&data_dir);
    ledger.store().recorded.extend(records.iter().cloned());
    let [Record::Tracked(first), Record::Tracked(second)] = &records[..] else {
        panic!("two asides: {records:?}");
    };
    let (earlier, later) = if first.turn < second.turn {
        (first, second)
    } else {
        (second, first)
    };
    assert_eq!((earlier.turn, later.turn), (0, 1));

    assert!(ledger.waits_for_a_later_aside(earlier) && !ledger.waits_for_a_later_aside(later));
    ledger.retire_record(&Record::Tracked(later.clone()));
    assert!(!ledger.waits_for_a_later_aside(earlier));
}
