//! The app's answer to the agent tools' `Tags` seam: Finder color tags through the one write the
//! pane `tag` tool makes, journaled as one `tag` operation under the call's initiator (so
//! `operations_rollback` puts every file's prior tags back), with the open panes' rows refreshed.
//! Finder tags exist only on macOS: every other OS answers no seam, and `tag_items` answers
//! "unavailable" there (it isn't listed either: `Needs::ColorTags`).

mod platform;

/// The tag writer for this OS, or `None` where Finder tags don't exist.
pub(super) use platform::tag_writer;
