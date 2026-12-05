//! The stream under [`super::ReadDir`], per OS: libc's `DIR` on macOS and Linux (whose
//! `std` reader panics on a refused close), `std`'s own on Windows (`FindClose`'s answer
//! is only `debug_assert`ed there) and in the browser build (which lists nothing).

use std::io;
use std::path::Path;

#[cfg_attr(target_os = "macos", path = "macos.rs")]
#[cfg_attr(target_os = "linux", path = "linux.rs")]
#[cfg_attr(target_os = "windows", path = "windows.rs")]
#[cfg_attr(target_family = "wasm", path = "wasm.rs")]
mod imp;

#[cfg(unix)]
mod unix;

#[cfg(any(target_os = "windows", target_family = "wasm"))]
mod std_reader;

const _: fn(&Path) -> io::Result<Stream> = Stream::open;
const _: fn(&mut Stream) -> Option<io::Result<RawEntry>> = Stream::next_raw;
const _: fn(&mut Stream) -> io::Result<()> = Stream::close;
const _: fn(&RawEntry, &Path) -> io::Result<std::fs::Metadata> = RawEntry::metadata;
const _: fn(&Path) -> io::Result<()> = remove_dir_all;

/// One listed entry: its `name`, its `kind` where the listing said, and its `metadata`
/// (not following a link) on request.
pub(super) use imp::RawEntry;
/// One open folder stream: `open`, then `next_raw` until `None` (an `Err` ends it), then
/// `close`, which answers the OS's verdict once and releases the stream whatever it says.
pub(super) use imp::Stream;
/// `std::fs::remove_dir_all`'s contract over the tolerant reader.
pub(super) use imp::remove_dir_all;

/// The test seam: a close the OS refuses, since no test can pull a drive.
#[cfg(all(unix, test))]
pub(super) use imp::{CLOSEDIR, Closer, remove_dir_all_closing_with};
