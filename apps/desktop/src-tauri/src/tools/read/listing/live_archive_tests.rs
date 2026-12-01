//! `list_dir`'s live read inside an archive: the pane's archive-aware resolve
//! serves it, the privacy gate still guards the archive's own path first, and an
//! archive inside an archive answers `notAFolder`.
//!
//! Unix only: `gate_local`'s link walk starts at `/`, so on Windows it places no
//! `C:/…` folder (#1411).
#![cfg(unix)]

use std::io::Write;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use cmdr_fs::volume::Volume;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use super::live::{GatePolicy, LIVE_READ, LiveRoute};
use super::*;
use crate::file_system::volume::manager::VolumeManager;
use crate::location::resolve::{IndexSources, VolumeFact, VolumeFacts, resolve};
use crate::test_support::{TestDir, native_app_path};
use crate::tools::resources::volumes::VolumeKind;

const VOLUME_ID: &str = "lan";

/// Writes a real zip to `path`. A `name` ending in `/` becomes a directory entry.
fn build_zip(path: &Path, entries: &[(&str, &[u8])]) {
    use zip::write::SimpleFileOptions;
    let file = std::fs::File::create(path).expect("create zip");
    let mut writer = zip::ZipWriter::new(file);
    let opts = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, content) in entries {
        if let Some(dir) = name.strip_suffix('/') {
            writer.add_directory(dir, opts).expect("add dir");
        } else {
            writer.start_file(*name, opts).expect("start file");
            writer.write_all(content).expect("write entry");
        }
    }
    writer.finish().expect("finish zip");
}

/// A folder holding `release.zip` (a `docs/` folder, a file, and a nested zip)
/// under `guarded/`, so a policy can guard the archive's own path.
fn folder_with_release_zip(label: &str) -> TestDir {
    let dir = TestDir::new(label);
    std::fs::create_dir_all(dir.join("guarded")).expect("dir");
    build_zip(
        &dir.join("guarded/release.zip"),
        &[
            ("docs/", b""),
            ("docs/guide.md", b"# Guide"),
            ("readme.txt", b"hello"),
            ("inner.zip", b"PK\x03\x04not-a-real-archive-body"),
        ],
    );
    dir
}

fn facts_for(root: &str) -> VolumeFacts {
    VolumeFacts {
        volumes: vec![VolumeFact {
            id: VOLUME_ID.to_string(),
            name: "testshare on testnas".to_string(),
            kind: VolumeKind::Smb,
            root: root.to_string(),
            live: true,
            connection_state: None,
            earlier_roots: Vec::new(),
            index: IndexSources::none(VOLUME_ID),
            share: None,
        }],
        mount_areas: Vec::new(),
    }
}

fn unindexed() -> VolumeView {
    VolumeView {
        enabled: false,
        freshness: None,
        block: VolumeBlock::new(VOLUME_ID.to_string(), None),
        walked_roots: Vec::new(),
        reach: IndexReach::Connected,
    }
}

fn open_policy() -> GatePolicy {
    GatePolicy {
        fda_pending: false,
        is_protected: |_| false,
        denial_is_privacy: |_| false,
    }
}

/// The pane's resolve over a registry of its own holding `volume`, flagging
/// `asked` when anything routes.
fn routes_through(volume: Arc<dyn Volume>, asked: Arc<AtomicBool>) -> LiveRoute {
    let manager = Arc::new(VolumeManager::new());
    manager.register(VOLUME_ID, volume);
    Arc::new(move |volume_id, path| {
        asked.store(true, Ordering::SeqCst);
        let manager = Arc::clone(&manager);
        Box::pin(async move { manager.resolve_to_list(&volume_id, &path).await })
    })
}

/// One `list_dir` live read of `path` (under `dir`) under `policy`, plus whether
/// anything was routed.
async fn list(dir: &TestDir, path: &str, policy: GatePolicy) -> (Value, bool) {
    let root = native_app_path(dir).as_str().to_string();
    let facts = facts_for(&root);
    let resolved = resolve(
        &facts,
        &LocationInput {
            volume_id: Some(VOLUME_ID.to_string()),
            path: format!("{root}/{path}"),
        },
    )
    .expect("resolves");
    let volume: Arc<dyn Volume> = Arc::new(cmdr_local::LocalVolume::local_folder(
        "testshare",
        &**dir,
        crate::volume_host::host(),
    ));
    let asked = Arc::new(AtomicBool::new(false));
    let answer = answer_live(LiveAsk {
        resolved: &resolved,
        facts: &facts,
        opts: &ListOptions::default(),
        view: &unindexed(),
        volume: Some(Arc::clone(&volume)),
        route: routes_through(volume, Arc::clone(&asked)),
        cancel: &CancellationToken::new(),
        cfg: LIVE_READ,
        policy,
    })
    .await
    .expect("answers");
    (answer, asked.load(Ordering::SeqCst))
}

