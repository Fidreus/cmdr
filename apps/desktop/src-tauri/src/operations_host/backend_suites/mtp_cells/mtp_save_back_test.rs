//! A phone's file edited in the person's own app, saved back over MTP to a virtual device.
//!
//! MTP can't replace a file, so each landing is two renames and a delete. ❗ What matters here is
//! what's on the phone when the cable goes between them: the old file or the new one, whole.

use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use cmdr_fs::app_path::{AppPath, AppPathBuf};
use cmdr_fs::entry::FileEntry;
use cmdr_fs::testing::wait_until_async;
use cmdr_fs::volume::{
    BackendKind, CancellationToken, EntryKind, Flushed, FolderTwins, FoldersGo, ListingProgress, NodeIdentity,
    RealPath, StreamLength, StreamWriteProgress, StreamWritten, Volume, VolumeError, VolumeId, VolumeReadStream,
    WriteMode,
};
use cmdr_mtp::{DeviceWatch, MtpDisconnectReason, MtpVolume};
use cmdr_operations::{OriginalLook, SaveOutcome, SaveProgress};

use super::super::network_save_back_test_support::{
    ORIGINAL, SaveSession, a_cancel_mid_upload_leaves_the_file_alone, a_file_changed_meanwhile_stays, landed,
    put_a_zip, saves_into_a_zip_land, saves_land_one_after_another,
};
use super::super::network_transfer_test_support::self_describing_bytes;
use crate::mtp::connection_manager;
use crate::mtp::test_support::{ConnectedDevice, connect_virtual_device, device_lock, teardown, volume_for};
use crate::volume_registry::get_volume_manager;

const FOLDER: &str = "/Edits";

fn id_of(device: &ConnectedDevice) -> VolumeId {
    cmdr_fs::volume::mtp_ids::mtp_volume_id(&device.id, device.storage_id)
}

/// `site.conf` in a folder of its own on `volume`, which stands for the device's storage.
async fn session_on(device: &ConnectedDevice, volume: Arc<dyn Volume>, what: &str) -> SaveSession {
    volume
        .create_directory(AppPath::from_normalized(FOLDER).expect("a path"))
        .await
        .expect("the scratch folder");
    let id = id_of(device);
    get_volume_manager().register(&id, Arc::clone(&volume));
    SaveSession::new(volume, id, PathBuf::from(FOLDER), what).await
}

async fn session(device: &ConnectedDevice, what: &str) -> SaveSession {
    let volume = volume_for(device, None).await;
    assert!(volume.opens_by_working_copy());
    session_on(device, Arc::new(volume), what).await
}

/// What the phone itself holds in the folder.
fn on_the_phone(device: &ConnectedDevice) -> Vec<(String, Vec<u8>)> {
    let folder = device.root().join("internal").join(&FOLDER[1..]);
    let mut files: Vec<_> = cmdr_fs::dir_read::read_dir(folder)
        .expect("the folder")
        .map(|entry| entry.expect("a file"))
        // One the sweep took away since the listing isn't there.
        .filter_map(|entry| {
            let bytes = std::fs::read(entry.path()).ok()?;
            Some((entry.file_name().to_string_lossy().into_owned(), bytes))
        })
        .collect();
    files.sort();
    files
}

fn at_its_name(device: &ConnectedDevice) -> Option<Vec<u8>> {
    let path = device.root().join("internal").join(&FOLDER[1..]).join("site.conf");
    std::fs::read(path).ok()
}

async fn unplug(device_id: &str) {
    let _ = connection_manager()
        .disconnect(device_id, MtpDisconnectReason::Removed)
        .await; // unplugged already is unplugged
}

