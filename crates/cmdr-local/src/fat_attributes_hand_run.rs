//! "Change attributes" on a real FAT32 and exFAT image (macOS): the model offers Hidden alone,
//! with no mode; Hidden lands through the volume on a file and a folder, reads back, and
//! reaches the on-disk DOS hidden attribute byte (`0x02`), which is what the next mount reads.
//! Locked (`uchg`, the DOS read-only bit `0x01`) is pinned as the reason it isn't offered: a
//! file keeps it, a folder drops it without an error. `crates/cmdr-local/DETAILS.md` § "Changing attributes".
//!
//! ❗ HAND-RUN, never in a lane: an FSKit `msdos` unmount kernel-panicked a Mac
//! (`crates/cmdr-index/src/indexing/tests/CLAUDE.md`), so each cell attaches its image once
//! and detaches it once, and `pnpm check disk-images` subtracts this module
//! (`diskImageHandRunTestAtoms`). Run it with
//! `cargo nextest run -p cmdr-local --run-ignored ignored-only -E 'test(fat_attributes_hand_run::)'`.
//! The remount is read off the image's bytes instead of cycling the mount.

use std::path::Path;

use cmdr_fs::metadata::{
    AttributeChange, AttributeModel, AttributeModelAnswer, AttributeState, BitChange, DosAttributes, UserFlags,
};
use cmdr_fs::testing::disk_images::{CreateFs, DiskImage, DiskImageSession};
use cmdr_fs::volume::Volume;
use cmdr_fs::volume::host::VolumeHost;

use crate::LocalVolume;
use crate::test_support::at;

/// The FAT directory entry's attribute bits Locked and Hidden land as.
const ATTR_READ_ONLY: u8 = 0x01;
const ATTR_HIDDEN: u8 = 0x02;

/// What the two names below sit at on disk: FAT32's 8.3 short entry, exFAT's entry set.
#[derive(Clone, Copy)]
enum Layout {
    Fat32,
    ExFat,
}

async fn change(volume: &LocalVolume, rel: &str, change: AttributeChange) -> AttributeState {
    let path = at(volume, rel);
    let current = volume.read_attributes(&path).await.expect("reads");
    volume
        .write_attributes(&path, &change.target(&current))
        .await
        .unwrap_or_else(|e| panic!("the change lands on {rel}: {e:?}"))
}

/// The on-disk attribute byte of the entry named `name` (8.3-safe, upper case) in the raw
/// image, after a `sync` so the driver has written its directory out.
fn disk_attributes(image: &Path, name: &str, layout: Layout) -> u8 {
    // SAFETY: `sync` takes no arguments and can't fail.
    unsafe { libc::sync() };
    let bytes = std::fs::read(image).expect("the backing file reads");
    let found: Vec<u8> = match layout {
        Layout::Fat32 => {
            let (stem, ext) = name.split_once('.').unwrap_or((name, ""));
            let short = format!("{stem:<8}{ext:<3}");
            bytes
                .windows(11)
                .enumerate()
                .filter(|(_, window)| *window == short.as_bytes())
                .map(|(at, _)| bytes[at + 11])
                .collect()
        }
        Layout::ExFat => {
            // A file entry (0x85) is 64 bytes before its first name entry (0xC1), whose
            // UTF-16 name starts two bytes in; its attributes are bytes 4–5.
            let utf16: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
            bytes
                .windows(utf16.len())
                .enumerate()
                .filter(|(at, window)| {
                    *window == utf16.as_slice() && *at >= 66 && bytes[at - 2] == 0xC1 && bytes[at - 66] == 0x85
                })
                .map(|(at, _)| bytes[at - 66 + 4])
                .collect()
        }
    };
    assert_eq!(found.len(), 1, "exactly one entry named {name} on disk");
    found[0]
}

/// `lchflags` straight on `path`, read-modify-write of `flag`: Locked is no model's to offer
/// here, so the volume isn't asked to write it.
fn raw_set_flag(path: &Path, flag: u32, on: bool) {
    use std::os::macos::fs::MetadataExt as _;
    use std::os::unix::ffi::OsStrExt as _;
    let current = std::fs::symlink_metadata(path).expect("lstat").st_flags();
    let wanted = if on { current | flag } else { current & !flag };
    let c_path = std::ffi::CString::new(path.as_os_str().as_bytes()).expect("no NUL");
    // SAFETY: `c_path` is NUL-terminated and outlives the call.
    let answer = unsafe { libc::lchflags(c_path.as_ptr(), wanted) };
    assert_eq!(
        answer,
        0,
        "lchflags on {}: {}",
        path.display(),
        std::io::Error::last_os_error()
    );
}

