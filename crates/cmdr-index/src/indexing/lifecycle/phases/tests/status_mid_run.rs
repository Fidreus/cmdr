//! A first index in the middle of its run: what a window that reloads there is told
//! (the same ground and counters the events it missed carried), and stopping it there.

use std::sync::{Arc, Mutex};

use cmdr_fs::ignore_poison::IgnorePoison;
use cmdr_fs::testing::test_volume_id;
use cmdr_fs::volume::VolumeId;

use super::*;
use crate::indexing::events::{
    ActivityPhase, EventSink, IndexEvent, IndexEventKind, IndexStatusResponse, RecordingSink,
};
use crate::indexing::host::volumes::{FakeVolumeProvider, MountIdentity};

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
    let idles = activity(&drive)
        .iter()
        .filter(|phase| **phase == ActivityPhase::Idle)
        .count();
    assert_eq!(
        idles, 1,
        "the stop said idle, and the machine it ended doesn't say it again (#2085)"
    );
}

/// The phases of activity this drive reported, in order.
fn activity(drive: &Drive) -> Vec<ActivityPhase> {
    drive
        .events
        .events()
        .into_iter()
        .filter_map(|event| match event {
            IndexEvent::PhaseChanged { volume_id, phase } if volume_id == drive.volume_id => Some(phase),
            _ => None,
        })
        .collect()
}

/// A finished run says it's idle, or its last step reads as running for good.
#[test]
fn a_finished_run_ends_idle() {
    let drive = Drive::new(
        test_volume_id("phased-ends-idle"),
        |root| std::fs::create_dir_all(root.join("a")).expect("dirs"),
        &[],
    );
    drive.start();
    drive.wait_for_the_machine();
    assert_eq!(activity(&drive).last(), Some(&ActivityPhase::Idle));
}

/// Takes the drive away, mount and folder, as the run announces its first phase: a
/// stick pulled before anything was read from it.
struct TakesTheDriveAway {
    volume_id: VolumeId,
    recorder: Arc<RecordingSink>,
    drive: Mutex<Option<(Arc<FakeVolumeProvider>, PathBuf)>>,
}

impl EventSink for TakesTheDriveAway {
    fn emit(&self, event: IndexEvent) {
        let announced =
            matches!(&event, IndexEvent::CoveragePhaseStarted { volume_id, .. } if *volume_id == self.volume_id);
        self.recorder.emit(event);
        if announced && let Some((volumes, root)) = self.drive.lock_ignore_poison().take() {
            volumes.mark_unmounted(&root);
            cmdr_fs::dir_read::remove_dir_all(root).expect("take the drive away");
        }
    }
}

/// A drive that goes away mid-run says its scan ended, or its row waits for a walk that
/// isn't coming.
#[test]
fn a_drive_that_goes_away_mid_run_reports_the_scan_aborted() {
    let volume_id = test_volume_id("phased-goes-away");
    let recorder = Arc::new(RecordingSink::new());
    let takes = Arc::new(TakesTheDriveAway {
        volume_id: volume_id.clone(),
        recorder: Arc::clone(&recorder),
        drive: Mutex::new(None),
    });
    let drive = Drive::assembled(
        volume_id,
        |root| std::fs::create_dir_all(root.join("a/inner")).expect("dirs"),
        |_, _| {},
        &[],
        true,
        Arc::clone(&takes) as Arc<dyn EventSink>,
        recorder,
        crate::indexing::host::policy::FakeHostPolicy::shared(),
    );
    drive
        .volumes
        .mount(drive.tree.path(), MountIdentity::from_raw(0x0100_0056));
    *takes.drive.lock_ignore_poison() = Some((Arc::clone(&drive.volumes), drive.tree.path().to_path_buf()));
    drive.start();
    drive.wait_for_the_machine();

    let kinds = drive.events.kinds_for(&drive.volume_id);
    assert!(kinds.contains(&IndexEventKind::ScanAborted), "{kinds:?}");
    assert_eq!(drive.meta("scan_completed_at"), None);
}
