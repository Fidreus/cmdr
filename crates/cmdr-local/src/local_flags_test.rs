//! The user flags a copy carries onto this OS's local disk, held to what its caps claim:
//! Hidden and Locked on macOS (`chflags`) and Windows (the hidden attribute, and a FILE's
//! read-only one), and none on Linux (`chattr` needs a capability a desktop app lacks). The
//! shared conformance suite leaves the flags to each backend's own suite; this is the local
//! disk's.

use crate::test_support::{at, volume_at};
use cmdr_fs::metadata::{CarriedMetadata, ClassOutcome, MetadataClasses, Unblock, UserFlags};
use cmdr_fs::testing::AppTestDir;
use cmdr_fs::volume::Volume;

/// What `volume` reports of `rel`'s flags: a file's off its read stream (what a copy off it
/// reads), a folder's off `folder_metadata`.
async fn reported_flags(volume: &impl Volume, rel: &str, is_folder: bool) -> UserFlags {
    if is_folder {
        return volume
            .folder_metadata(&at(volume, rel), MetadataClasses::FLAGS)
            .await
            .flags;
    }
    let stream = volume
        .open_read_stream(&at(volume, rel))
        .await
        .unwrap_or_else(|e| panic!("{rel} must be readable: {e:?}"));
    stream.metadata(MetadataClasses::FLAGS).flags
}

#[tokio::test]
async fn a_landed_file_keeps_hidden_and_locked_where_the_caps_claim_flags() {
    let dir = AppTestDir::new("local_flags_file");
    let volume = volume_at(&dir);
    volume
        .create_file(&at(&volume, "frozen.txt"), b"keep me")
        .await
        .unwrap();
    let flags = UserFlags::HIDDEN | UserFlags::LOCKED;

    let report = volume
        .apply_metadata(
            &at(&volume, "frozen.txt"),
            &CarriedMetadata {
                flags,
                ..CarriedMetadata::default()
            },
            None,
        )
        .await;

    if volume.metadata_caps().stores.contains(MetadataClasses::FLAGS) {
        assert_eq!(report.flags, ClassOutcome::Kept, "{report:?}");
        assert!(
            volume.metadata_caps().reports.contains(MetadataClasses::FLAGS),
            "a disk that keeps the flags reports them too"
        );
        assert_eq!(reported_flags(&volume, "frozen.txt", false).await, flags);
        assert!(
            matches!(
                volume.clear_blockers(&at(&volume, "frozen.txt")).await,
                Unblock::Cleared(_)
            ),
            "what the copy locked, Cmdr can unlock"
        );
    } else {
        assert_eq!(report.flags, ClassOutcome::NotApplicable, "{report:?}");
    }
    volume.delete(&at(&volume, "frozen.txt")).await.unwrap();
}

/// A folder takes Hidden, and on Windows never Locked: its read-only bit is Explorer's
/// customization marker.
#[tokio::test]
async fn a_landed_folder_keeps_hidden_where_the_caps_claim_flags() {
    let dir = AppTestDir::new("local_flags_folder");
    let volume = volume_at(&dir);
    volume.create_directory(&at(&volume, "quiet")).await.unwrap();

    let report = volume
        .apply_metadata(
            &at(&volume, "quiet"),
            &CarriedMetadata {
                flags: UserFlags::HIDDEN,
                ..CarriedMetadata::default()
            },
            None,
        )
        .await;

    if volume.metadata_caps().folder_stores.contains(MetadataClasses::FLAGS) {
        assert_eq!(report.flags, ClassOutcome::Kept, "{report:?}");
        assert_eq!(reported_flags(&volume, "quiet", true).await, UserFlags::HIDDEN);
    } else {
        assert_eq!(report.flags, ClassOutcome::NotApplicable, "{report:?}");
    }
}

/// "Change attributes" on macOS's own flags: the step order through a Locked file, and the
/// `st_flags` bits Cmdr doesn't name surviving a flags write.
#[cfg(target_os = "macos")]
mod change_attributes {
    use super::{at, volume_at};
    use cmdr_fs::metadata::{AttributeChange, AttributeState, BitChange, UserFlags};
    use cmdr_fs::testing::AppTestDir;
    use cmdr_fs::volume::Volume;
    use std::os::macos::fs::MetadataExt as _;
    use std::path::Path;

