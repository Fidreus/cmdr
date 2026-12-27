//! Linux: neither a mark for downloaded files that anything heeds, nor an App Nap.

use std::fs::Metadata;
use std::io;
use std::path::Path;

use super::Stamp;

pub(crate) struct Awake;

pub(crate) fn mark_downloaded(_file: &Path) -> io::Result<()> {
    Ok(())
}

pub(crate) fn stay_awake() -> Awake {
    Awake
}

/// ❗ None: a second store into the same page of a shared mapping changes the content and nothing in `Metadata`.
pub(in crate::remote_edit) fn stamp(_metadata: &Metadata) -> Option<Stamp> {
    None
}

#[cfg(test)]
mod tests {
    use std::os::fd::AsRawFd as _;
    use std::time::Duration;

    use super::*;
    use crate::test_support::TestDir;

    /// A database or an editor that maps its file: the first store dates it, and the next one doesn't.
    #[test]
    fn no_stamp_vouches_for_a_file_that_was_written_through_a_mapping() {
        const LEN: usize = 4096;
        let dir = TestDir::new("remote-edit-stamp");
        let copy = dir.join("site.conf");
        std::fs::write(&copy, [b'a'; LEN]).expect("written");
        let file = std::fs::OpenOptions::new().read(true).write(true).open(&copy);
        let file = file.expect("opens");
        let access = libc::PROT_READ | libc::PROT_WRITE;
        // SAFETY: a fresh shared mapping of a file that's `LEN` long and stays so.
        let page = unsafe { libc::mmap(std::ptr::null_mut(), LEN, access, libc::MAP_SHARED, file.as_raw_fd(), 0) };
        assert_ne!(page, libc::MAP_FAILED);
        // SAFETY: `page` is mapped for writing until the `munmap` below.
        let store = |byte: u8| unsafe { page.cast::<u8>().write_volatile(byte) };
        let look = || stamp(&std::fs::symlink_metadata(&copy).expect("it's there"));
        store(b'b');
        // allowed-test-sleep: several ticks of the disk's clock, so a store that dates the file would show
        std::thread::sleep(Duration::from_millis(50));
        let before = look();
        store(b'c');
        let after = look();
        assert_eq!(std::fs::read(&copy).expect("reads")[0], b'c');
        assert!(before.is_none() || before != after, "{before:?}");
        // SAFETY: what `mmap` returned, unmapped once, and nothing uses it after.
        unsafe { libc::munmap(page, LEN) };
    }
}
