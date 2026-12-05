//! A route's detector says what the step did and nothing it didn't: the two
//! drivers and the two Overwrite landings exclude each other.

use super::{Route, reached};
use crate::fuzzing::run::run_program;
use crate::fuzzing::seeds::SEEDS;

fn routes_of(name: &str) -> std::collections::BTreeSet<Route> {
    let seed = SEEDS
        .iter()
        .find(|seed| seed.name == name)
        .unwrap_or_else(|| panic!("no seed named {name}"));
    let program = (seed.program)();
    reached(&program, &run_program(&program))
}

#[test]
fn a_wide_window_runs_the_concurrent_driver_and_a_phone_the_serial_one() {
    let wide = routes_of("three files across to a wide window run side by side");
    assert!(wide.contains(&Route::ConcurrentDriver), "{wide:?}");
    assert!(!wide.contains(&Route::SerialDriver), "{wide:?}");
    let phone = routes_of("an MTP source feeds a serial window across to SMB");
    assert!(phone.contains(&Route::SerialDriver), "{phone:?}");
    assert!(!phone.contains(&Route::ConcurrentDriver), "{phone:?}");
}

#[test]
fn an_overwrite_lands_in_one_step_or_through_an_aside_never_both() {
    let smb = routes_of("an Overwrite onto SMB replaces in one step");
    assert!(!smb.contains(&Route::SwapThroughAside), "{smb:?}");
    let sftp = routes_of("an Overwrite onto SFTP swaps the original through an aside");
    assert!(!sftp.contains(&Route::OneStepReplace), "{sftp:?}");
    let s3 = routes_of("an Overwrite onto S3 publishes in place");
    assert!(!s3.contains(&Route::StagedWrite), "{s3:?}");
}