    async fn change(volume: &impl Volume, rel: &str, change: AttributeChange) -> AttributeState {
        let path = at(volume, rel);
        let current = volume.read_attributes(&path).await.expect("reads");
        volume
            .write_attributes(&path, &change.target(&current))
            .await
            .unwrap_or_else(|e| panic!("the change lands on {rel}: {e:?}"))
    }

    fn raw_flags(path: &Path) -> u32 {
        std::fs::symlink_metadata(path).expect("lstat").st_flags()
    }

    /// `uchg` refuses a `chmod` (`EPERM`) even for the owner, so a mode change on a Locked
    /// file lands only through the order: unlock, chmod, relock. As the owner, so it runs
    /// unprivileged.
    #[tokio::test]
    async fn a_locked_file_takes_a_mode_change_and_stays_locked() {
        let dir = AppTestDir::new("attributes_locked_chmod");
        let volume = volume_at(&dir);
        volume.create_file(&at(&volume, "frozen.txt"), b"x").await.unwrap();
        change(
            &volume,
            "frozen.txt",
            AttributeChange::NONE.with_flags(UserFlags::LOCKED, BitChange::On),
        )
        .await;
        assert!(
            std::fs::set_permissions(
                dir.native().join("frozen.txt"),
                std::os::unix::fs::PermissionsExt::from_mode(0o600)
            )
            .is_err(),
            "a plain chmod on a Locked file is refused, or this cell proves nothing"
        );

        let landed = change(
            &volume,
            "frozen.txt",
            AttributeChange::NONE.with_mode(0o077, BitChange::Off),
        )
        .await;

        assert_eq!(landed.mode.map(|mode| mode & 0o077), Some(0));
        assert!(landed.flags.contains(UserFlags::LOCKED), "relocked: {landed:?}");
        change(
            &volume,
            "frozen.txt",
            AttributeChange::NONE.with_flags(UserFlags::LOCKED, BitChange::Off),
        )
        .await;
    }

    /// A transparently compressed file (decmpfs) keeps its bytes through a Hidden toggle: a
    /// flags write that dropped `UF_COMPRESSED` would leave it reading as empty.
    #[tokio::test]
    async fn a_compressed_file_reads_the_same_bytes_after_a_hidden_toggle() {
        let dir = AppTestDir::new("attributes_compressed");
        let source = dir.native().join("plain.txt");
        let bytes = "the same line over and over\n".repeat(4096).into_bytes();
        std::fs::write(&source, &bytes).unwrap();
        let compressed = dir.native().join("compressed.txt");
        let status = std::process::Command::new("ditto")
            // `--noclone`: on APFS, ditto clones the source and compresses nothing.
            .args(["--noclone", "--hfsCompression"])
            .arg(&source)
            .arg(&compressed)
            .status()
            .expect("run ditto");
        assert!(status.success());
        assert_ne!(
            raw_flags(&compressed) & libc::UF_COMPRESSED,
            0,
            "the file is compressed before the toggle, or this cell proves nothing"
        );

        let volume = volume_at(&dir);
        for toggle in [BitChange::On, BitChange::Off] {
            change(
                &volume,
                "compressed.txt",
                AttributeChange::NONE.with_flags(UserFlags::HIDDEN, toggle),
            )
            .await;
            assert_ne!(raw_flags(&compressed) & libc::UF_COMPRESSED, 0, "still compressed");
            assert_eq!(std::fs::read(&compressed).unwrap(), bytes, "the same bytes");
        }
    }

    /// The flags Cmdr's model doesn't offer (no-dump here) ride through a write of the ones
    /// it does.
    #[tokio::test]
    async fn unmanaged_st_flags_bits_survive_a_flags_write() {
        let dir = AppTestDir::new("attributes_unmanaged_flags");
        let volume = volume_at(&dir);
        volume.create_file(&at(&volume, "kept.txt"), b"x").await.unwrap();
        let path = dir.native().join("kept.txt");
        let status = std::process::Command::new("chflags")
            .arg("nodump")
            .arg(&path)
            .status()
            .expect("run chflags");
        assert!(status.success());

        let landed = change(
            &volume,
            "kept.txt",
            AttributeChange::NONE.with_flags(UserFlags::HIDDEN, BitChange::On),
        )
        .await;

        assert_eq!(landed.flags, UserFlags::HIDDEN | UserFlags::NO_DUMP);
        assert_ne!(raw_flags(&path) & libc::UF_NODUMP, 0);
        assert_ne!(raw_flags(&path) & libc::UF_HIDDEN, 0);
    }
}
