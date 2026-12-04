//! The hand-written programs, listed as code so the corpus stays reviewable:
//! one per backend row, each reaching the route that row's personality picks,
//! a few that run every step kind, one per interrupt kind, one per zip step
//! kind, and one per phase of a remote zip edit with a fault or a pause in it.

use super::personality::{Backend, OUTAGE_BIT, Pair, Personality};
use super::program::{
    Barriers, Fault, Interrupt, InterruptKind, Layout, Preview, Program, Step, StepKind, World, ZipEditKind, ZipOn,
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

/// A phone's three top-level files copied into a share's inbox, with
/// `interrupt` at call `k`: the step the interrupt seeds share. Uninterrupted,
/// its first file's write is call 11 and its rename call 12
/// (`interrupt_tests.rs` pins each firing).
pub(crate) fn interrupted_copy(dest: u16, kind: InterruptKind, k: u8) -> Program {
    let mut copy = step(StepKind::Copy, Side::A, 0b0111, 1, ConflictResolution::Rename);
    copy.interrupt = Interrupt { kind, k };
    Program {
        world: world(Layout::Flat, Pair::normalize(bare(Backend::Mtp), dest, false), 5, 17),
        steps: vec![copy],
    }
}

/// One zip step over an SMB share holding `/box.zip` (side A) and an SFTP
/// server beside it (side B): `side` is the end outside the archive, and
/// `edit` is read only by a `ZipEdit`.
pub(crate) fn zip_program(
    kind: StepKind,
    side: Side,
    sources: u8,
    policy: ConflictResolution,
    edit: ZipEditKind,
) -> Program {
    let mut zip_step = step(kind, side, sources, 0, policy);
    zip_step.zip_edit = edit;
    let mut world = world(Layout::Nested, two(Backend::Smb, Backend::Sftp), 5, 29);
    world.zip = ZipOn::A;
    Program {
        world,
        steps: vec![zip_step],
    }
}

/// A delete inside the zip on `backend` (side A) with `interrupt` at call
/// `k`: the edit seeds that land a fault or a pause in each phase. On SMB
/// (one-step replace) the edit's calls are the stale-temp reap's listing (0),
/// the pull (1), the upload (2), its flush (3), and the swap (4); on SFTP the
/// swap is the aside (4), the landing (5), and the aside's delete (6)
/// (`zip_steps_tests.rs` pins each).
pub(crate) fn zip_edit_phase(backend: Backend, kind: InterruptKind, k: u8) -> Program {
    let mut program = zip_program(
        StepKind::ZipEdit,
        Side::A,
        0b11,
        ConflictResolution::Skip,
        ZipEditKind::Delete,
    );
    program.world.pair = two(backend, Backend::Smb);
    program.steps[0].interrupt = Interrupt { kind, k };
    program
}

/// SMB, behind the outage double: a share whose session can drop.
pub(crate) fn smb_with_outage() -> u16 {
    Personality::normalize(bare(Backend::Smb) | OUTAGE_BIT).encode()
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
        name: "a move of a folder within one S3 bucket copies, then deletes",
        program: || Program {
            world: world(Layout::Deep, same(Backend::S3), 8, 23),
            steps: vec![step(StepKind::Move, Side::A, 0b111, 3, ConflictResolution::Skip)],
        },
        witness: &[Witness::Calls(Side::A, "delete"), Witness::Never(Side::A, "rename")],
    },
    Seed {
        name: "a move of a file within one S3 bucket is one rename",
        program: || Program {
            world: world(Layout::Nested, same(Backend::S3), 4, 13),
            steps: vec![step(StepKind::Move, Side::A, 0b1, 1, ConflictResolution::Skip)],
        },
        witness: &[Witness::Calls(Side::A, "rename"), Witness::Never(Side::A, "delete")],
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
    Seed {
        name: "a write that fails is retried for its file",
        program: || interrupted_copy(bare(Backend::Smb), InterruptKind::Fail(Fault::Io), 11),
        witness: &[Witness::Calls(Side::B, "write_from_stream")],
    },
    Seed {
        name: "a cancel after the first landing keeps it",
        program: || interrupted_copy(bare(Backend::Smb), InterruptKind::Cancel, 13),
        witness: &[Witness::Calls(Side::B, "rename"), Witness::Never(Side::B, "delete")],
    },
    Seed {
        name: "a rollback after the first landing takes it back",
        program: || interrupted_copy(bare(Backend::Smb), InterruptKind::CancelWithRollback, 13),
        witness: &[Witness::Calls(Side::B, "delete")],
    },
    Seed {
        name: "a pause holds the copy until its resume",
        program: || interrupted_copy(bare(Backend::Smb), InterruptKind::PauseThenResume, 13),
        witness: &[Witness::Calls(Side::B, "flush_writes")],
    },
    Seed {
        name: "a paused copy cancelled keeps what landed",
        program: || interrupted_copy(bare(Backend::Smb), InterruptKind::PauseThenCancel, 13),
        witness: &[Witness::Calls(Side::B, "rename"), Witness::Never(Side::B, "delete")],
    },
    Seed {
        name: "a session blip mid-write reconnects and carries on",
        program: || interrupted_copy(smb_with_outage(), InterruptKind::SessionBlip, 11),
        witness: &[Witness::Calls(Side::B, "attempt_reconnect")],
    },
    Seed {
        name: "a session gone mid-write fails the copy, and the next copy reconnects",
        program: || {
            let mut program = interrupted_copy(smb_with_outage(), InterruptKind::SessionGone, 11);
            program
                .steps
                .push(step(StepKind::Copy, Side::A, 0b0111, 1, ConflictResolution::Rename));
            program
        },
        witness: &[Witness::Calls(Side::B, "attempt_reconnect")],
    },
    Seed {
        name: "a cut-off upload to WebDAV lands late and the recheck takes it",
        program: || interrupted_copy(bare(Backend::Webdav), InterruptKind::LateLanding, 0),
        witness: &[Witness::Calls(Side::B, "delete")],
    },
    Seed {
        name: "a copy into a zip on a share pulls it, rewrites it, and swaps it in",
        program: || {
            zip_program(
                StepKind::CopyIntoZip,
                Side::B,
                0b11,
                ConflictResolution::Rename,
                ZipEditKind::Delete,
            )
        },
        witness: &[
            Witness::Calls(Side::A, "write_from_stream"),
            Witness::Calls(Side::A, "rename"),
            Witness::Never(Side::B, "delete"),
        ],
    },
    Seed {
        name: "a move into a zip removes its sources once the swap lands",
        program: || {
            zip_program(
                StepKind::MoveIntoZip,
                Side::B,
                0b11,
                ConflictResolution::Rename,
                ZipEditKind::Delete,
            )
        },
        witness: &[Witness::Calls(Side::A, "rename"), Witness::Calls(Side::B, "delete")],
    },
    Seed {
        name: "a copy out of a zip reads its entries in place",
        program: || {
            zip_program(
                StepKind::CopyOutOfZip,
                Side::B,
                0b11,
                ConflictResolution::Rename,
                ZipEditKind::Delete,
            )
        },
        witness: &[
            Witness::Calls(Side::A, "read_range"),
            Witness::Calls(Side::B, "write_from_stream"),
            Witness::Never(Side::A, "write_from_stream"),
        ],
    },
    Seed {
        name: "a move out of a zip extracts, then rewrites the zip without it",
        program: || {
            zip_program(
                StepKind::MoveOutOfZip,
                Side::B,
                0b11,
                ConflictResolution::Rename,
                ZipEditKind::Delete,
            )
        },
        witness: &[
            Witness::Calls(Side::B, "write_from_stream"),
            Witness::Calls(Side::A, "write_from_stream"),
        ],
    },
    Seed {
        name: "a delete inside a zip rewrites it",
        program: || {
            zip_program(
                StepKind::ZipEdit,
                Side::A,
                0b11,
                ConflictResolution::Skip,
                ZipEditKind::Delete,
            )
        },
        witness: &[Witness::Calls(Side::A, "write_from_stream")],
    },
    Seed {
        name: "a rename inside a zip rewrites it",
        program: || {
            zip_program(
                StepKind::ZipEdit,
                Side::A,
                0b11,
                ConflictResolution::Skip,
                ZipEditKind::Rename,
            )
        },
        witness: &[Witness::Calls(Side::A, "write_from_stream")],
    },
    Seed {
        name: "a new folder inside a zip rewrites it",
        program: || {
            zip_program(
                StepKind::ZipEdit,
                Side::A,
                0b11,
                ConflictResolution::Skip,
                ZipEditKind::Mkdir,
            )
        },
        witness: &[Witness::Calls(Side::A, "write_from_stream")],
    },
    Seed {
        name: "a delete inside a zip in an S3 bucket swaps by a rename that copies",
        program: || {
            let mut program = zip_program(
                StepKind::ZipEdit,
                Side::A,
                0b11,
                ConflictResolution::Skip,
                ZipEditKind::Delete,
            );
            program.world.pair = two(Backend::S3, Backend::Sftp);
            program
        },
        witness: &[
            Witness::Calls(Side::A, "write_from_stream"),
            Witness::Calls(Side::A, "rename"),
        ],
    },
    Seed {
        name: "a move into a zip in an S3 bucket removes its sources once the swap lands",
        program: || {
            let mut program = zip_program(
                StepKind::MoveIntoZip,
                Side::B,
                0b11,
                ConflictResolution::Rename,
                ZipEditKind::Delete,
            );
            program.world.pair = two(Backend::S3, Backend::Sftp);
            program
        },
        witness: &[Witness::Calls(Side::A, "rename"), Witness::Calls(Side::B, "delete")],
    },
    Seed {
        name: "a zip edit whose pull fails leaves the zip as it was",
        program: || zip_edit_phase(Backend::Smb, InterruptKind::Fail(Fault::Io), 1),
        witness: &[Witness::Never(Side::A, "write_from_stream")],
    },
    Seed {
        name: "a zip edit paused while it applies holds on the gate, then cancelled keeps the zip",
        program: || zip_edit_phase(Backend::Smb, InterruptKind::PauseThenCancel, 1),
        witness: &[Witness::Never(Side::A, "write_from_stream")],
    },
    Seed {
        name: "a zip edit whose upload fails leaves the zip as it was",
        program: || zip_edit_phase(Backend::Smb, InterruptKind::Fail(Fault::StorageFull), 2),
        witness: &[Witness::Never(Side::A, "rename")],
    },
    Seed {
        name: "a zip edit whose one-step swap is refused keeps the original",
        program: || zip_edit_phase(Backend::Smb, InterruptKind::Fail(Fault::PermissionDenied), 4),
        witness: &[Witness::Calls(Side::A, "rename")],
    },
    Seed {
        name: "a zip edit whose landing after the aside is refused puts the original back",
        program: || zip_edit_phase(Backend::Sftp, InterruptKind::Fail(Fault::Io), 5),
        witness: &[Witness::Calls(Side::A, "rename")],
    },
];
