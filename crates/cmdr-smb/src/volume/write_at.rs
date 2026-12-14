//! `Volume::write_at_offset`: overwriting a file from a byte on, through
//! smb2's writer opened at an offset (`Tree::create_file_writer_at`). A remote
//! zip edit that only adds copies the archive on the server first (`copy.rs`),
//! then writes just the new tail here, so the unchanged bytes never cross the
//! network (`crates/cmdr-operations/src/archive_edit/DETAILS.md` § "Remote
//! edit").
//!
//! The writer opens without truncating (`FileOpenIf`) and leaves the bytes
//! before `at` and past its last byte alone; the caller writes only into a temp
//! it just made, past that temp's old end.

use super::SmbVolume;
use super::dfs_links::is_behind_dfs_link;
use super::session::TransferLease;
use cmdr_fs::app_path::AppPath;
use cmdr_fs::log_private::LogPrivate;
use cmdr_fs::volume::{VolumeError, VolumeReadStream};
use std::ops::ControlFlow;

impl SmbVolume {
    /// Inherent body for the `write_at_offset` trait method (thin delegator in
    /// `volume_impl`). `NotSupported` behind a DFS link, which the caller
    /// answers with a whole upload. A cancel or failure aborts the writer (no
    /// flush) and leaves the partial for the caller's staged write to abandon.
    pub(super) async fn write_at_offset_impl(
        &self,
        target: &AppPath,
        at: u64,
        mut stream: Box<dyn VolumeReadStream>,
        on_progress: &(dyn Fn(u64) -> ControlFlow<()> + Sync),
    ) -> Result<u64, VolumeError> {
        let smb_path = self.to_smb_path(target)?;
        log::debug!(
            "SmbVolume::write_at_offset: {} from byte {at}",
            LogPrivate::file_path(&smb_path)
        );
        // The lease (and the transfer slot it holds) lives to the end of the write.
        let TransferLease {
            tree,
            conn,
            ran_on,
            on: _held,
        } = self.transfer_lease().await?;
        let mut writer = match tree.create_file_writer_at(conn, &smb_path, at).await {
            Err(e) if is_behind_dfs_link(&e) => return Err(VolumeError::NotSupported),
            opened => self.handle_smb_result("write_at_offset(open)", &smb_path, ran_on, opened)?,
        };
        while let Some(chunk) = stream.next_chunk().await {
            let chunk = match chunk {
                Ok(chunk) => chunk,
                Err(e) => {
                    let _ = writer.abort().await;
                    return Err(e);
                }
            };
            let wrote = writer.write_chunk(&chunk).await;
            if let Err(e) = self.handle_smb_result("write_at_offset(write_chunk)", &smb_path, ran_on, wrote) {
                let _ = writer.abort().await;
                return Err(e);
            }
            // What the server acknowledged, as `write_from_stream` reports it,
            // and the cancel poll.
            if on_progress(writer.bytes_written()).is_break() {
                let _ = writer.abort().await;
                return Err(VolumeError::Cancelled("Operation cancelled by user".into()));
            }
        }
        // `finish()` drains the window, FLUSHes, and closes.
        let finished = writer.finish().await;
        let written = self.handle_smb_result("write_at_offset(finish)", &smb_path, ran_on, finished)?;
        let _ = on_progress(written);
        Ok(written)
    }
}