/// Plugged back in: the app's own wiring registers the storage again.
async fn plug_in(device: &ConnectedDevice) {
    connection_manager()
        .connect(&device.id, DeviceWatch::Off)
        .await
        .expect("the phone is back");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn virtual_mtp_saves_land_one_after_another() {
    let _guard = device_lock().await;
    let device = connect_virtual_device().await;
    saves_land_one_after_another(&session(&device, "mtp-save-back").await).await;
    assert_eq!(
        on_the_phone(&device).len(),
        1,
        "no aside and no temp on the phone either"
    );
    teardown(device).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn virtual_mtp_a_file_changed_meanwhile_stays() {
    let _guard = device_lock().await;
    let device = connect_virtual_device().await;
    a_file_changed_meanwhile_stays(&session(&device, "mtp-save-changed").await, false).await;
    teardown(device).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn virtual_mtp_saves_into_a_zip_land() {
    let _guard = device_lock().await;
    let device = connect_virtual_device().await;
    let session = session(&device, "mtp-save-zip").await;
    put_a_zip(&session).await;
    let edited = session.at("site.zip/site/site.conf");
    let resolved = get_volume_manager().resolve(&id_of(&device), &edited).await;
    let archive = resolved.volume.expect("the zip's volume");
    assert!(archive.routes_over_a_parent());
    saves_into_a_zip_land(&session, &*archive).await;
    teardown(device).await;
}

/// Saved by an app on the phone a moment after Cmdr listed the folder: the listing Cmdr
/// remembers still shows the old one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn virtual_mtp_a_save_on_the_phone_itself_stays() {
    let _guard = device_lock().await;
    let device = connect_virtual_device().await;
    let session = session(&device, "mtp-save-phone").await;
    let opened = session.look("site.conf").await;
    session.names().await;
    let file = device.root().join("internal").join(&FOLDER[1..]).join("site.conf");
    std::fs::write(&file, b"saved on the phone").expect("the phone saves");
    cmdr_mtp::virtual_device::rescan_virtual_device();

    let outcome = session.save("site.conf", b"mine", opened).await;

    assert!(matches!(outcome, SaveOutcome::OriginalChanged { .. }), "{outcome:?}");
    assert_eq!(
        on_the_phone(&device),
        [("site.conf".to_owned(), b"saved on the phone".to_vec())]
    );
    teardown(device).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn virtual_mtp_a_cancel_mid_upload_leaves_the_file_alone() {
    let _guard = device_lock().await;
    let device = connect_virtual_device().await;
    a_cancel_mid_upload_leaves_the_file_alone(&session(&device, "mtp-save-cancel").await).await;
    teardown(device).await;
}

/// The step the cable goes at, by the renames a landing makes: the original aside, then the new
/// file onto its name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pulled {
    MidUpload,
    BeforeRename(usize),
    AfterRename(usize),
}

/// The phone, whose cable goes at one step.
struct OnACable {
    phone: MtpVolume,
    device_id: String,
    pulled: Pulled,
    renames: AtomicUsize,
}

type Answer<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

impl Volume for OnACable {
    fn name(&self) -> &str {
        self.phone.name()
    }
    fn root(&self) -> &AppPath {
        self.phone.root()
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn backend_kind(&self) -> BackendKind {
        self.phone.backend_kind()
    }
    fn supports_local_fs_access(&self) -> bool {
        false
    }
    fn is_writable(&self) -> bool {
        true
    }
    fn links_land_last(&self) -> bool {
        self.phone.links_land_last()
    }
    fn unlisted_files(&self) -> usize {
        self.phone.unlisted_files()
    }
    fn create_directory_errors_on_existing_dir(&self) -> bool {
        self.phone.create_directory_errors_on_existing_dir()
    }
    fn stat_lists_the_parent(&self) -> bool {
        self.phone.stat_lists_the_parent()
    }
    fn tells_links_apart<'a>(&'a self) -> Answer<'a, Result<bool, VolumeError>> {
        self.phone.tells_links_apart()
    }
    fn listings_end_early<'a>(&'a self) -> Answer<'a, bool> {
        self.phone.listings_end_early()
    }
    fn resolved_path<'a>(&'a self, path: &'a AppPath) -> Answer<'a, RealPath> {
        self.phone.resolved_path(path)
    }
    fn unknown_length_files<'a>(&'a self, path: &'a AppPath) -> Answer<'a, usize> {
        self.phone.unknown_length_files(path)
    }
    fn flush_writes(&self) -> Answer<'_, Result<Flushed, VolumeError>> {
        self.phone.flush_writes()
    }
    fn list_directory<'a>(
        &'a self,
        path: &'a AppPath,
        on_progress: Option<&'a (dyn Fn(ListingProgress) + Sync)>,
    ) -> Answer<'a, Result<Vec<FileEntry>, VolumeError>> {
        self.phone.list_directory(path, on_progress)
    }
    fn get_metadata<'a>(&'a self, path: &'a AppPath) -> Answer<'a, Result<FileEntry, VolumeError>> {
        self.phone.get_metadata(path)
    }
    fn fresh_metadata<'a>(&'a self, path: &'a AppPath) -> Answer<'a, Result<FileEntry, VolumeError>> {
        self.phone.fresh_metadata(path)
    }
    fn entry_kind<'a>(&'a self, path: &'a AppPath) -> Answer<'a, Result<EntryKind, VolumeError>> {
        self.phone.entry_kind(path)
    }
    fn create_file<'a>(&'a self, path: &'a AppPath, content: &'a [u8]) -> Answer<'a, Result<(), VolumeError>> {
        self.phone.create_file(path, content)
    }
    fn create_directory<'a>(&'a self, path: &'a AppPath) -> Answer<'a, Result<(), VolumeError>> {
        self.phone.create_directory(path)
    }
    fn delete<'a>(&'a self, path: &'a AppPath) -> Answer<'a, Result<(), VolumeError>> {
        self.phone.delete(path)
    }
    fn delete_directory<'a>(
        &'a self,
        path: &'a AppPath,
        cancel: Option<&'a CancellationToken>,
    ) -> Answer<'a, Result<(), VolumeError>> {
        self.phone.delete_directory(path, cancel)
    }
    fn undecided_folder<'a>(
        &'a self,
        picked: &'a [AppPathBuf],
        go: FoldersGo,
    ) -> Answer<'a, Result<Option<FolderTwins>, VolumeError>> {
        self.phone.undecided_folder(picked, go)
    }
    fn node_identity<'a>(&'a self, path: &'a AppPath) -> Answer<'a, Result<Option<NodeIdentity>, VolumeError>> {
        self.phone.node_identity(path)
    }
    fn reached_node<'a>(&'a self, path: &'a AppPath) -> Answer<'a, Option<cmdr_fs::file_identity::FileId>> {
        self.phone.reached_node(path)
    }
    fn open_read_stream<'a>(&'a self, path: &'a AppPath) -> Answer<'a, Result<Box<dyn VolumeReadStream>, VolumeError>> {
        self.phone.open_read_stream(path)
    }
    fn write_from_stream<'a>(
        &'a self,
        dest: &'a AppPath,
        mode: WriteMode,
        length: StreamLength,
        stream: Box<dyn VolumeReadStream>,
        on_progress: &'a (dyn Fn(StreamWriteProgress) -> std::ops::ControlFlow<()> + Sync),
    ) -> Answer<'a, Result<StreamWritten, VolumeError>> {
        self.phone.write_from_stream(dest, mode, length, stream, on_progress)
    }
    fn rename<'a>(&'a self, from: &'a AppPath, to: &'a AppPath, force: bool) -> Answer<'a, Result<(), VolumeError>> {
        Box::pin(async move {
            let nth = self.renames.fetch_add(1, Ordering::SeqCst);
            if self.pulled == Pulled::BeforeRename(nth) {
                unplug(&self.device_id).await;
            }
            let renamed = self.phone.rename(from, to, force).await;
            if self.pulled == Pulled::AfterRename(nth) {
                unplug(&self.device_id).await;
                // The phone did it, and its answer never came.
                return Err(VolumeError::DeviceDisconnected("the phone's answer".to_owned().into()));
            }
            renamed
        })
    }
}

