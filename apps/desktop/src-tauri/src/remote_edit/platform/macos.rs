//! macOS: the quarantine attribute, which Gatekeeper reads, and an `NSProcessInfo` activity.

use std::io;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use objc2::rc::Retained;
use objc2::runtime::{NSObjectProtocol, ProtocolObject};
use objc2_foundation::{NSActivityOptions, NSProcessInfo, NSString};

const QUARANTINE: &str = "com.apple.quarantine";

/// `flags;when;app;id`, as a browser writes it: 0x01 says downloaded, 0x80 that nobody has said yes to
/// opening it yet. ❌ No server in it.
fn mark(now: u64) -> String {
    format!("0081;{now:08x};Cmdr;")
}

/// Fails on a disk without extended attributes, where no download has the mark.
pub(crate) fn mark_downloaded(file: &Path) -> io::Result<()> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs());
    xattr::set(file, QUARANTINE, mark(now).as_bytes())
}

/// An activity macOS knows of, ended on drop.
pub(crate) struct Awake(Retained<ProtocolObject<dyn NSObjectProtocol>>);

// SAFETY: the token is opaque: it's only ever retained, released, and handed back to
// `NSProcessInfo.endActivity:`, and Apple documents `NSProcessInfo` as thread-safe, tokens from
// `beginActivityWithOptions:reason:` included.
unsafe impl Send for Awake {}

/// Naps are off, and the computer may still go to sleep.
pub(crate) fn stay_awake() -> Awake {
    let options = NSActivityOptions::UserInitiatedAllowingIdleSystemSleep;
    let reason = NSString::from_str("Files on servers are being edited");
    Awake(NSProcessInfo::processInfo().beginActivityWithOptions_reason(options, &reason))
}

impl Drop for Awake {
    fn drop(&mut self) {
        // SAFETY: `self.0` is the token `beginActivityWithOptions:reason:` returned, and it's ended once, here.
        unsafe { NSProcessInfo::processInfo().endActivity(&self.0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TestDir;

    #[test]
    fn a_downloaded_file_carries_the_mark_gatekeeper_reads() {
        let dir = TestDir::new("remote-edit-mark");
        let file = dir.join("tool.command");
        std::fs::write(&file, "#!/bin/sh").expect("written");
        mark_downloaded(&file).expect("marked");
        let mark = xattr::get(&file, QUARANTINE).expect("reads").expect("there");
        assert!(mark.starts_with(b"0081;"), "{mark:?}");
    }

    #[test]
    fn an_activity_begins_and_ends_on_any_thread() {
        let awake = stay_awake();
        std::thread::spawn(move || drop(awake)).join().expect("no exception");
    }
}
