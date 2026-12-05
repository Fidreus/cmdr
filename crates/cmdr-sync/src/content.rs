//! Compares two files byte for byte, for `CompareBy::Content`. Host-only
//! (`cmdr_host`): it reads `cmdr_fs`'s `VolumeReadStream`s on the host's runtime.
//!
//! The contract (S2):
//!
//! - Reads both streams in lockstep, re-slicing chunks so differently sized reads
//!   line up, and stops at the first differing byte or a stream that ends early.
//! - Answers a [`ContentOutcome`](crate::model::ContentOutcome); a read that fails
//!   is `Unreadable(side)`, never `Differs`.
//! - Runs only for pairs whose sizes match (`Verdict::ContentPending`), can be
//!   cancelled between chunks, and reports bytes read for progress.
