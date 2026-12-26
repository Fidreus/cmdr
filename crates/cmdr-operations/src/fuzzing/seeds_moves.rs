//! The seeds of moves (`DETAILS.md` § "Seeds and the replay"): an agent's onto names that clash and onto
//! its own copy, a merge whose new name is taken, and moves between two servers that clear their
//! originals side by side. Listed in `SEEDS` beside the rest.

use super::super::personality::{Backend, Pair, Personality};
use super::super::program::{Interrupt, InterruptKind, Layout, Program, StepKind};
use super::super::scripted_volume::Side;
use super::{WIDEST_WINDOW, bare, same, smb_with_outage, step, two, world};
use crate::types::ConflictResolution;

/// An agent's move of three picks from an SMB share to an SFTP server, in a mirrored world where
/// every name meets one at the destination (`StartAnswers`: every clash is skipped, nothing parks
/// on a person), with `interrupt` at call `k`. The harness drives the volume engine, and a move
/// between two volumes copies and sweeps each file; a folder meeting a folder on a move that
/// renames, and the local staged move's retraction, are the local engines' (`DETAILS.md` § "Scope").
pub(crate) fn agent_move_onto_clashes(interrupt: Interrupt) -> Program {
    let mut moved = step(StepKind::Move, Side::A, 0b0111, 0, ConflictResolution::Skip);
    moved.interrupt = interrupt;
    let mut world = world(Layout::Nested, two(Backend::Smb, Backend::Sftp), 5, 31);
    world.agent = true;
    Program {
        world,
        steps: vec![moved],
    }
}

/// On one volume of `backend`, an agent copies `/album` into `/docs`, then moves it onto that copy:
/// the folder clash an agent's move inside one volume skips whole. The move keeps both, so a merge would rename
/// every file out of the folder; under a Skip each one meets its own copy, and a wrong merge would
/// change nothing.
pub(crate) fn agent_move_onto_its_copy(backend: Backend) -> Program {
    let mut world = world(Layout::Mirrored, same(backend), 8, 767);
    world.agent = true;
    Program {
        world,
        steps: vec![
            step(StepKind::Copy, Side::A, 0b10, 15, ConflictResolution::Skip),
            step(StepKind::Move, Side::A, 0b10, 3, ConflictResolution::Rename),
        ],
    }
}

/// On one share, `/album` is copied into `/docs` and then moved onto that copy keeping both, so
/// every file in it takes a new name. A colleague puts a file at the first of those names, right
/// after Cmdr found it free.
pub(crate) fn a_merge_whose_new_name_is_taken(backend: Backend) -> Program {
    let mut program = agent_move_onto_its_copy(backend);
    program.world.agent = false;
    program.steps[1].interrupt = Interrupt {
        kind: InterruptKind::NameTaken,
        k: 0,
    };
    program
}

/// A move of `/album`, which holds two files, between two servers that take several
/// requests at a time, `kind` at call `k`. Its originals go side by side: a look at each, then a delete
/// of each.
pub(crate) fn move_off_a_wide_share(kind: InterruptKind, k: u8) -> Program {
    let mut moved = step(StepKind::Move, Side::A, 0b100, 0, ConflictResolution::Rename);
    moved.interrupt = Interrupt { kind, k };
    let share = Personality::normalize(smb_with_outage() | WIDEST_WINDOW).encode();
    let server = Personality::normalize(bare(Backend::Sftp) | WIDEST_WINDOW).encode();
    Program {
        world: world(Layout::Nested, Pair::normalize(share, server, false), 6, 23),
        steps: vec![moved],
    }
}

/// [`move_off_a_wide_share`] with the connection lost at a delete while the one beside it is still to go,
/// then the folder's move back, cancelled at the third delete of four.
pub(crate) fn there_and_back_between_wide_servers() -> Program {
    let mut program = move_off_a_wide_share(InterruptKind::SessionBlip, 29);
    let mut back = step(StepKind::Move, Side::B, 0b100, 0, ConflictResolution::Rename);
    back.interrupt = Interrupt {
        kind: InterruptKind::Cancel,
        k: 37,
    };
    program.steps.push(back);
    program
}
