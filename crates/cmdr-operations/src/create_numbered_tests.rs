//! What a pasted file's name shows when its upload doesn't end well: nothing, or somebody
//! else's file, ❌ never the start of the pasted one.

use super::*;
use crate::testing::TestOperations;
use cmdr_fs::app_path;
use cmdr_fs::testing::test_volume_id;
use cmdr_fs::volume::{BackendKind, InMemoryVolume, Volume};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

const PASTED: &[u8] = b"a screenshot, whole";

/// A server whose next upload `on_upload` meddles with.
struct Server {
    inner: Arc<dyn Volume>,
    on_upload: OnUpload,
    met: AtomicBool,
}

#[derive(Clone, Copy, PartialEq)]
enum OnUpload {
    /// The connection drops half-way, so nothing can be tidied up either.
    Drops,
    /// Somebody else saves a `pasted.png` meanwhile.
    NameTaken,
    Nothing,
}

crate::forward_volume_methods!(impl Volume for Server, inner => every_other_method {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn create_file<'a>(
        &'a self,
        path: &'a AppPath,
        content: &'a [u8],
    ) -> std::pin::Pin<Box<dyn Future<Output = Result<(), VolumeError>> + Send + 'a>> {
        Box::pin(async move {
            let first = !self.met.swap(true, Ordering::SeqCst);
            match self.on_upload {
                OnUpload::Drops => {
                    self.inner.create_file(path, &content[..content.len() / 2]).await?;
                    Err(VolumeError::ConnectionTimeout("the share went away".into()))
                }
                OnUpload::NameTaken if first => {
                    self.inner.create_file(path, content).await?;
                    self.inner.create_file(app_path!("/inbox/pasted.png"), b"theirs").await
                }
                _ => self.inner.create_file(path, content).await,
            }
        })
    }

    fn delete<'a>(
        &'a self,
        path: &'a AppPath,
    ) -> std::pin::Pin<Box<dyn Future<Output = Result<(), VolumeError>> + Send + 'a>> {
        Box::pin(async move {
            match self.on_upload {
                OnUpload::Drops => Err(VolumeError::ConnectionTimeout("the share went away".into())),
                _ => self.inner.delete(path).await,
            }
        })
    }
});

/// Pastes [`PASTED`] into `/inbox` of `store` behind a [`Server`], and says what it answered and
/// what the folder holds, by name.
async fn paste(store: InMemoryVolume, on_upload: OnUpload) -> (Result<String, MutationError>, Vec<(String, Vec<u8>)>) {
    let engine = TestOperations::new();
    let store: Arc<dyn Volume> = Arc::new(store);
    store.create_directory(app_path!("/inbox")).await.expect("the folder");
    let server = Server {
        inner: Arc::clone(&store),
        on_upload,
        met: AtomicBool::new(false),
    };
    engine
        .volumes()
        .register(&test_volume_id("paste-server"), Arc::new(server));

    let pasted = engine
        .create_numbered_file(
            Some(test_volume_id("paste-server")),
            app_path!("/inbox"),
            "pasted",
            "png",
            PASTED,
            Initiator::User,
        )
        .await;

    let mut held = Vec::new();
    for entry in store.list_directory(app_path!("/inbox"), None).await.expect("lists") {
        let mut stream = store.open_read_stream(&entry.path).await.expect("opens");
        let mut bytes = Vec::new();
        while let Some(chunk) = stream.next_chunk().await {
            bytes.extend(chunk.expect("reads"));
        }
        held.push((entry.name.wire().into_owned(), bytes));
    }
    held.sort();
    (pasted, held)
}

fn a_server() -> InMemoryVolume {
    InMemoryVolume::new("Server").with_backend_kind(BackendKind::Sftp)
}

#[tokio::test]
async fn a_paste_the_connection_cuts_off_leaves_nothing_under_the_real_name() {
    let (pasted, held) = paste(a_server(), OnUpload::Drops).await;

    assert!(matches!(pasted, Err(MutationError::Volume { .. })), "{pasted:?}");
    // The server took no delete, so our scratch file is there for the next clean-up.
    assert!(
        held.iter()
            .all(|(name, _)| cmdr_fs::staging::is_staging_temp_name(name)),
        "{held:?}"
    );
}

/// The server goes away as the paste's scratch file takes its name, and comes back: the scratch file goes
/// then, ❌ not only at the next launch.
#[tokio::test(start_paused = true)]
async fn a_paste_cut_off_at_its_rename_leaves_no_scratch_file_once_the_server_is_back() {
    use crate::transfer::outage_volume_test_support::{OutageVolume, RenameDrop};

    let engine = TestOperations::new();
    let store = Arc::new(a_server());
    store.create_directory(app_path!("/inbox")).await.expect("the folder");
    let server = OutageVolume::wrap(Arc::clone(&store), "paste-rename-drop");
    server.drop_at_rename(0, RenameDrop::BeforeTheServerSeesIt);
    let id = test_volume_id("paste-rename-drop");
    engine.volumes().register(&id, Arc::clone(&server) as Arc<dyn Volume>);

    let pasted = engine
        .create_numbered_file(Some(id), app_path!("/inbox"), "pasted", "png", PASTED, Initiator::User)
        .await;

    assert!(matches!(pasted, Err(MutationError::Volume { .. })), "{pasted:?}");
    server.become_reachable();
    engine.leftover_cleanups_settled().await;
    let left = store.list_directory(app_path!("/inbox"), None).await.expect("lists");
    assert!(left.is_empty(), "{left:?}");
}

#[tokio::test]
async fn a_name_taken_while_the_paste_uploads_keeps_its_file() {
    let (pasted, held) = paste(a_server(), OnUpload::NameTaken).await;

    assert_eq!(pasted.expect("lands beside it"), "pasted (1).png");
    assert_eq!(
        held,
        [
            ("pasted (1).png".to_string(), PASTED.to_vec()),
            ("pasted.png".to_string(), b"theirs".to_vec()),
        ]
    );
}

#[tokio::test]
async fn a_server_that_cant_rename_still_takes_a_paste() {
    let store = a_server().with_rename_failing(VolumeError::NotSupported);
    let (pasted, held) = paste(store, OnUpload::Nothing).await;

    assert_eq!(pasted.expect("lands"), "pasted.png");
    assert_eq!(held, [("pasted.png".to_string(), PASTED.to_vec())]);
}
