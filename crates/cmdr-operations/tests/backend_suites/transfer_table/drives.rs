//! One entry per drive type: how to get a drive of it, and what it can't do.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use cmdr_adb::AdbConnectionParams;
use cmdr_adb::testing::{FAKE_SERIAL, FakeAdbServer, FakeTree};
use cmdr_fs::testing::{TestDir, test_volume_id};
use cmdr_fs::volume::host::VolumeHost;
use cmdr_fs::volume::host::scratch::TempScratch;
use cmdr_fs::volume::{BackendKind, Volume, VolumeId, adb_app_root, root_volume_id};
use cmdr_mtp::testing::ConnectedDevice;
use cmdr_mtp::{MtpConnectionManager, MtpVolumeRegistrar, no_device_events};
use cmdr_operations::host::testing::scratch_disk_root;
use cmdr_s3::volume::testing::{S3Target, VERSITYGW};

use super::super::network_semantics_test_support::names_in;
use super::super::network_transfer_test_support::{clean_deep, place_on};
use super::super::suite_host::{AppWidths, volumes};
use super::super::{
    nfs_test_support, s3_transfer_integration_test, sftp_test_support, smb_test_support, webdav_test_support,
};
use super::DriveType;
use super::cell::Op;
use super::door::Door;

/// Room for a copy within one phone, which passes through this computer.
const PHONE_SCRATCH: u64 = 64 * 1024 * 1024;

impl DriveType {
    /// The backend that serves it.
    pub(super) fn backend(self) -> BackendKind {
        match self {
            Self::Local => BackendKind::Local,
            Self::Smb => BackendKind::Smb,
            Self::Sftp => BackendKind::Sftp,
            Self::Webdav => BackendKind::Webdav,
            Self::S3 => BackendKind::S3,
            Self::Nfs => BackendKind::Nfs,
            Self::Mtp => BackendKind::Mtp,
            Self::Adb => BackendKind::Adb,
        }
    }

    /// Why `op` can't run on a drive of this type, or `None` when it can. The cell then checks that
    /// the drive says so too, so a reason that stops being true turns it red.
    pub(super) fn cannot(self, op: Op) -> Option<&'static str> {
        match (op, self) {
            (Op::Trash, Self::Local) => None,
            (Op::Trash, Self::Smb | Self::Sftp | Self::Webdav | Self::S3 | Self::Nfs) => {
                Some("a server has no trash Cmdr can put things in, so the app offers Delete there")
            }
            (Op::Trash, Self::Mtp | Self::Adb) => {
                Some("a phone has no trash Cmdr can put things in, so the app offers Delete there")
            }
            (Op::Copy | Op::Move | Op::Compress | Op::Delete, _) => None,
        }
    }

    /// Connects to a drive of this type, with a folder on it that only this cell uses. The engine meets it
    /// behind `door`, if there is one; the cell's own reads and writes never do.
    pub(super) async fn open(self, door: Option<&Door>) -> Drive {
        let drive = match self {
            Self::Local => Drive::local(),
            Self::Smb => {
                let (volume, folder) = smb_test_support::fixture().await;
                Drive::on_a_server(volume, folder)
            }
            Self::Sftp => {
                let (volume, folder) = sftp_test_support::fixture(&own_label()).await;
                Drive::on_a_server(volume, folder)
            }
            Self::Webdav => {
                let (volume, folder) = webdav_test_support::fixture().await;
                Drive::on_a_server(volume, folder)
            }
            Self::S3 => {
                let target = S3Target::Fixture(VERSITYGW);
                let (volume, _, folder) = s3_transfer_integration_test::place(&target, &own_label()).await;
                Drive::on_a_server(volume, folder)
            }
            Self::Nfs => {
                let (volume, folder) = nfs_test_support::fixture(&own_label()).await;
                Drive::on_a_server(volume, folder)
            }
            Self::Mtp => Drive::phone_over_mtp().await,
            Self::Adb => Drive::phone_over_adb().await,
        };
        assert_eq!(
            drive.volume.backend_kind(),
            self.backend(),
            "{self:?} is served by its own backend"
        );
        let served = Arc::clone(&drive.volume);
        let served = match door {
            Some(door) => door.before(served),
            None => served,
        };
        volumes().register(&drive.id, served);
        drive.noting_its_root().await
    }
}

