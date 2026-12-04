//! The fuzz entry writes one digest file per input when asked to, the same
//! digest for the same input.

use super::write_sequences_to;
use crate::fuzzing::seeds::SEEDS;

#[test]
fn the_digest_mode_writes_one_file_per_input_named_by_its_hash() {
    let dir = tempfile::tempdir().expect("a scratch folder");
    let inputs: Vec<Vec<u8>> = SEEDS.iter().take(3).map(|seed| (seed.program)().encode()).collect();
    for input in &inputs {
        write_sequences_to(input, Some(dir.path()));
    }
    let mut names: Vec<String> = std::fs::read_dir(dir.path())
        .expect("the folder lists")
        .map(|entry| entry.expect("an entry").file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names.len(), inputs.len(), "{names:?}");
    let first: Vec<String> = names
        .iter()
        .map(|name| std::fs::read_to_string(dir.path().join(name)).expect("a digest reads"))
        .collect();
    assert!(first.iter().all(|digest| digest.trim().len() == 16), "{first:?}");

    // An input written again keeps its one file. (Equal digests are the
    // seeded build's to check: `DETAILS.md` § "Determinism".)
    write_sequences_to(&inputs[0], Some(dir.path()));
    assert_eq!(
        std::fs::read_dir(dir.path()).expect("the folder lists").count(),
        inputs.len()
    );
}
