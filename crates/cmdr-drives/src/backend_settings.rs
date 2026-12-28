//! The app's answer to "what has the user tuned for this backend?".
//!
//! A storage backend reads its live knobs through
//! `cmdr_fs::volume::host::settings::BackendSettings` rather than a settings
//! file, an env var, or a preferences store. This resolves them from what
//! `settings::load_settings` already pushed in.
//!
//! Live by design: the value is read per batch dispatch, so moving the slider
//! takes effect on the next batch without remounting.
//!
//! Each knob resolves through a table keyed by the backend's settings namespace,
//! so a backend reads what the user tuned FOR IT and nothing else. Wiring a new
//! backend up is adding a row; leaving one out is a conservative default, never
//! another backend's number.

use std::num::NonZeroUsize;

use cmdr_fs::volume::host::settings::{BackendName, BackendSettings};

/// Concurrent SMB ops per session: the `SmbVolume::max_concurrent_ops()` value.
/// Set from the `network.smbConcurrency` setting at startup. Default 10, clamped
/// to `1..=32` (above 32 exceeds smb2's `MAX_PIPELINE_WINDOW`; below 1 is nonsense).
///
/// ❌ SMB's alone, in name, in help text, and in scope: what one server sustains
/// says nothing about another protocol's. Another backend gets its own setting
/// and its own row below, never a second reader here.
///
/// `AtomicUsize` because `SmbVolume::max_concurrent_ops()` reads this on every
/// batch-copy dispatch, so lock-free matters.
static SMB_CONCURRENCY: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(10);

/// Sets the SMB concurrency value. Call from app setup after loading settings.
/// Clamps the input to `1..=32` defensively: a misconfigured settings file
/// shouldn't be able to starve or overwhelm the copy engine.
pub fn set_smb_concurrency(value: usize) {
    let clamped = value.clamp(1, 32);
    SMB_CONCURRENCY.store(clamped, std::sync::atomic::Ordering::Relaxed);
}

/// Returns the SMB concurrency limit (1..=32). Read on every batch-copy
/// dispatch by `SmbVolume::max_concurrent_ops()`.
pub fn smb_concurrency() -> usize {
    SMB_CONCURRENCY.load(std::sync::atomic::Ordering::Relaxed)
}

/// The most deletes one server volume has under way at once: the `network.deleteConcurrency`
/// setting, default [`DEFAULT_DELETE_CONCURRENCY`], clamped to `1..=`[`MAX_DELETE_CONCURRENCY`].
///
/// One number for every backend, and an upper limit: each backend keeps its own ceiling under it
/// (`Volume::max_concurrent_deletes`), so it can never open a connection too many.
static DELETE_CONCURRENCY: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(DEFAULT_DELETE_CONCURRENCY);

/// An educated guess: enough to hide a home or office network's round trips, and what a sweep of
/// originals already caps itself at (`cmdr-operations`' `removal/side_by_side.rs`).
const DEFAULT_DELETE_CONCURRENCY: usize = 16;

/// Under the hundred requests the SFTP client queues before it flushes on its own, so a full
/// window never waits for one.
const MAX_DELETE_CONCURRENCY: usize = 64;

/// Sets how many deletes may be under way at once. Call from app setup after loading settings, and
/// when the setting changes: a running delete goes by it from its next file on.
pub fn set_delete_concurrency(value: usize) {
    let clamped = value.clamp(1, MAX_DELETE_CONCURRENCY);
    DELETE_CONCURRENCY.store(clamped, std::sync::atomic::Ordering::Relaxed);
}

/// The most deletes that may be under way at once on one volume.
fn delete_concurrency() -> NonZeroUsize {
    NonZeroUsize::new(DELETE_CONCURRENCY.load(std::sync::atomic::Ordering::Relaxed)).unwrap_or(NonZeroUsize::MIN)
}

/// Answers a backend's live knobs from the app's stored settings.
pub struct AppBackendSettings;

/// One row of the table below: a backend's settings namespace, and the accessor
/// that reads its live value.
type ConcurrencySource = (BackendName, fn() -> usize);

/// Where each backend's concurrency setting comes from, keyed by its namespace.
///
/// ❗ **A row is where a backend's number comes from, not a promise that a user
/// can change it.** Three rows today, and only one of them is a slider:
///
/// - `"smb"` reads `network.smbConcurrency` (Settings > Advanced, default 10,
///   clamped to `1..=32` by `set_smb_concurrency`), whose label and help text
///   both say SMB. ❌ No other backend may be pointed at it: the right number is
///   a property of the server, and an FTP server that allows four connections
///   answers the fifth with a refusal or a temporary ban, so a NAS tuned to 32
///   would break it.
/// - `"sftp"` reads a constant. Four Cmdr operations share ONE SSH connection
///   there — a second connection means a second authentication, and with
///   keyboard-interactive a second 2FA prompt — so the number is a property of
///   the design rather than something to tune. It still needs a row, because a
///   namespace without one silently gets
///   [`UNREGISTERED_MAX_CONCURRENT_OPERATIONS`].
/// - `"webdav"` reads a constant too: one in-flight request per HTTP/1.1
///   connection, and a server's per-host connection limit is what an extra one
///   would run into.
/// - `"s3"` reads a constant, a starting point until per-provider throughput
///   is measured on real accounts.
/// - `"nfs"` reads a constant too: every operation's calls pipeline over one TCP
///   connection to the server, so more buy contention on that one link.
/// - `"adb"` reads the constant 1: the device's `adbd` serializes I/O, so more
///   sockets buy nothing.
///
/// Adding a backend means adding its row here next to its own accessor, whether
/// or not the number is ever exposed.
const MAX_CONCURRENT_OPERATIONS_SOURCES: &[ConcurrencySource] = &[
    ("smb", smb_concurrency),
    ("sftp", sftp_concurrency),
    ("webdav", webdav_concurrency),
    ("s3", s3_concurrency),
    ("nfs", nfs_concurrency),
    ("adb", adb_concurrency),
];

