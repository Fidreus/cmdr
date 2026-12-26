//! The copy a server makes itself (`FSCTL_SRV_COPYCHUNK`): a key for the open source, then
//! the ranges to copy from it.

use cmdr_fs::ignore_poison::IgnorePoison;
use smb2::msg::copychunk::{RESUME_KEY_LEN, SrvCopychunkCopy, SrvCopychunkResponse, SrvRequestResumeKeyResponse};
use smb2::msg::ioctl::{FSCTL_SRV_COPYCHUNK, FSCTL_SRV_REQUEST_RESUME_KEY, IoctlRequest, IoctlResponse};
use smb2::pack::{Pack, ReadCursor, Unpack, WriteCursor};
use smb2::types::status::NtStatus;

use super::{Client, Reply};

impl Client<'_> {
    pub(super) fn control(&mut self, id: u64, request: &IoctlRequest) -> Reply {
        match request.ctl_code {
            FSCTL_SRV_REQUEST_RESUME_KEY => {
                // The key is the source's handle, which is all it has to name.
                let mut resume_key = [0; RESUME_KEY_LEN];
                resume_key[..8].copy_from_slice(&id.to_le_bytes());
                done(request, &SrvRequestResumeKeyResponse { resume_key })
            }
            FSCTL_SRV_COPYCHUNK => {
                let mut input = ReadCursor::new(&request.input_data);
                self.copy_ranges(id, request, &SrvCopychunkCopy::unpack(&mut input).expect("a COPYCHUNK"))
            }
            _ => Reply::refused(NtStatus::NOT_SUPPORTED),
        }
    }

    fn copy_ranges(&mut self, to: u64, request: &IoctlRequest, copy: &SrvCopychunkCopy) -> Reply {
        let from = u64::from_le_bytes(copy.source_key[..8].try_into().expect("eight bytes of the key"));
        let Some(source) = self.handles.get(&from) else {
            return Reply::refused(NtStatus::OBJECT_NAME_NOT_FOUND);
        };
        let bytes = self.shared.shares.lock_ignore_poison()[&source.share]
            .get(&source.path)
            .and_then(|node| node.data.clone())
            .unwrap_or_default();
        let mut total = 0;
        for chunk in &copy.chunks {
            let start = usize::try_from(chunk.source_offset).expect("a test file fits memory");
            let Some(range) = bytes.get(start..start + chunk.length as usize) else {
                return Reply::refused(NtStatus::INVALID_PARAMETER);
            };
            if let refused @ Reply::Body(status, _) = self.write(to, chunk.target_offset, range)
                && status.is_error()
            {
                return refused;
            }
            total += chunk.length;
        }
        done(
            request,
            &SrvCopychunkResponse {
                chunks_written: u32::try_from(copy.chunks.len()).expect("a few ranges"),
                chunk_bytes_written: 0,
                total_bytes_written: total,
            },
        )
    }
}

fn done(request: &IoctlRequest, output: &dyn Pack) -> Reply {
    let mut out = WriteCursor::new();
    output.pack(&mut out);
    Reply::ok(IoctlResponse {
        ctl_code: request.ctl_code,
        file_id: request.file_id,
        flags: 0,
        output_data: out.into_inner(),
    })
}
