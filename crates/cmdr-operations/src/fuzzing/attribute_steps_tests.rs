use cmdr_fs::metadata::{BitChange, DosAttributes, UserFlags};

use super::{INSIDE, Pick, change_of};
use crate::attributes::AttributesInside;
use crate::fuzzing::program::{Interrupt, InterruptKind, Preview, Step, StepKind, ZipEditKind};
use crate::fuzzing::scripted_volume::Side;
use crate::types::ConflictResolution;

fn blank() -> Step {
    Step {
        kind: StepKind::ChangeAttributes,
        side: Side::A,
        sources: 1,
        to: 0,
        policy: ConflictResolution::Stop,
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

/// A seed names its change by table indexes; the step's fields read back as exactly that.
#[test]
fn a_pick_reads_back_as_its_change() {
    for (inside, wanted) in INSIDE.iter().enumerate() {
        let step = Pick {
            mode: 1,
            flags: 2,
            dos: 3,
            inside,
        }
        .into_step(blank());
        let (change, reached) = change_of(&step);
        assert_eq!(reached, *wanted, "inside {inside}");
        assert_eq!(change.mode_bit(0o400), BitChange::Off, "u-rwx");
        assert_eq!(change.mode_bit(0o040), BitChange::Keep);
        assert_eq!(change.flag(UserFlags::LOCKED), BitChange::Off, "-Locked");
        assert_eq!(change.dos_attribute(DosAttributes::SYSTEM), BitChange::On, "+HS");
        assert!(!change.smart_execute());
    }
    assert_eq!(INSIDE[3], Some(AttributesInside::Folders));
}

/// Apply-to-all flips the table's smart execute, so both readings of `X` are reachable.
#[test]
fn apply_to_all_flips_smart_execute() {
    let plain = Pick {
        mode: 12,
        flags: 0,
        dos: 0,
        inside: 0,
    }
    .into_step(blank());
    assert!(!change_of(&plain).0.smart_execute());
    let flipped = Step {
        apply_to_all: true,
        ..plain
    };
    assert!(change_of(&flipped).0.smart_execute());
}