/// How many operations an ADB volume runs at once.
///
/// One, and not a knob: a phone's `adbd` serializes sync-socket I/O anyway, so
/// a second socket only queues behind the first while holding a transport open.
/// The row exists so the namespace doesn't silently get
/// [`UNREGISTERED_MAX_CONCURRENT_OPERATIONS`], which is higher.
const ADB_MAX_CONCURRENT_OPERATIONS: usize = 1;

fn adb_concurrency() -> usize {
    ADB_MAX_CONCURRENT_OPERATIONS
}

/// How many operations an SFTP volume runs at once.
///
/// David's call, 2026-08-22, and not a user-facing knob. Four operations share
/// one SSH connection and one SFTP channel, which keeps us clear of a server's
/// `MaxSessions` and `MaxStartups` and avoids a second authentication. The
/// per-stream request window is a separate lever and lives in the backend.
const SFTP_MAX_CONCURRENT_OPERATIONS: usize = 4;

fn sftp_concurrency() -> usize {
    SFTP_MAX_CONCURRENT_OPERATIONS
}

/// How many operations a WebDAV volume runs at once.
///
/// Not a user-facing knob. Each operation holds one HTTP/1.1 connection to the
/// host while its request is in flight, and four is what keeps both the server
/// (a per-client connection cap is common on a NAS) and the `reqwest` pool
/// happy: enough to overlap a listing with a transfer, never enough to look like
/// a flood.
const WEBDAV_MAX_CONCURRENT_OPERATIONS: usize = 4;

fn webdav_concurrency() -> usize {
    WEBDAV_MAX_CONCURRENT_OPERATIONS
}

/// How many operations an S3 volume runs at once.
///
/// Not a user-facing knob. Four, WebDAV's number and for its reason (one HTTP/1.1
/// connection per request in flight), until per-provider throughput and
/// throttling are measured on real accounts: Hetzner's 750 requests/s per
/// bucket is the low bar, and a `SlowDown` is what overshooting costs.
const S3_MAX_CONCURRENT_OPERATIONS: usize = 4;

fn s3_concurrency() -> usize {
    S3_MAX_CONCURRENT_OPERATIONS
}

/// How many operations an NFS volume runs at once.
///
/// Not a user-facing knob. Four, the other servers' number: NFSv3 pipelines
/// every call over one TCP connection, so four overlap a listing with a
/// transfer without one operation's READ window starving the rest. To be
/// re-measured against a real NAS with the read window's depth.
const NFS_MAX_CONCURRENT_OPERATIONS: usize = 4;

fn nfs_concurrency() -> usize {
    NFS_MAX_CONCURRENT_OPERATIONS
}

/// What a backend with no row above gets.
///
/// Timid on purpose, because the day someone adds a backend and forgets its row
/// is the day this number ships. Two is under the 2–4 simultaneous-connection
/// cap that FTP servers commonly enforce, and still beats a strictly serial
/// dispatch; the failure mode of forgetting a row is "slower than it could be",
/// never "the server stopped answering". A backend that can sustain more says so
/// by earning a row, not by inheriting one.
const UNREGISTERED_MAX_CONCURRENT_OPERATIONS: usize = 2;

const _: () = assert!(
    UNREGISTERED_MAX_CONCURRENT_OPERATIONS <= 4,
    "the fallback has to stay under the connection cap FTP servers commonly enforce, or forgetting a row turns into a \
     ban rather than a slowdown"
);

impl BackendSettings for AppBackendSettings {
    fn max_concurrent_operations(&self, backend: BackendName) -> usize {
        // A lookup keyed by the namespace, never a `match` on it: the seam's
        // contract is that the namespace names a settings bucket rather than
        // classifying the backend.
        MAX_CONCURRENT_OPERATIONS_SOURCES
            .iter()
            .find(|(namespace, _)| *namespace == backend)
            .map_or(UNREGISTERED_MAX_CONCURRENT_OPERATIONS, |(_, read)| read())
    }

