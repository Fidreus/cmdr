//! The changed words of a changed pair, in UTF-16 units.

use super::InlineRange;
use super::inline::{InlineMarks, inline_marks};

fn range(start: u32, len: u32) -> InlineRange {
    InlineRange { start, len }
}

#[test]
fn a_changed_word_is_marked_on_both_sides() {
    let marks = inline_marks("the quick fox", "the slow fox", false);
    assert_eq!(marks.left, vec![range(4, 5)]);
    assert_eq!(marks.right, vec![range(4, 4)]);
}

#[test]
fn an_emoji_counts_two_utf16_units_before_and_inside_a_mark() {
    let marks = inline_marks("hi 😀 there 😀 old", "hi 😀 there 😀 new", false);
    // "hi " is 3 units, each emoji 2: "hi 😀 there 😀 " is 15 units.
    assert_eq!(marks.left, vec![range(15, 3)]);
    assert_eq!(marks.right, vec![range(15, 3)]);

    let swapped = inline_marks("say 😀 now", "say 😃 now", false);
    assert_eq!(swapped.left, vec![range(4, 2)]);
    assert_eq!(swapped.right, vec![range(4, 2)]);
}

#[test]
fn cjk_text_is_marked_one_character_at_a_time() {
    let marks = inline_marks("我喜欢猫和狗", "我喜欢鱼和狗", false);
    assert_eq!(marks.left, vec![range(3, 1)]);
    assert_eq!(marks.right, vec![range(3, 1)]);

    // A supplementary-plane ideograph is two units, and stands alone.
    let wide = inline_marks("𠀀甲乙丙", "𠀀甲丁丙", false);
    assert_eq!(wide.left, vec![range(3, 1)]);
}

#[test]
fn a_mostly_new_line_is_marked_whole() {
    let marks = inline_marks("completely different", "nothing alike here", false);
    assert_eq!(marks.left, vec![range(0, 20)]);
    assert_eq!(marks.right, vec![range(0, 18)]);

    let emptied = inline_marks("gone", "", false);
    assert_eq!(emptied.left, vec![range(0, 4)]);
    assert!(emptied.right.is_empty());
}

#[test]
fn equal_texts_have_no_marks() {
    assert_eq!(inline_marks("same", "same", false), InlineMarks::default());
    assert_eq!(inline_marks("", "", false), InlineMarks::default());
}

#[test]
fn ignoring_whitespace_leaves_changed_spacing_unmarked() {
    let strict = inline_marks("a b  c x", "a b c y", false);
    assert!(strict.left.contains(&range(3, 2)), "{strict:?}");

    let relaxed = inline_marks("a b  c x", "a b c y", true);
    assert_eq!(relaxed.left, vec![range(7, 1)]);
    assert_eq!(relaxed.right, vec![range(6, 1)]);
}

#[test]
fn touching_changed_tokens_merge_into_one_range() {
    let marks = inline_marks("keep a,b keep", "keep x;y keep", false);
    assert_eq!(marks.left, vec![range(5, 3)]);
    assert_eq!(marks.right, vec![range(5, 3)]);
}
