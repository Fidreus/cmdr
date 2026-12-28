//! The app dying while it saves a file somebody edited: over the one on the server, beside it, and
//! inside a zip there, on every kind of server.

use super::check::{Launched, assert_every_crash_was_safe};
use super::save_run::{SaveTo, save};
use crate::fuzzing::personality::Backend;

/// The launch after the crash only: a second crash meets an open finding (`seeds_tests.rs`).
fn crash_everywhere(to: SaveTo) {
    for backend in Backend::ALL.into_iter().filter(|backend| *backend != Backend::Local) {
        let (pair, steps) = save(backend, to);
        let looked = assert_every_crash_was_safe(pair, &steps, Launched::Once);
        // An object store takes the new version in one step, with nothing for a launch to settle.
        let publishes_whole = backend.row().publishes_whole;
        assert_eq!(looked.sweeps == 0, publishes_whole, "{backend:?}: {looked:?}");
        assert!(looked.states >= 2, "{backend:?}: {looked:?}");
    }
}

#[test]
fn a_crash_while_a_save_goes_over_its_file_leaves_one_whole_version() {
    crash_everywhere(SaveTo::Over);
}

#[test]
fn a_crash_while_a_save_goes_beside_its_file_leaves_the_file_alone() {
    crash_everywhere(SaveTo::Beside);
}

#[test]
fn a_crash_while_a_save_goes_into_a_zip_leaves_one_whole_zip() {
    crash_everywhere(SaveTo::OverInZip);
}
