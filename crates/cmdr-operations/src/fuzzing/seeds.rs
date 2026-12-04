//! The hand-written programs, listed as code so the corpus stays reviewable:
//! one per backend row, each reaching the route that row's personality picks,
//! plus a few that run every step kind built so far.

use super::personality::{Backend, Pair, Personality};
use super::program::{
    Barriers, Interrupt, InterruptKind, Layout, Preview, Program, Step, StepKind, World, ZipEditKind, ZipOn,
};
use super::scripted_volume::Side;
use crate::types::ConflictResolution;

/// One listed program, and the volume call its route shows in the trace.
pub(crate) struct Seed {
    /// A name a failure prints.
    pub(crate) name: &'static str,
    /// Builds the program.
    pub(crate) program: fn() -> Program,
    /// What the trace must show for the program to have reached its route.
    pub(crate) witness: &'static [Witness],
}

/// What in the call trace shows a seed reached its route.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Witness {
    /// A call to this `Volume` method on this side.
    Calls(Side, &'static str),
    /// No call to this method on this side.
    Never(Side, &'static str),
}

/// A personality with no knob drawn.
fn bare(backend: Backend) -> u16 {
    Personality::normalize(backend as u16).encode()
}

fn world(layout: Layout, pair: Pair, files: u8, seed: u16) -> World {
    World {
        layout,
        pair,
        zip: ZipOn::Neither,
        files,
        barriers: Barriers::EveryNote,
        seed,
    }
}

fn two(a: Backend, b: Backend) -> Pair {
    Pair::normalize(bare(a), bare(b), false)
}

fn same(a: Backend) -> Pair {
    Pair::normalize(bare(a), 0, true)
}

/// A step with every selector at its first value.
fn step(kind: StepKind, side: Side, sources: u8, to: u8, policy: ConflictResolution) -> Step {
    Step {
        kind,
        side,
        sources,
        to,
        policy,
        answer: ConflictResolution::Skip,
        apply_to_all: false,
        preview: Preview::Miss,
        zip_edit: ZipEditKind::Delete,
        interrupt: Interrupt {
            kind: InterruptKind::None,
            k: 0,
        },
    }
}

/// A mirrored world: every name clashes, so an Overwrite lands on a file.
fn overwrite_onto(dest: Backend) -> Program {
    Program {
        world: world(Layout::Mirrored, two(Backend::Mtp, dest), 3, 7),
        steps: vec![step(StepKind::Copy, Side::A, 0b111, 0, ConflictResolution::Overwrite)],
    }
}

/// A copy within one volume, onto its inbox.
fn copy_within(backend: Backend) -> Program {
    Program {
        world: world(Layout::Nested, same(backend), 4, 11),
        steps: vec![step(StepKind::Copy, Side::A, 0b1, 2, ConflictResolution::Rename)],
    }
}

/// Every listed seed.
pub(crate) const SEEDS: &[Seed] = &[
    Seed {
        name: "a local disk copies onto a share",
        program: || Program {
            world: world(Layout::Nested, two(Backend::Local, Backend::Smb), 5, 3),
            steps: vec![step(StepKind::Copy, Side::A, 0b0111, 0, ConflictResolution::Stop)],
        },
        witness: &[Witness::Calls(Side::B, "write_from_stream")],
    },
    Seed {
        name: "an Overwrite onto SMB replaces in one step",
        program: || overwrite_onto(Backend::Smb),
        witness: &[
            Witness::Calls(Side::B, "write_from_stream"),
            Witness::Never(Side::B, "delete"),
        ],
    },
    Seed {
        name: "a copy within one SMB share runs on the server",
        program: || copy_within(Backend::Smb),
        witness: &[Witness::Calls(Side::A, "copy_on_server")],
    },
    Seed {
        name: "a copy within one SFTP server runs on the server",
        program: || copy_within(Backend::Sftp),
        witness: &[Witness::Calls(Side::A, "copy_on_server")],
    },
    Seed {
        name: "an Overwrite onto SFTP swaps the original through an aside",
        program: || overwrite_onto(Backend::Sftp),
        witness: &[
            Witness::Calls(Side::B, "write_from_stream"),
            Witness::Calls(Side::B, "delete"),
        ],
    },
    Seed {
        name: "a WebDAV destination takes known-length writes",
        program: || Program {
            world: world(Layout::Flat, two(Backend::Smb, Backend::Webdav), 4, 5),
            steps: vec![step(StepKind::Copy, Side::A, 0b1111, 1, ConflictResolution::Skip)],
        },
        witness: &[Witness::Calls(Side::B, "write_from_stream")],
    },
    Seed {
        name: "an Overwrite onto S3 publishes in place",
        program: || overwrite_onto(Backend::S3),
        witness: &[
            Witness::Calls(Side::B, "write_from_stream"),
            Witness::Never(Side::B, "rename"),
        ],
    },
    Seed {
        name: "a move within one S3 bucket copies, then deletes",
        program: || Program {
            world: world(Layout::Nested, same(Backend::S3), 4, 13),
            steps: vec![step(StepKind::Move, Side::A, 0b1, 1, ConflictResolution::Skip)],
        },
        witness: &[Witness::Calls(Side::A, "delete")],
    },
    Seed {
        name: "an Overwrite onto NFS replaces in one step",
        program: || overwrite_onto(Backend::Nfs),
        witness: &[
            Witness::Calls(Side::B, "write_from_stream"),
            Witness::Never(Side::B, "delete"),
        ],
    },
    Seed {
        name: "an MTP source feeds a serial window across to SMB",
        program: || Program {
            world: world(Layout::Flat, two(Backend::Mtp, Backend::Smb), 5, 17),
            steps: vec![step(StepKind::Move, Side::A, 0b0111, 0, ConflictResolution::Rename)],
        },
        witness: &[Witness::Calls(Side::A, "delete")],
    },
    Seed {
        name: "a copy within one ADB phone runs on the device",
        program: || copy_within(Backend::Adb),
        witness: &[Witness::Calls(Side::A, "copy_on_server")],
    },
    Seed {
        name: "a touch, a delete, and a cross move in one program",
        program: || Program {
            world: world(Layout::Deep, two(Backend::Smb, Backend::Nfs), 8, 23),
            steps: vec![
                step(StepKind::Touch, Side::B, 1, 0, ConflictResolution::Stop),
                step(StepKind::Copy, Side::B, 0b11, 1, ConflictResolution::OverwriteOlder),
                step(StepKind::Delete, Side::A, 0b100, 0, ConflictResolution::Stop),
                step(StepKind::Move, Side::A, 0b1011, 0, ConflictResolution::OverwriteSmaller),
            ],
        },
        witness: &[
            Witness::Calls(Side::A, "delete_with_cancel"),
            Witness::Calls(Side::A, "delete"),
        ],
    },
];
