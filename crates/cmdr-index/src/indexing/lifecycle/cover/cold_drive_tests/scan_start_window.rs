//! What lands in the moment a scan start holds a drive's manager out of the registry:
//! two teardowns at once, a change from its watch, and a start that panics.

use super::*;
use crate::indexing::lifecycle::state;
use cmdr_fs::testing::test_volume_id;

/// A drive with an index, nothing walking it.
fn an_idle_drive(volume_id: VolumeId) -> ColdDrive {
    let drive = ColdDrive::new(volume_id);
    std::fs::create_dir_all(drive.tree.path().join("scope")).expect("dirs");
    drive.cover(&drive.path("scope"));
    drive.mark_scan_completed();
    drive
}

fn stop(drive: &ColdDrive) {
    state::stop_indexing(&drive.volume_id).expect("the stop is taken");
}

fn turn_off(drive: &ColdDrive) {
    state::disable_drive_index_persist_intent(&drive.volume_id).expect("the disable is taken");
}

fn clear(drive: &ColdDrive) {
    state::clear_index(&drive.volume_id, crate::volume_files::Removal::Forgotten).expect("the clear is taken");
}

fn fail(drive: &ColdDrive) {
    let reason = crate::indexing::store::IndexFailure {
        code: rusqlite::ffi::SQLITE_IOERR,
        extended_code: 0,
    };
    state::fail_index_for_test(drive.events.as_ref(), &drive.volume_id, reason);
}

/// Turning a drive off sticks, whichever way round it meets a stop that only lasts
/// until the drive is back (an eject, the memory watchdog). Losing it would have the
/// next launch index a drive its owner turned off.
#[test]
fn a_drive_turned_off_stays_off_whichever_stop_came_first() {
    let orders: [(&str, [fn(&ColdDrive); 2]); 2] = [
        ("window-off-then-stop", [turn_off, stop]),
        ("window-stop-then-off", [stop, turn_off]),
    ];
    for (name, [first, second]) in orders {
        let drive = an_idle_drive(test_volume_id(name));
        state::while_detached_for_test(&drive.volume_id, || {
            first(&drive);
            second(&drive);
        });
        assert!(!state::is_active(&drive.volume_id), "{name}");
        assert!(IndexStore::user_disabled(&drive.db_path()), "{name}");
    }
}

/// A clear deletes the database whichever way round it meets a stop, which keeps it.
#[test]
fn a_clear_wins_over_a_stop_whichever_came_first() {
    let orders: [(&str, [fn(&ColdDrive); 2]); 2] = [
        ("window-clear-then-stop", [clear, stop]),
        ("window-stop-then-clear", [stop, clear]),
    ];
    for (name, [first, second]) in orders {
        let drive = an_idle_drive(test_volume_id(name));
        state::while_detached_for_test(&drive.volume_id, || {
            first(&drive);
            second(&drive);
        });
        assert!(!drive.db_path().exists(), "{name}");
    }
}

/// A drive somebody just turned off reads as off, not as one whose index broke.
#[test]
fn a_stop_wins_over_a_failure_whichever_came_first() {
    let orders: [(&str, [fn(&ColdDrive); 2]); 2] = [
        ("window-fail-then-stop", [fail, stop]),
        ("window-stop-then-fail", [stop, fail]),
    ];
    for (name, [first, second]) in orders {
        let drive = an_idle_drive(test_volume_id(name));
        state::while_detached_for_test(&drive.volume_id, || {
            first(&drive);
            second(&drive);
        });
        assert!(!state::is_failed(&drive.volume_id), "{name}");
        assert!(!state::is_active(&drive.volume_id), "{name}");
    }
}

/// A change a share or a phone reports in the window is kept for after the scan it
/// belongs to: the writer is there to take it, marked as being rewritten.
#[test]
fn a_change_reported_in_the_window_is_buffered_rather_than_dropped() {
    let drive = an_idle_drive(test_volume_id("window-change"));
    let in_flux = |volume_id| state::get_writer_and_flux_for(volume_id).map(|(_, in_flux)| in_flux);
    assert_eq!(
        in_flux(&drive.volume_id),
        Some(false),
        "outside it, a change applies at once"
    );

    state::while_detached_for_test(&drive.volume_id, || {
        assert_eq!(in_flux(&drive.volume_id), Some(true));
    });
}

/// A scan start that panics costs its scan, not the drive: the manager goes back, so
/// the drive can still be stopped, scanned, and searched for the rest of the session.
#[test]
fn a_scan_start_that_panics_leaves_the_drive_usable() {
    let drive = an_idle_drive(test_volume_id("window-panic"));

    let start = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        state::while_detached_for_test(&drive.volume_id, || panic!("a scan start went wrong"));
    }));

    assert!(start.is_err());
    assert_eq!(
        state::get_writer_and_flux_for(&drive.volume_id).map(|(_, in_flux)| in_flux),
        Some(false),
        "its manager is back in the registry"
    );
    stop(&drive);
    assert!(!state::is_active(&drive.volume_id));
}