    fn max_concurrent_deletes(&self) -> NonZeroUsize {
        delete_concurrency()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::one_writer_at_a_time;

    /// The seam has to see what the user last set, not a value captured when the
    /// volume mounted. The clamp is the app's, and it applies through the seam
    /// too.
    #[test]
    fn smb_reads_the_live_setting_and_its_clamp() {
        let _turn = one_writer_at_a_time();
        let previous = smb_concurrency();

        set_smb_concurrency(7);
        assert_eq!(AppBackendSettings.max_concurrent_operations("smb"), 7);

        set_smb_concurrency(9_000);
        assert_eq!(
            AppBackendSettings.max_concurrent_operations("smb"),
            32,
            "a misconfigured settings file can't overwhelm a server through the seam either"
        );

        set_smb_concurrency(previous);
    }

    /// Deletes have a number of their own: moving it leaves every transfer as it was.
    #[test]
    fn the_delete_number_is_live_and_clamped_and_moves_no_transfer() {
        let _turn = one_writer_at_a_time();
        let previous = delete_concurrency();
        assert_eq!(previous.get(), 16, "the default");
        let sftp = AppBackendSettings.max_concurrent_operations("sftp");

        for (asked, answered) in [(1, 1), (40, 40), (0, 1), (9_000, 64)] {
            set_delete_concurrency(asked);
            assert_eq!(AppBackendSettings.max_concurrent_deletes().get(), answered, "{asked}");
            assert_eq!(AppBackendSettings.max_concurrent_operations("sftp"), sftp);
        }

        set_delete_concurrency(previous.get());
    }

    /// SFTP's row is a constant rather than a setting, and it still has to be a
    /// row: a namespace without one silently gets the cautious 2, which would
    /// halve every SFTP transfer for no reason anyone could see.
    #[test]
    fn sftp_reads_its_own_constant_and_not_the_smb_slider() {
        let _turn = one_writer_at_a_time();
        let previous = smb_concurrency();

        set_smb_concurrency(32);
        assert_eq!(
            AppBackendSettings.max_concurrent_operations("sftp"),
            SFTP_MAX_CONCURRENT_OPERATIONS
        );
        assert_ne!(
            AppBackendSettings.max_concurrent_operations("sftp"),
            UNREGISTERED_MAX_CONCURRENT_OPERATIONS,
            "a missing row is invisible at runtime, so this is what says the row is there"
        );

        set_smb_concurrency(previous);
    }

    /// WebDAV's row is a constant as well, and the same argument applies: a
    /// missing row would silently halve every transfer.
    #[test]
    fn webdav_reads_its_own_constant_and_not_the_smb_slider() {
        let _turn = one_writer_at_a_time();
        let previous = smb_concurrency();

        set_smb_concurrency(32);
        assert_eq!(
            AppBackendSettings.max_concurrent_operations("webdav"),
            WEBDAV_MAX_CONCURRENT_OPERATIONS
        );
        assert_ne!(
            AppBackendSettings.max_concurrent_operations("webdav"),
            UNREGISTERED_MAX_CONCURRENT_OPERATIONS,
            "a missing row is invisible at runtime, so this is what says the row is there"
        );

        set_smb_concurrency(previous);
    }

    /// NFS's row is a constant: a missing row would silently halve every
    /// transfer, as for WebDAV.
    #[test]
    fn nfs_reads_its_own_constant_and_not_the_smb_slider() {
        let _turn = one_writer_at_a_time();
        let previous = smb_concurrency();

        set_smb_concurrency(32);
        assert_eq!(
            AppBackendSettings.max_concurrent_operations("nfs"),
            NFS_MAX_CONCURRENT_OPERATIONS
        );
        assert_ne!(
            AppBackendSettings.max_concurrent_operations("nfs"),
            UNREGISTERED_MAX_CONCURRENT_OPERATIONS,
            "a missing row is invisible at runtime, so this is what says the row is there"
        );

        set_smb_concurrency(previous);
    }

    /// ADB's row is a constant of 1: the cautious default would let a second
    /// socket queue behind the first on a phone whose `adbd` serializes I/O.
    #[test]
    fn adb_reads_its_own_constant_and_not_the_smb_slider() {
        let _turn = one_writer_at_a_time();
        let previous = smb_concurrency();

        set_smb_concurrency(32);
        assert_eq!(
            AppBackendSettings.max_concurrent_operations("adb"),
            ADB_MAX_CONCURRENT_OPERATIONS
        );
        assert_ne!(
            AppBackendSettings.max_concurrent_operations("adb"),
            UNREGISTERED_MAX_CONCURRENT_OPERATIONS,
            "a missing row is invisible at runtime, so this is what says the row is there"
        );

        set_smb_concurrency(previous);
    }

    /// The slider is SMB's, so a namespace with no row must not inherit it. A
    /// NAS tuned to 32 would be a temp-ban on an FTP server that allows four
    /// connections.
    #[test]
    fn a_namespace_with_no_row_gets_the_cautious_default_not_the_smb_slider() {
        let _turn = one_writer_at_a_time();
        let previous = smb_concurrency();

        set_smb_concurrency(32);
        assert_eq!(
            AppBackendSettings.max_concurrent_operations("ftp"),
            UNREGISTERED_MAX_CONCURRENT_OPERATIONS,
            "a backend nobody wired a setting to reads the cautious default, never SMB's slider"
        );

        set_smb_concurrency(previous);
    }
}
