//! One crash cell per way a file reaches its name, each stopped at every state the app could die in,
//! and safe after the next launch. A mutant record names the cell that catches it
//! (`cells.mutants.json`), so ❌ never rename one without its record.

use cmdr_fs::staging::STAGING_ASIDE_MARKER;

use super::check::Launched;
use super::seeds_tests::failing;
use crate::fuzzing::personality::{Backend, Pair};
use crate::fuzzing::program::{Layout, Program, StepKind};
use crate::fuzzing::run::run_program;
use crate::fuzzing::scripted_volume::Side;
use crate::fuzzing::seeds::{step, world};
use crate::types::ConflictResolution::{self as Policy, Overwrite, Stop};

/// SMB's compound write for a small file (`../DETAILS.md` § "Personalities", bit 5).
const IN_ONE_REQUEST: u16 = 1 << 5;

/// A phone's files copied onto a server playing `to`, every clash answered with `policy`; under Stop,
/// each is asked about and replaced.
fn copy_onto(to: u16, layout: Layout, files: u8, seed: u16, sources: u8, policy: Policy) -> Program {
    let mut copy = step(StepKind::Copy, Side::A, sources, 0, policy);
    copy.answer = Overwrite;
    Program {
        world: world(layout, Pair::normalize(Backend::Mtp as u16, to, false), files, seed),
        steps: vec![copy],
    }
}

/// The launch after the crash only: a second crash meets an open finding (`seeds_tests.rs`).
fn crash_everywhere(program: &Program) {
    let (failures, looked) = failing(program, Launched::Once);
    if let Some(first) = failures.first() {
        panic!("{}", first.message);
    }
    assert!(
        looked.sweeps > 0,
        "no crash left a launch anything to settle: {looked:?}"
    );
}

macro_rules! cells {
    ($($name:ident: $program:expr;)*) => {
        $(
            #[test]
            fn $name() {
                crash_everywhere(&$program);
            }
        )*
    };
}

cells! {
    // Three new files, each staged under a name of its own.
    files_onto_a_share: copy_onto(Backend::Smb as u16, Layout::Nested, 5, 3, 0b0111, Stop);
    // The same, the server renaming each one as it takes it (#2117).
    small_files_onto_a_share: small_files();
    // The original goes in the one step that brings the new file (#445).
    an_overwrite_in_one_step: copy_onto(Backend::Smb as u16, Layout::Mirrored, 3, 7, 0b111, Overwrite);
    // The original steps aside, and goes once the new file has its name.
    an_overwrite_through_an_aside: copy_onto(Backend::Sftp as u16, Layout::Mirrored, 3, 7, 0b111, Overwrite);
    // `/a` is a folder on the phone and a file on the server, which steps aside until the folder is whole.
    a_folder_in_a_files_place: a_folder_onto_a_file();
}

fn a_folder_onto_a_file() -> Program {
    copy_onto(Backend::Sftp as u16, Layout::Nested, 4, 14, 0b10, Stop)
}

fn small_files() -> Program {
    copy_onto(Backend::Smb as u16 | IN_ONE_REQUEST, Layout::Nested, 5, 3, 0b0111, Stop)
}

/// The cells are what they're called: a small file is renamed right after its write, an Overwrite in
/// one step sets nothing aside, and the folder does meet a file.
#[test]
fn each_cell_goes_its_own_way() {
    let small = run_program(&small_files()).calls;
    let write = small.iter().position(|call| call.method == "write_from_stream");
    let [write, landing] = &small[write.expect("a write")..][..2] else {
        unreachable!("two calls")
    };
    assert_eq!((landing.method, &landing.paths[0]), ("rename", &write.paths[0]));

    let in_one_step = copy_onto(Backend::Smb as u16, Layout::Mirrored, 3, 7, 0b111, Overwrite);
    let calls = run_program(&in_one_step).calls;
    let mut paths = calls.iter().flat_map(|call| &call.paths);
    assert!(!paths.any(|path| path.wire().contains(STAGING_ASIDE_MARKER)));

    let ran = run_program(&a_folder_onto_a_file());
    let held = &ran.steps[0].held_before;
    assert!(ran.steps[0].resolved.contains("\"/a\""), "{}", ran.steps[0].resolved);
    assert!(held.contains(&(Side::A, "/a".to_owned(), true)));
    assert!(held.contains(&(Side::B, "/a".to_owned(), false)));
}