/// The table's place for each of the app's backends, or why it isn't a drive. ❗ No `_` arm: a new
/// backend doesn't compile until it has an entry in the table or a reason here.
fn row_of(backend: BackendKind) -> Result<DriveType, &'static str> {
    match backend {
        BackendKind::Local => Ok(DriveType::Local),
        BackendKind::Smb => Ok(DriveType::Smb),
        BackendKind::Sftp => Ok(DriveType::Sftp),
        BackendKind::Webdav => Ok(DriveType::Webdav),
        BackendKind::S3 => Ok(DriveType::S3),
        BackendKind::Nfs => Ok(DriveType::Nfs),
        BackendKind::Mtp => Ok(DriveType::Mtp),
        BackendKind::Adb => Ok(DriveType::Adb),
        BackendKind::Archive => Err("a file on a drive: it has suites of its own (`network_archive_test_support.rs`)"),
        BackendKind::GitPortal => Err("a read-only view of a repository on a drive"),
        BackendKind::Restic => Err("a read-only view of a backup on a drive"),
        BackendKind::ShareList => Err("a list of shares, which holds no files"),
    }
}

/// What a drive needs taken down once its cell is over.
enum Keeps {
    Nothing,
    /// The local disk's scratch folder, which goes when this drops.
    LocalFolder(TestDir),
    MtpPhone(Box<MtpPhone>),
    /// The fake server a phone over ADB answers through.
    AdbServer(FakeAdbServer),
}

struct MtpPhone {
    manager: Arc<MtpConnectionManager>,
    device: ConnectedDevice,
    /// Where a copy within the phone passes through this computer.
    scratch: TestDir,
    /// The virtual phones of one process share a serial, so one is up at a time.
    _alone: tokio::sync::MutexGuard<'static, ()>,
}

/// A connected drive, registered with the engine, and the folder on it a cell works in.
pub(super) struct Drive {
    /// The real drive, with no door in front.
    pub(super) volume: Arc<dyn Volume>,
    pub(super) id: VolumeId,
    /// The cell's own folder. Whatever is in it afterwards, the cell put there.
    pub(super) folder: PathBuf,
    keeps: Keeps,
    /// The names at the drive's root before the cell, on a drive nobody else uses.
    root_before: Option<Vec<String>>,
}

impl Drive {
    fn new(volume: Arc<dyn Volume>, id: VolumeId, folder: PathBuf, keeps: Keeps) -> Self {
        Self {
            volume,
            id,
            folder,
            keeps,
            root_before: None,
        }
    }

    /// The whole disk under the id the app has it, so an operation that stays on it takes the local
    /// engine, as it does in the app.
    fn local() -> Self {
        let dir = TestDir::new("transfer-table");
        let folder = dir.to_path_buf();
        Self::new(scratch_disk_root(), root_volume_id(), folder, Keeps::LocalFolder(dir))
    }

    fn on_a_server(volume: Arc<dyn Volume>, folder: PathBuf) -> Self {
        Self::new(volume, own_id(), folder, Keeps::Nothing)
    }

    async fn phone_over_mtp() -> Self {
        let alone = cmdr_mtp::testing::device_lock().await;
        let scratch = TestDir::new("transfer-table-phone-scratch");
        let host = VolumeHost::builder()
            .scratch(Arc::new(TempScratch::new(scratch.to_path_buf(), PHONE_SCRATCH)))
            .build();
        // The cell registers its volume itself, once.
        let registrar = MtpVolumeRegistrar {
            attach: |_, _, _, _| {},
            detach: |_, _| {},
        };
        let manager = MtpConnectionManager::new(host, no_device_events(), registrar);
        let device = cmdr_mtp::testing::connect_virtual_device(&manager).await;
        let volume = cmdr_mtp::testing::volume_for(&manager, &device, None).await;
        let id = cmdr_fs::volume::mtp_ids::mtp_volume_id(&device.id, device.storage_id);
        let keeps = Keeps::MtpPhone(Box::new(MtpPhone {
            manager,
            device,
            scratch,
            _alone: alone,
        }));
        Self::new(Arc::new(volume), id, PathBuf::from("transfer-table"), keeps)
    }

