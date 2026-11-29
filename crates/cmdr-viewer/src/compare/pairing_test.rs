//! Pairing the lines of a modified block: by similarity, in order, chunked consistently.

use proptest::prelude::*;

use super::pairing::{CHUNK_LINES, Chunks, pair_lines};

#[test]
fn similar_lines_pair_and_a_dissimilar_one_stays_alone() {
    let left = ["let total = 0;", "for item in items {"];
    let right = [
        "let total = 1;",
        "// something unrelated entirely",
        "for item in all_items {",
    ];
    assert_eq!(pair_lines(&left, &right), [Some(0), Some(2)]);
}

#[test]
fn nothing_alike_pairs_nothing() {
    assert_eq!(pair_lines(&["aaaa"], &["zzzz"]), [None]);
    assert_eq!(pair_lines(&[], &["x"]), Vec::<Option<u32>>::new());
}

#[test]
fn two_blank_lines_pair() {
    assert_eq!(pair_lines(&["", "x y z"], &["  ", "q r s"]), [Some(0), None]);
}

#[test]
fn a_big_block_cuts_into_chunks_of_at_most_the_chunk_size_on_both_sides() {
    let chunks = Chunks::new(1000, 300);
    let count = 1000u32.div_ceil(CHUNK_LINES);
    let (mut left_at, mut right_at) = (0, 0);
    for chunk in 0..count {
        let (left, right) = chunks.lines(chunk);
        assert_eq!((left.start, right.start), (left_at, right_at));
        assert!(left.len() as u32 <= CHUNK_LINES && right.len() as u32 <= CHUNK_LINES);
        (left_at, right_at) = (left.end, right.end);
    }
    assert_eq!((left_at, right_at), (1000, 300));
}

proptest! {
    /// Every offset's chunk holds that offset, on both sides, whatever the sizes.
    #[test]
    fn an_offsets_chunk_holds_it(left in 1u32..2000, right in 1u32..2000, pick in 0.0f64..1.0) {
        let chunks = Chunks::new(left, right);
        let l = ((left - 1) as f64 * pick) as u32;
        let r = ((right - 1) as f64 * pick) as u32;
        prop_assert!(chunks.lines(chunks.of_left(l)).0.contains(&l));
        prop_assert!(chunks.lines(chunks.of_right(r)).1.contains(&r));
    }

    /// Pairs keep both sides' order and never reuse a line.
    #[test]
    fn pairs_keep_order(
        left in prop::collection::vec("[ab ]{0,6}", 0..12),
        right in prop::collection::vec("[ab ]{0,6}", 0..12),
    ) {
        let left: Vec<&str> = left.iter().map(String::as_str).collect();
        let right: Vec<&str> = right.iter().map(String::as_str).collect();
        let partners = pair_lines(&left, &right);
        prop_assert_eq!(partners.len(), left.len());
        let taken: Vec<u32> = partners.into_iter().flatten().collect();
        prop_assert!(taken.windows(2).all(|w| w[0] < w[1]));
        prop_assert!(taken.iter().all(|&r| (r as usize) < right.len()));
    }
}
