//! The findings, each as the shortest program that met it. An open one is red, and left out of the suite
//! until its fix lands, which takes the `#[ignore]` off: run those with `--run-ignored only`.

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
fn finding_1() {
    is_safe_everywhere(
        &[
            0x01, 0x01, 0x00, 0x00, 0x00, 0xdb, 0xec, 0x4b, 0x05, 0x02, 0x06, 0x11, 0x00, 0x00,
        ],
        Launched::Once,
    );
}

#[test]
fn finding_2() {
    is_safe_everywhere(
        &[
            0x00, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x00, 0xa0, 0x00, 0x20, 0x11, 0x00, 0x00,
        ],
        Launched::Twice,
    );
}

#[test]
fn finding_3() {
    is_safe_everywhere(
        &[
            0x01, 0x00, 0x00, 0x14, 0x00, 0x60, 0x59, 0x2d, 0x90, 0xc2, 0x0c, 0x11, 0x05, 0x04,
        ],
        Launched::Once,
    );
}

#[test]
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
