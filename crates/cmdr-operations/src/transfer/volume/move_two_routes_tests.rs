//! A move whose destination is the source's own folder, reached another way: a share Finder
//! mounted beside Cmdr's own connection to it, or two connections to one server. To the engine
//! that's two volumes, so nothing but the server's own answer shows it's one file.

use super::test_support::{make_state, make_volumes};
use super::*;
use crate::event_sinks::CollectorEventSink;
use crate::testing::TestOperations;
use crate::types::ConflictResolution;
use cmdr_fs::app_path;
use cmdr_fs::volume::InMemoryVolume;

/// The same tree under a second volume.
struct SecondRoute {
    inner: Arc<dyn Volume>,
}

crate::forward_volume_methods!(impl Volume for SecondRoute, inner => every_other_method {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
});

async fn read(volume: &Arc<dyn Volume>, path: &AppPath) -> Option<Vec<u8>> {
    let mut stream = volume.open_read_stream(path).await.ok()?;
    let mut bytes = Vec::new();
    while let Some(chunk) = stream.next_chunk().await {
        bytes.extend(chunk.expect("an in-memory read"));
    }
    Some(bytes)
}

/// `/docs` holding a file, a folder with a file in it, and an empty folder.
async fn docs() -> Arc<dyn Volume> {
    let share: Arc<dyn Volume> = Arc::new(InMemoryVolume::new("share").with_space_info(10_000_000, 10_000_000));
    share.create_directory(app_path!("/docs")).await.unwrap();
    share
        .create_file(app_path!("/docs/a.txt"), b"the only copy")
        .await
        .unwrap();
    share.create_directory(app_path!("/docs/album")).await.unwrap();
    share
        .create_file(app_path!("/docs/album/b.txt"), b"another one")
        .await
        .unwrap();
    share.create_directory(app_path!("/docs/empty")).await.unwrap();
    share
}

/// ❗ Whatever a clash is answered with, a cut pasted where it already is moves nothing: the
/// "copy" there IS the original, so removing the original would remove the only one.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_move_onto_itself_by_another_route_keeps_every_original() {
    for policy in [
        ConflictResolution::Overwrite,
        ConflictResolution::OverwriteOlder,
        ConflictResolution::OverwriteSmaller,
        ConflictResolution::Rename,
        ConflictResolution::Skip,
        ConflictResolution::Stop,
    ] {
        let engine = TestOperations::new();
        let share = docs().await;
        let route: Arc<dyn Volume> = Arc::new(SecondRoute {
            inner: Arc::clone(&share),
        });

        let events = Arc::new(CollectorEventSink::new());
        let moved = move_volumes_with_progress(
            Arc::clone(&events) as Arc<dyn OperationEventSink>,
            &OperationId::from_wire("op-two-routes"),
            &make_state(&engine),
            Arc::clone(&share),
            &[
                app_path!("/docs/a.txt").to_owned(),
                app_path!("/docs/album").to_owned(),
                app_path!("/docs/empty").to_owned(),
            ],
            route,
            app_path!("/docs"),
            &VolumeCopyConfig {
                conflict_resolution: policy,
                ..VolumeCopyConfig::default()
            },
        )
        .await;

        assert!(moved.is_ok(), "{policy:?}: {moved:?}");
        assert!(
            events.conflicts.lock().unwrap().is_empty(),
            "{policy:?}: there's nothing to ask about"
        );
        assert_eq!(
            read(&share, app_path!("/docs/a.txt")).await.as_deref(),
            Some(&b"the only copy"[..]),
            "{policy:?}"
        );
        assert_eq!(
            read(&share, app_path!("/docs/album/b.txt")).await.as_deref(),
            Some(&b"another one"[..]),
            "{policy:?}"
        );
        assert!(
            share.exists(app_path!("/docs/empty")).await,
            "{policy:?}: an empty folder is somebody's too"
        );
        let mut names: Vec<_> = share
            .list_directory(app_path!("/docs"), None)
            .await
            .unwrap()
            .into_iter()
            .map(|e| e.name.wire().into_owned())
            .collect();
        names.sort();
        assert_eq!(
            names,
            ["a.txt", "album", "empty"],
            "{policy:?}: nothing is added, no probe stays"
        );
    }
}

/// The control: a same-named file on another server is another file, and the move replaces it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_move_onto_another_file_of_the_same_name_still_replaces_it() {
    let engine = TestOperations::new();
    let (source, dest) = make_volumes();
    source.create_file(app_path!("/a.txt"), b"same size").await.unwrap();
    dest.create_file(app_path!("/a.txt"), b"SAME SIZE").await.unwrap();

    move_volumes_with_progress(
        Arc::new(CollectorEventSink::new()),
        &OperationId::from_wire("op-two-places"),
        &make_state(&engine),
        Arc::clone(&source),
        &[app_path!("/a.txt").to_owned()],
        Arc::clone(&dest),
        app_path!("/"),
        &VolumeCopyConfig {
            conflict_resolution: ConflictResolution::Overwrite,
            ..VolumeCopyConfig::default()
        },
    )
    .await
    .expect("the move lands");

    assert_eq!(
        read(&dest, app_path!("/a.txt")).await.as_deref(),
        Some(&b"same size"[..])
    );
    assert!(!source.exists(app_path!("/a.txt")).await, "the original went");
    assert_eq!(dest.list_directory(app_path!("/"), None).await.unwrap().len(), 1);
}
