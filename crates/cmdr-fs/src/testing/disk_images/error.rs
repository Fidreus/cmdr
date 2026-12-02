//! [`HarnessError`]: why a harness call didn't do what it was asked.

use std::io;
use std::path::PathBuf;

use super::facts::Refusal;
use super::runner::TOOL_DEADLINE;

/// Why a harness call didn't do what it was asked. `call` is the command line, for
/// the test's failure message.
#[derive(Debug, thiserror::Error)]
pub enum HarnessError {
    /// The tool couldn't be started.
    #[error("`{call}` couldn't start: {error}")]
    CouldNotStart {
        /// The command line.
        call: String,
        /// The spawn error.
        error: io::Error,
    },
    /// The tool didn't answer within the deadline and was SIGKILLed.
    #[error("`{call}` didn't answer within {deadline:?} and was killed", deadline = TOOL_DEADLINE)]
    TimedOut {
        /// The command line.
        call: String,
    },
    /// The tool exited nonzero, or a signal ended it.
    #[error("`{call}` exited with {code:?}: {stderr}")]
    Failed {
        /// The command line.
        call: String,
        /// The exit code, or `None` for a signal.
        code: Option<i32>,
        /// The tool's stderr, trimmed.
        stderr: String,
    },
    /// The runner refused to touch a disk it couldn't prove is this image's.
    #[error("refused `{call}`: {refusal}")]
    Refused {
        /// The command line, or the step that needed the proof.
        call: String,
        /// Why.
        refusal: Refusal,
    },
    /// The tool answered with a plist the harness couldn't read, or without a field
    /// it needs.
    #[error("couldn't read what `{call}` answered: {detail}")]
    Unreadable {
        /// The command line.
        call: String,
        /// What was missing or malformed.
        detail: String,
    },
    /// A detach answered success, but `hdiutil info` still listed the image
    /// [`TOOL_DEADLINE`] later.
    #[error("`hdiutil info` still lists {} {deadline:?} after its detach answered success", image.display(), deadline = TOOL_DEADLINE)]
    StillListed {
        /// The backing file.
        image: PathBuf,
    },
    /// A local file operation failed (the image's scratch directory, say).
    #[error("{0}")]
    Io(#[from] io::Error),
}

impl HarnessError {
    /// The refusal, when the runner refused.
    pub fn refusal(&self) -> Option<&Refusal> {
        match self {
            Self::Refused { refusal, .. } => Some(refusal),
            _ => None,
        }
    }

    /// Whether a create answered the way it does when something holds the image's
    /// transient device while it's being built.
    ///
    /// The tools offer only text here: the same exit code 1 covers every create failure.
    /// `hdiutil create` says "Resource busy" (verified on macOS 27.0.1, a read-only hold
    /// on the transient `/dev/rdiskN`, 4 of 4 creates, 2026-10-31); `diskutil image
    /// create blank` says it couldn't find the partition it just made, naming the whole
    /// disk (same hold, 8 of 8 APFS creates, 2026-11-03; none without it). The runner pins
    /// `LC_ALL=C`, and `real_images` snapshots both lines.
    pub(super) fn says_device_held(&self) -> bool {
        const HDIUTIL: &str = "hdiutil: create failed - Resource busy";
        const DISKUTIL: &str = "Error: Failed to create disk image: Newly created/modified partition disk not found : ";
        match self {
            Self::Failed { stderr, .. } => stderr.lines().any(|line| line == HDIUTIL || line.starts_with(DISKUTIL)),
            _ => false,
        }
    }
}