fn raw_flags(path: &Path) -> u32 {
    use std::os::macos::fs::MetadataExt as _;
    std::fs::symlink_metadata(path).expect("lstat").st_flags()
}

async fn hidden_round_trips(fs: CreateFs, layout: Layout, label: &str) {
    let session = DiskImageSession::acquire();
    let image = DiskImage::attach_legacy_fat_fixture(&session, fs, label).expect("attach");
    let mount = image.volumes()[0].mount_point.clone();
    let volume = LocalVolume::local_folder_at(
        "Test",
        cmdr_fs::testing::app_path_of_native(&mount),
        VolumeHost::detached(),
    );
    volume
        .create_file(&at(&volume, "NOTE.TXT"), b"x")
        .await
        .expect("creates on the image");
    volume
        .create_directory(&at(&volume, "BOX"))
        .await
        .expect("creates on the image");

    assert_eq!(
        volume.attribute_model_at(&at(&volume, "NOTE.TXT")).await,
        AttributeModelAnswer::Available(AttributeModel {
            mode: false,
            flags: UserFlags::HIDDEN,
            dos: DosAttributes::NONE,
        })
    );

    for rel in ["NOTE.TXT", "BOX"] {
        let landed = change(
            &volume,
            rel,
            AttributeChange::NONE.with_flags(UserFlags::HIDDEN, BitChange::On),
        )
        .await;
        assert_eq!(landed.flags, UserFlags::HIDDEN, "{rel} reads back Hidden");
        let on_disk = disk_attributes(image.image_path(), rel, layout);
        assert_eq!(
            on_disk & ATTR_HIDDEN,
            ATTR_HIDDEN,
            "{rel}'s on-disk attributes {on_disk:#04x}"
        );

        let cleared = change(
            &volume,
            rel,
            AttributeChange::NONE.with_flags(UserFlags::HIDDEN, BitChange::Off),
        )
        .await;
        assert_eq!(cleared.flags, UserFlags::NONE, "{rel} reads back cleared");
        let on_disk = disk_attributes(image.image_path(), rel, layout);
        assert_eq!(on_disk & ATTR_HIDDEN, 0, "{rel}'s on-disk attributes {on_disk:#04x}");
    }

    // Why Locked isn't offered: a file keeps `uchg` as the DOS read-only bit, a folder drops
    // it without an error. If the folder ever keeps it, Locked can join the model.
    let (file, folder) = (mount.join("NOTE.TXT"), mount.join("BOX"));
    raw_set_flag(&file, libc::UF_IMMUTABLE, true);
    assert_ne!(raw_flags(&file) & libc::UF_IMMUTABLE, 0, "a file keeps Locked");
    let on_disk = disk_attributes(image.image_path(), "NOTE.TXT", layout);
    assert_eq!(on_disk & ATTR_READ_ONLY, ATTR_READ_ONLY, "on disk {on_disk:#04x}");
    assert!(
        std::fs::OpenOptions::new().write(true).open(&file).is_err(),
        "a Locked file refuses a write"
    );
    raw_set_flag(&file, libc::UF_IMMUTABLE, false);
    raw_set_flag(&folder, libc::UF_IMMUTABLE, true);
    assert_eq!(raw_flags(&folder) & libc::UF_IMMUTABLE, 0, "a folder drops Locked");

    drop(volume);
    drop(image);
}

#[tokio::test]
#[ignore = "hand-run: attaches a real FAT32 image, whose FSKit unmount no lane may drive"]
async fn fat32_keeps_hidden() {
    hidden_round_trips(CreateFs::LegacyFat32, Layout::Fat32, "CMDRATTRF").await;
}

#[tokio::test]
#[ignore = "hand-run: attaches a real exFAT image, whose FSKit unmount no lane may drive"]
async fn exfat_keeps_hidden() {
    hidden_round_trips(CreateFs::LegacyExFat, Layout::ExFat, "CMDRATTRX").await;
}
