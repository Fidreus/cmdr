//! The fuzz KDF's memo serves the production keys and derives each
//! `(password, salt, cost)` once. Tests drive a local `Memo`: the process-wide
//! switch would leak into every other test in the process.

use std::cell::Cell;

use super::*;

#[test]
fn the_memo_serves_the_real_rar5_keys_and_derives_each_once() {
    let polls = Cell::new(0);
    let counting = || {
        polls.set(polls.get() + 1);
        false
    };
    let direct = rar5_keys("test_password_1", &[7; 16], 13, &|| false).expect("derive");
    let mut memo = Memo::default();

    let first = memo.rar5("test_password_1", &[7; 16], 13, &counting).expect("derive");
    let polled = polls.get();
    assert!(polled > 0, "the first ask derives (and so polls the cancel)");
    let again = memo.rar5("test_password_1", &[7; 16], 13, &counting).expect("memo");
    assert_eq!(polls.get(), polled, "the second ask comes from the memo");

    for keys in [&first, &again] {
        assert_eq!(keys.key[..], direct.key[..]);
        assert_eq!(keys.hash_key[..], direct.hash_key[..]);
        assert_eq!(keys.check, direct.check);
    }
    // Every input that decides a key is part of what the memo keys on.
    memo.rar5("test_password_2", &[7; 16], 13, &|| false).expect("derive");
    memo.rar5("test_password_1", &[8; 16], 13, &|| false).expect("derive");
    memo.rar5("test_password_1", &[7; 16], 12, &|| false).expect("derive");
    assert_eq!(memo.len(), 4);
}

#[test]
fn the_memo_serves_the_real_rar4_key_and_derives_each_once() {
    let direct = rar4_key("test_password_1", &[3; 8], &|| false).expect("derive");
    let mut memo = Memo::default();
    let first = memo.rar4("test_password_1", &[3; 8], &|| false).expect("derive");
    let again = memo
        .rar4("test_password_1", &[3; 8], &|| true)
        .expect("a cancel can't stop a memo hit");
    for key in [&first, &again] {
        assert_eq!(key.key[..], direct.key[..]);
        assert_eq!(key.iv, direct.iv);
    }
    memo.rar4("test_password_1", &[4; 8], &|| false).expect("derive");
    assert_eq!(memo.len(), 2);
}