/// ❗ At every step: a whole version is on the phone while it's away, the file is back at its name
/// once it returns, and the look from before the unplug still knows it, though the phone numbers
/// its objects anew.
async fn pulled_out_at(pulled: Pulled) {
    let device = connect_virtual_device().await;
    let cable = OnACable {
        phone: volume_for(&device, None).await,
        device_id: device.id.clone(),
        pulled,
        renames: AtomicUsize::new(0),
    };
    let session = session_on(&device, Arc::new(cable), "mtp-save-pulled").await;
    let edited = self_describing_bytes(24 * 1024 * 1024, "edited");
    let opened = session.look("site.conf").await;
    let device_id = device.id.clone();
    let has_gone = Arc::new(AtomicUsize::new(0));
    let outcome = session
        .run(
            session.a_save("site.conf", &edited, opened),
            move |progress, cancel| match progress {
                SaveProgress::Uploading { done, .. }
                    if done > 0 && pulled == Pulled::MidUpload && has_gone.fetch_add(1, Ordering::SeqCst) == 0 =>
                {
                    let id = device_id.clone();
                    tokio::spawn(async move { unplug(&id).await });
                }
                // Nobody waits out the whole budget in a test.
                SaveProgress::WaitingForServer => cancel(),
                _ => {}
            },
        )
        .await;

    let away = on_the_phone(&device);
    let is_whole = |bytes: &[u8]| bytes == ORIGINAL || bytes == edited;
    assert!(
        away.iter().any(|(_, bytes)| is_whole(bytes)),
        "{pulled:?}: nothing whole"
    );
    if matches!(outcome, SaveOutcome::Canceled) {
        assert_eq!(at_its_name(&device).as_deref(), Some(ORIGINAL), "{pulled:?}: untouched");
    } else {
        assert!(matches!(outcome, SaveOutcome::ServerAway), "{pulled:?}: {outcome:?}");
    }

    plug_in(&device).await;
    wait_until_async(
        std::time::Duration::from_secs(10),
        "the file to be back at its name",
        || at_its_name(&device).is_some_and(|bytes| is_whole(&bytes)) && on_the_phone(&device).len() == 1,
    )
    .await;
    let phone = get_volume_manager().get(id_of(&device).as_str());
    let back = session.again_on(phone.expect("the app registered it again"));
    let now: OriginalLook = back.look("site.conf").await;
    if at_its_name(&device).as_deref() == Some(ORIGINAL) {
        assert_eq!(now, opened, "{pulled:?}: nobody touched it");
    }
    landed(back.save("site.conf", b"the next save", now).await);
    assert_eq!(
        on_the_phone(&device),
        [("site.conf".to_owned(), b"the next save".to_vec())],
        "{pulled:?}"
    );
    teardown(device).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn virtual_mtp_unplugged_mid_upload() {
    let _guard = device_lock().await;
    pulled_out_at(Pulled::MidUpload).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn virtual_mtp_unplugged_before_the_original_goes_aside() {
    let _guard = device_lock().await;
    pulled_out_at(Pulled::BeforeRename(0)).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn virtual_mtp_unplugged_after_the_original_went_aside() {
    let _guard = device_lock().await;
    pulled_out_at(Pulled::AfterRename(0)).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn virtual_mtp_unplugged_before_the_new_file_takes_the_name() {
    let _guard = device_lock().await;
    pulled_out_at(Pulled::BeforeRename(1)).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn virtual_mtp_unplugged_after_the_new_file_took_the_name() {
    let _guard = device_lock().await;
    pulled_out_at(Pulled::AfterRename(1)).await;
}