fn names(answer: &Value) -> Vec<&str> {
    answer["children"]
        .as_array()
        .unwrap_or_else(|| panic!("children in {answer}"))
        .iter()
        .filter_map(|c| c["name"].as_str())
        .collect()
}

#[tokio::test]
async fn a_zip_root_lists_its_entries_and_says_they_come_from_an_archive() {
    let dir = folder_with_release_zip("live-archive-root");
    let (answer, _) = list(&dir, "guarded/release.zip", open_policy()).await;

    assert_eq!(names(&answer), ["docs", "inner.zip", "readme.txt"], "{answer}");
    assert_eq!(answer["coverage"]["source"], "archive");
    assert_eq!(answer["coverage"]["authoritative"], true);
    assert!(
        answer["coverage"]["note"]
            .as_str()
            .is_some_and(|note| note.contains("archive")),
        "{answer}"
    );
    let root = native_app_path(&dir).as_str().to_string();
    assert_eq!(
        answer["location"],
        json!({ "volumeId": VOLUME_ID, "path": format!("{root}/guarded/release.zip") })
    );
}

#[tokio::test]
async fn a_folder_inside_a_zip_lists_its_entries() {
    let dir = folder_with_release_zip("live-archive-sub");
    let (answer, _) = list(&dir, "guarded/release.zip/docs", open_policy()).await;

    assert_eq!(names(&answer), ["guide.md"], "{answer}");
    assert_eq!(answer["children"][0]["size"], 7);
    assert_eq!(answer["coverage"]["source"], "archive");
}

#[tokio::test]
async fn the_privacy_gate_refuses_a_guarded_archive_before_anything_reads_it() {
    let dir = folder_with_release_zip("live-archive-gated");
    let guarded = GatePolicy {
        fda_pending: true,
        is_protected: |place| place.ends_with("guarded"),
        denial_is_privacy: |_| false,
    };
    let (answer, routed) = list(&dir, "guarded/release.zip/docs", guarded).await;

    assert_eq!(answer["miss"], "needsDiskAccess", "{answer}");
    assert!(!routed, "the resolve stats and sniffs the archive, so it must not run");
}

#[tokio::test]
async fn an_archive_inside_an_archive_is_not_a_folder_and_names_the_issue() {
    let dir = folder_with_release_zip("live-archive-nested");
    let (answer, _) = list(&dir, "guarded/release.zip/inner.zip", open_policy()).await;

    assert_eq!(answer["miss"], "notAFolder", "{answer}");
    assert!(
        answer["detail"].as_str().is_some_and(|detail| detail.contains("#1549")),
        "{answer}"
    );
}

#[tokio::test]
async fn a_file_inside_a_zip_is_not_a_folder() {
    let dir = folder_with_release_zip("live-archive-file");
    let (answer, _) = list(&dir, "guarded/release.zip/readme.txt", open_policy()).await;

    assert_eq!(answer["miss"], "notAFolder", "{answer}");
}

/// An archive on a hung share can't be confirmed or ruled out, so the read is a
/// volume not answering, ❌ never a plain folder read off a guess.
#[tokio::test]
async fn an_archive_the_resolve_couldnt_decide_is_unreachable() {
    use cmdr_fs::volume::{ResolvedVolume, RoutedKind};

    let dir = folder_with_release_zip("live-archive-undecided");
    let root = native_app_path(&dir).as_str().to_string();
    let facts = facts_for(&root);
    let resolved = resolve(
        &facts,
        &LocationInput {
            volume_id: Some(VOLUME_ID.to_string()),
            path: format!("{root}/guarded/release.zip/docs"),
        },
    )
    .expect("resolves");
    let volume: Arc<dyn Volume> = Arc::new(cmdr_local::LocalVolume::local_folder(
        "testshare",
        &*dir,
        crate::volume_host::host(),
    ));
    let parent = Arc::clone(&volume);
    let undecided: LiveRoute = Arc::new(move |_, path| {
        let parent = Arc::clone(&parent);
        Box::pin(async move { ResolvedVolume::undecided(Some(parent), &path, RoutedKind::Archive) })
    });
    let answer = answer_live(LiveAsk {
        resolved: &resolved,
        facts: &facts,
        opts: &ListOptions::default(),
        view: &unindexed(),
        volume: Some(volume),
        route: undecided,
        cancel: &CancellationToken::new(),
        cfg: LIVE_READ,
        policy: open_policy(),
    })
    .await
    .expect("answers");

    assert_eq!(answer["miss"], "unreachable", "{answer}");
}
