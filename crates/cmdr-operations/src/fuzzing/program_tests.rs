//! Every byte string decodes, and `encode` is `decode`'s inverse.

use super::{InterruptKind, MAX_INPUT_LEN, Program, STEP_LEN};
use crate::fuzzing::scripted_volume::Side;
use crate::fuzzing::world::SplitMix;

/// `len` bytes from `rng`.
fn bytes(rng: &mut SplitMix, len: usize) -> Vec<u8> {
    (0..len).map(|_| rng.byte()).collect()
}

#[test]
fn decode_reads_every_byte_string_and_ignores_what_lies_past_the_last_whole_step() {
    let mut rng = SplitMix::new(0x5eed);
    for len in 0..=MAX_INPUT_LEN + 20 {
        let data = bytes(&mut rng, len);
        let program = Program::decode(&data);
        let whole_steps = len.min(MAX_INPUT_LEN).saturating_sub(super::HEADER_LEN) / STEP_LEN;
        assert_eq!(program.steps.len(), whole_steps, "input length {len}");
        assert!((1..=8).contains(&program.world.files), "input length {len}");
        if len > MAX_INPUT_LEN {
            assert_eq!(
                Program::decode(&data[..MAX_INPUT_LEN]),
                program,
                "bytes past the cap are ignored"
            );
        }
    }
}

#[test]
fn encode_is_decodes_inverse_over_generated_programs() {
    let mut rng = SplitMix::new(0xc0de);
    for round in 0..500 {
        let len = usize::from(rng.byte()) % (MAX_INPUT_LEN + 1);
        let program = Program::decode(&bytes(&mut rng, len));
        let encoded = program.encode();
        assert_eq!(Program::decode(&encoded), program, "round {round}: {program:?}");
        // The canonical form is a fixed point: encoding again changes nothing.
        assert_eq!(Program::decode(&encoded).encode(), encoded, "round {round}");
    }
}

#[test]
fn a_same_volume_program_reads_every_step_from_side_a_and_puts_no_zip_on_side_b() {
    let mut rng = SplitMix::new(0xab);
    for _ in 0..200 {
        let mut data = bytes(&mut rng, MAX_INPUT_LEN);
        data[5] |= 1;
        let program = Program::decode(&data);
        assert!(program.steps.iter().all(|step| step.side == Side::A), "{program:?}");
        assert_ne!(program.world.zip, super::ZipOn::B, "{program:?}");
    }
}

#[test]
fn an_interrupt_that_fires_nothing_carries_no_call_index() {
    let mut rng = SplitMix::new(0x1);
    for _ in 0..200 {
        let program = Program::decode(&bytes(&mut rng, MAX_INPUT_LEN));
        for step in &program.steps {
            if step.interrupt.kind == InterruptKind::None {
                assert_eq!(step.interrupt.k, 0, "{program:?}");
            }
        }
    }
}

/// Most drawn interrupts land inside a step (one makes 20–60 calls): three
/// bytes in four read as a call below `K_NEAR`, and the rest still reach far
/// calls. Every byte a listed seed uses reads as itself.
#[test]
fn the_call_index_byte_leans_toward_the_first_calls() {
    use super::{K_NEAR, decode_k, encode_k};
    let near = (0..=u8::MAX).filter(|&byte| decode_k(byte) < K_NEAR).count();
    assert_eq!(near, 192);
    for byte in 0..K_NEAR {
        assert_eq!(decode_k(byte), byte, "a seed's small call index reads as itself");
    }
    let farthest = (0..=u8::MAX).map(decode_k).max().unwrap();
    assert!(farthest >= 200, "far calls stay reachable: {farthest}");
    for byte in 0..=u8::MAX {
        let k = decode_k(byte);
        assert_eq!(decode_k(encode_k(k)), k, "byte {byte}");
    }
}