    async fn phone_over_adb() -> Self {
        let server = FakeAdbServer::start(FakeTree::new()).await;
        let host = VolumeHost::builder().settings(Arc::new(AppWidths)).build();
        let params = AdbConnectionParams::at(FAKE_SERIAL, server.endpoint());
        let volume = cmdr_adb::connect_adb_volume(params, host, tokio_util::sync::CancellationToken::new())
            .await
            .expect("the fake phone connects");
        let folder = PathBuf::from(format!("{}/sdcard/transfer-table", adb_app_root(FAKE_SERIAL)));
        let id = cmdr_fs::volume::adb_volume_id(FAKE_SERIAL);
        Self::new(Arc::new(volume), id, folder, Keeps::AdbServer(server))
    }

    /// Whether the cell has this drive to itself, so anything new outside its folder is ours.
    fn is_ours_alone(&self) -> bool {
        matches!(self.keeps, Keeps::MtpPhone(_) | Keeps::AdbServer(_))
    }

    /// The folder [`Self::folder`] sits in.
    fn around(&self) -> &Path {
        self.folder.parent().expect("a cell's folder is in one")
    }

    async fn noting_its_root(mut self) -> Self {
        if self.is_ours_alone() {
            self.root_before = Some(names_in(&*self.volume, self.around()).await);
        }
        self
    }

    /// `path` as the engine takes it on this drive.
    pub(super) fn place(&self, path: &Path) -> cmdr_fs::app_path::AppPathBuf {
        place_on(&*self.volume, path)
    }

    /// Nothing of ours is left outside the cell's folder: beside it on a drive nobody else uses, and
    /// in the room this computer lends a copy within a phone. A server's root is everyone's.
    pub(super) async fn assert_nothing_outside(&self) {
        if let Some(before) = &self.root_before {
            let mut now = names_in(&*self.volume, self.around()).await;
            now.retain(|name| self.folder.file_name().is_none_or(|own| own != name.as_str()));
            assert_eq!(&now, before, "what sits beside the cell's folder");
        }
        if let Keeps::MtpPhone(phone) = &self.keeps {
            let left: Vec<_> = cmdr_fs::dir_read::read_dir(&phone.scratch)
                .expect("the phone's scratch folder lists")
                .map(|entry| entry.expect("an entry").file_name())
                .collect();
            assert!(
                left.is_empty(),
                "left on this computer by a copy within the phone: {left:?}"
            );
        }
    }

    /// Takes the cell's folder away and disconnects.
    pub(super) async fn leave(self) {
        if !matches!(self.keeps, Keeps::LocalFolder(_)) {
            clean_deep(&*self.volume, &self.folder).await;
        }
        // Before the phone goes: letting go of a volume takes its session down.
        volumes().unregister(self.id.as_str());
        match self.keeps {
            Keeps::MtpPhone(phone) => phone.device.teardown(&phone.manager).await,
            Keeps::LocalFolder(dir) => drop(dir),
            Keeps::AdbServer(server) => server.stop(),
            Keeps::Nothing => {}
        }
    }
}

/// A name no other cell has or had: the fixtures' own names hold only a process id, which comes
/// round again, and a cell that went red leaves its folder on the server.
fn own_label() -> String {
    format!("transfer-table-{}", uuid::Uuid::new_v4())
}

/// An id no other cell has.
fn own_id() -> VolumeId {
    test_volume_id(&own_label())
}

#[test]
fn every_backend_of_the_app_has_an_entry_or_a_reason() {
    for drive in DriveType::ALL {
        assert_eq!(
            row_of(drive.backend()),
            Ok(*drive),
            "{drive:?} sits in its own backend's place"
        );
    }
}

/// Shown with `--no-capture`: what the table leaves out, and why.
#[test]
#[allow(clippy::print_stdout, reason = "the list is what a person runs this for")]
fn what_no_cell_can_run_has_a_reason() {
    for drive in DriveType::ALL {
        for op in Op::ALL {
            if let Some(why) = drive.cannot(op) {
                println!("left out: {op:?} on {drive:?}: {why}");
                assert!(!why.is_empty(), "{op:?} on {drive:?} says why");
            }
        }
    }
}
