//! Two folders of one cloud provider, of which neither names an account (#2521): `OneDrive` beside
//! `OneDrive-Personal`, an old client's leftover beside the new one. What's asked of the second one
//! happens there, and the first one never hears of it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use cmdr_fs::app_path::AppPath;
use cmdr_fs::cloud_provider::{CLOUD_STORAGE_SUBPATH, drives_in, locate_on_disk};
use cmdr_fs::ignore_poison::IgnorePoison;
use cmdr_fs::testing::{TestDir, test_volume_id};
use cmdr_fs::volume::{InMemoryVolume, Volume};
use cmdr_operation_log::rollback::VolumeLookup as _;
use cmdr_operation_log::types::Initiator;

use crate::event_sinks::CollectorEventSink;
use crate::testing::app_path_of;
use crate::types::{ConflictResolution, WriteOperationConfig};
use crate::undo_test_support::{Journaled, Route};

/// Pairs whose names both name only the provider.
const TWINS: [[&str; 2]; 3] = [
    ["OneDrive", "OneDrive-Personal"],
    ["Dropbox", "Dropbox (Old)"],
    ["Box", "Box-Box"],
];

/// A home folder with both of a pair, registered as a discovery does it: the first folder to come
/// with an ID keeps it.
struct Twins {
    rig: Journaled,
    home: TestDir,
    /// As they registered.
    roots: Vec<PathBuf>,
}

impl Twins {
    fn new(names: [&str; 2]) -> Self {
        let rig = Journaled::new();
        let home = TestDir::new("cloud-twins");
        for name in names {
            let root = home.join(CLOUD_STORAGE_SUBPATH).join(name);
            std::fs::create_dir_all(&root).expect("a provider's folder");
            std::fs::write(root.join("mine.txt"), name).expect("a file");
        }
        let roots = drives_in(&home).into_iter().map(|found| {
            let id = found.drive.volume_id();
            if rig.engine.volumes().get(&id).is_none() {
                let host = crate::host::testing::pane_order_host();
                let volume = cmdr_local::LocalVolume::local_folder(found.drive.name(), found.root.clone(), host);
                rig.engine.volumes().register(&id, Arc::new(volume));
            }
            found.root
        });
        let roots: Vec<_> = roots.collect();
        assert_eq!(roots.len(), 2, "both are drives");
        Self { rig, home, roots }
    }

    /// The ID the app asks a path of these folders by.
    fn id_at(&self, path: &Path) -> &'static str {
        let found = locate_on_disk(&self.home, path).expect("a cloud drive's path");
        found.drive.volume_id().to_string().leak()
    }
}

/// Every file at or under `root`, by its path there.
fn files(root: &Path) -> BTreeMap<PathBuf, String> {
    let mut found = BTreeMap::new();
    let mut folders = vec![root.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).expect("a listing") {
            let path = entry.expect("an entry").path();
            if path.is_dir() {
                folders.push(path);
            } else {
                let rel = path.strip_prefix(root).expect("below it").to_path_buf();
                found.insert(rel, std::fs::read_to_string(&path).expect("text"));
            }
        }
    }
    found
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn each_twin_lists_its_own_files() {
    for names in TWINS {
        let twins = Twins::new(names);
        for root in &twins.roots {
            let id = test_volume_id(twins.id_at(root));
            let volume = twins.rig.engine.volumes().get(&id).expect("registered");
            std::fs::write(root.join("only here.txt"), "").expect("a file");

            let listed = volume.list_directory(&app_path_of(root), None).await;

            let listed = listed.unwrap_or_else(|e| panic!("{} lists: {e}", root.display()));
            assert!(
                listed.iter().any(|entry| entry.name.wire() == "only here.txt"),
                "{names:?}"
            );
            std::fs::remove_file(root.join("only here.txt")).expect("tidy up");
        }
    }
}

/// From a server and from this computer's disk, into a folder that isn't there yet.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_copy_into_a_twin_lands_there_alone() {
    for names in TWINS {
        for into in 0..2 {
            for from in ["nas", "root"] {
                let what = format!("{names:?}, into {into}, from {from}");
                let twins = Twins::new(names);
                let (target, other) = (&twins.roots[into], &twins.roots[1 - into]);
                let untouched = files(other);
                let source = if from == "nas" {
                    let nas = InMemoryVolume::new("NAS").with_space_info(1_000_000, 1_000_000);
                    let path = AppPath::from_normalized("/new.txt").expect("canonical");
                    nas.create_file(path, b"new").await.expect("a file");
                    twins
                        .rig
                        .engine
                        .volumes()
                        .register(&test_volume_id("nas"), Arc::new(nas));
                    path.to_owned()
                } else {
                    std::fs::write(twins.home.join("new.txt"), "new").expect("a file");
                    app_path_of(&twins.home.join("new.txt"))
                };
                let route = Route {
                    is_move: false,
                    from,
                    to: twins.id_at(target),
                };

                twins
                    .rig
                    .transfer(
                        route,
                        vec![source],
                        &app_path_of(&target.join("made for it")),
                        ConflictResolution::Skip,
                        Arc::clone(&twins.rig.events) as _,
                    )
                    .await;

                assert_eq!(files(other), untouched, "{what}: the other one has nothing of it");
                let landed = files(target);
                assert_eq!(
                    landed.get(Path::new("made for it/new.txt")).map(String::as_str),
                    Some("new"),
                    "{what}: {landed:?}"
                );
            }
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_delete_from_a_twin_takes_its_own_file() {
    for names in TWINS {
        for from in 0..2 {
            let what = format!("{names:?}, from {from}");
            let twins = Twins::new(names);
            let (target, other) = (&twins.roots[from], &twins.roots[1 - from]);
            let untouched = files(other);
            let events = Arc::new(CollectorEventSink::new());

            let started = twins
                .rig
                .engine
                .delete_files_start(
                    Arc::clone(&events) as _,
                    vec![app_path_of(&target.join("mine.txt"))],
                    WriteOperationConfig::default(),
                    Some(test_volume_id(twins.id_at(target))),
                    Initiator::User,
                    None,
                )
                .await;
            started.unwrap_or_else(|e| panic!("{what}: {e:?}"));
            cmdr_fs::testing::wait_until_async(Duration::from_secs(5), "the delete settles", || {
                !events.settled.lock_ignore_poison().is_empty()
            })
            .await;

            assert_eq!(files(other), untouched, "{what}: the other one keeps its files");
            assert_eq!(files(target), BTreeMap::new(), "{what}: its own went");
        }
    }
}
