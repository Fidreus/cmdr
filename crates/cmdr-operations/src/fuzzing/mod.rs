//! The generated write-sequences harness (#881): each side of a volume pair is
//! an `InMemoryVolume` playing a real backend's personality
//! (`personality.rs`), under a wrapper that traces every call the engine makes
//! (`scripted_volume.rs`). How it fits together: `DETAILS.md` beside this file.

#![cfg_attr(
    not(test),
    allow(
        dead_code,
        reason = "a non-test `fuzzing` build reaches only what the fuzz entry point calls"
    )
)]

mod personality;
mod scripted_volume;
