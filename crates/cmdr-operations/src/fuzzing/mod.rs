//! The generated write-sequences harness (#881): each side of a volume pair is
//! an `InMemoryVolume` playing a real backend's personality
//! (`personality.rs`), under a wrapper that traces every call the engine makes
//! (`scripted_volume.rs`). An input decodes to a [`Program`](program::Program)
//! (`program.rs`): a starting world (`world.rs`) and steps that
//! [`run_program`](run::run_program) drives through the engine's managed starts
//! on one paused runtime (`run.rs`). How it fits together: `DETAILS.md` beside
//! this file.

#![cfg_attr(
    not(test),
    allow(
        dead_code,
        reason = "a non-test `fuzzing` build reaches only what the fuzz entry point calls"
    )
)]

mod interrupt;
mod judge;
mod personality;
mod program;
mod run;
mod scripted_volume;
mod seeds;
mod sink;
mod world;

pub use program::MAX_INPUT_LEN;
