//! A first index in the middle of its run: what a window that reloads there is told
//! (the same ground and counters the events it missed carried), and stopping it there.

use std::sync::{Arc, Mutex};

use cmdr_fs::ignore_poison::IgnorePoison;
use cmdr_fs::testing::test_volume_id;
use cmdr_fs::volume::VolumeId;

use super::*;
use crate::indexing::events::{EventSink, IndexEvent, IndexStatusResponse, RecordingSink};

/// Asks for the drive's status, the way a reloading window does, as each walk starts
/// and as it ends.
struct AsksAroundEveryWalk {
    volume_id: VolumeId,
    recorder: Arc<RecordingSink>,
    /// Each walk's own roots, and the status at its start and its end.
    asked: Mutex<Vec<(&'static str, Vec<String>, IndexStatusResponse)>>,
}

impl EventSink for AsksAroundEveryWalk {
    fn emit(&self, event: IndexEvent) {
        let walk = match &event {
            IndexEvent::CoverageBranchStarted { volume_id, roots } if *volume_id == self.volume_id => {
                Some(("start", roots.clone()))
            }
            IndexEvent::CoverageBranchEnded { volume_id, roots } if *volume_id == self.volume_id => {
                Some(("end", roots.clone()))
            }
            _ => None,
        };
        self.recorder.emit(event);
        if let Some((when, roots)) = walk {
            let status = crate::indexing::read::queries::get_status(&self.volume_id).expect("the drive's status");
            self.asked.lock_ignore_poison().push((when, roots, status));
        }
    }
}

#[test]
fn the_status_names_the_ground_under_the_walk_and_counts_what_it_found() {
    let volume_id = test_volume_id("phased-status-mid-run");
    let recorder = Arc::new(RecordingSink::new());
    let asks = Arc::new(AsksAroundEveryWalk {
        volume_id: volume_id.clone(),
        recorder: Arc::clone(&recorder),
        asked: Mutex::new(Vec::new()),
    });
    let drive = Drive::assembled(
        volume_id,
        |root| {
            std::fs::create_dir_all(root.join("a/inner")).expect("dirs");
            std::fs::write(root.join("a/inner/file.txt"), "12345").expect("file");
        },
        |_, _| {},
        &[],
        true,
        Arc::clone(&asks) as Arc<dyn EventSink>,
        recorder,
        crate::indexing::host::policy::FakeHostPolicy::shared(),
    );
    drive.start();
    drive.wait_for_the_machine();

    let asked = asks.asked.lock_ignore_poison();
    assert!(!asked.is_empty(), "precondition: something was walked");
    for (when, roots, status) in asked.iter() {
        assert!(
            status.scanning && status.covered_in_phases,
            "at the {when} of {roots:?}"
        );
        let under_the_walk: &[String] = if *when == "start" { roots } else { &[] };
        assert_eq!(status.walked_roots, under_the_walk, "at the {when} of {roots:?}");
    }
    let (_, _, last) = asked.last().expect("a walk");
    assert!(last.dirs_found >= 1, "the folder inside: {last:?}");
    assert!(last.entries_scanned > last.dirs_found, "and the file in it: {last:?}");
}

/// Stops the drive's scan as its first walk starts, the way the menu's "Stop" does.
struct StopsAtTheFirstWalk {
    volume_id: VolumeId,
    recorder: Arc<RecordingSink>,
    stopped: std::sync::atomic::AtomicBool,
}

impl EventSink for StopsAtTheFirstWalk {
    fn emit(&self, event: IndexEvent) {
        let walking =
            matches!(&event, IndexEvent::CoverageBranchStarted { volume_id, .. } if *volume_id == self.volume_id);
        self.recorder.emit(event);
        if walking && !self.stopped.swap(true, Ordering::Relaxed) {
            crate::indexing::lifecycle::state::stop_scan(&self.volume_id).expect("the scan stops");
        }
    }
}

/// Stopping means stopping: the folders not reached yet stay unread, and the drive isn't
/// called done.
#[test]
fn stopping_a_first_index_leaves_the_rest_of_the_drive_alone() {
    let volume_id = test_volume_id("phased-stop-mid-run");
    let recorder = Arc::new(RecordingSink::new());
    let stops = Arc::new(StopsAtTheFirstWalk {
        volume_id: volume_id.clone(),
        recorder: Arc::clone(&recorder),
        stopped: Default::default(),
    });
    let drive = Drive::assembled(
        volume_id,
        |root| {
            for name in ["a", "b", "c"] {
                std::fs::create_dir_all(root.join(name).join("inner")).expect("dirs");
            }
        },
        |_, _| {},
        &[],
        true,
        Arc::clone(&stops) as Arc<dyn EventSink>,
        recorder,
        crate::indexing::host::policy::FakeHostPolicy::shared(),
    );
    drive.start();
    drive.wait_for_the_machine();

    assert_eq!(drive.walked_branches().len(), 1, "no walk after the stop");
    assert_eq!(drive.meta("scan_completed_at"), None);
    assert!(!drive.frontier(&drive.path("")).is_empty(), "the rest is still to walk");
}
