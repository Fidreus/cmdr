//! The open findings, each as the shortest program that meets it: red, and left out of the suite until
//! its fix lands. Run them with `--run-ignored only`. A fix takes the `#[ignore]` off, lowers the
//! seeds' numbers (`seeds_tests.rs`), and lets the fuzz target judge what waited for it
//! (`mod.rs::is_hunted`).

use super::check::Launched;
use super::seeds_tests::failing;
use crate::fuzzing::program::Program;

/// Every crash point of the program with these bytes is safe, after `launched`.
fn is_safe_everywhere(bytes: &[u8], launched: Launched) {
    let (failures, _) = failing(&Program::decode(bytes), launched);
    if let Some(first) = failures.first() {
        panic!("{} crash points: {}", failures.len(), first.message);
    }
}

#[test]
#[ignore = "finding 1 of the crash points (#881): red until its fix lands"]
fn finding_1() {
    is_safe_everywhere(
        &[
            0x01, 0x01, 0x00, 0x00, 0x00, 0xdb, 0xec, 0x4b, 0x05, 0x02, 0x06, 0x11, 0x00, 0x00,
        ],
        Launched::Once,
    );
}

#[test]
#[ignore = "finding 2 of the crash points (#881): red until its fix lands"]
fn finding_2() {
    is_safe_everywhere(
        &[
            0x00, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x00, 0xa0, 0x00, 0x20, 0x11, 0x00, 0x00,
        ],
        Launched::Twice,
    );
}

#[test]
#[ignore = "finding 3 of the crash points (#881): red until its fix lands"]
fn finding_3() {
    is_safe_everywhere(
        &[
            0x01, 0x00, 0x00, 0x14, 0x00, 0x60, 0x59, 0x2d, 0x90, 0xc2, 0x0c, 0x11, 0x05, 0x04,
        ],
        Launched::Once,
    );
}

#[test]
#[ignore = "finding 4 of the crash points (#881): red until its fix lands"]
fn finding_4() {
    is_safe_everywhere(
        &[
            0x00, 0x02, 0x01, 0x00, 0x00, 0xdb, 0x5f, 0xfd, 0x24, 0x02, 0x0a, 0x01, 0x00, 0x00, 0x84, 0x02, 0x02, 0x01,
            0x00, 0x00,
        ],
        Launched::Once,
    );
}

#[test]
#[ignore = "finding 5 of the crash points (#881): red until its fix lands"]
fn finding_5() {
    is_safe_everywhere(
        &[
            0x02, 0x00, 0x00, 0x04, 0x01, 0x20, 0x61, 0x40, 0xc1, 0x00, 0x0a, 0x01, 0x00, 0x00,
        ],
        Launched::Once,
    );
}
