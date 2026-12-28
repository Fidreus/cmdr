use serde_json::json;

use super::*;
use crate::test_support::TestDir;

#[test]
fn one_object_reads_whatever_it_holds() {
    let read = parse(b"\xef\xbb\xbf{\"a\": [1, -2, 1.5, true, null, \"x\"], \"b\": {\"c\": {}}}").expect("it reads");
    assert_eq!(
        Value::Object(read),
        json!({ "a": [1, -2, 1.5, true, null, "x"], "b": { "c": {} } })
    );
}

#[test]
fn anything_but_one_json_object_isnt_a_settings_file() {
    for text in [
        &b""[..],
        b"[]",
        b"3",
        b"{",
        b"{} {}",
        b"{\"a\": 1,}",
        b"\xff\xfe{}",
        b"PK\x03\x04",
    ] {
        assert_eq!(parse(text), Err(SettingsFileError::NotASettingsFile), "{text:?}");
    }
}

#[test]
fn a_key_twice_is_refused_at_any_depth_and_in_any_spelling() {
    for text in [
        r#"{"a": 1, "a": 2}"#,
        r#"{"settings": {"theme.mode": "dark", "theme.mode": "light"}}"#,
        r#"{"a": [{"b": 1, "\u0062": 2}]}"#,
    ] {
        assert_eq!(parse(text.as_bytes()), Err(SettingsFileError::Malformed), "{text}");
    }
}

#[test]
fn nesting_past_the_limit_is_refused() {
    let nested = |depth: usize| format!("{{\"a\": {}{}}}", "[".repeat(depth), "]".repeat(depth));
    assert!(parse(nested(MAX_DEPTH - 1).as_bytes()).is_ok());
    assert_eq!(parse(nested(MAX_DEPTH).as_bytes()), Err(SettingsFileError::Malformed));
    assert!(parse(nested(500_000).as_bytes()).is_err(), "no stack to blow either");
}

#[test]
fn the_size_limit_holds_before_and_during_the_read() {
    let dir = TestDir::new("settings_file_size");
    let path = dir.join("big.json");
    let file = std::fs::File::create(&path).expect("create");
    file.set_len(u64::from(MAX_BYTES)).expect("grow");
    assert!(read_bounded(&path).is_ok());
    file.set_len(u64::from(MAX_BYTES) + 1).expect("grow");
    assert_eq!(
        read_bounded(&path),
        Err(SettingsFileError::TooLarge { max_bytes: MAX_BYTES })
    );
}

#[test]
fn a_folder_and_a_missing_file_are_told_apart() {
    let dir = TestDir::new("settings_file_kinds");
    assert_eq!(read_bounded(dir.as_ref()), Err(SettingsFileError::NotAFile));
    assert_eq!(read_bounded(&dir.join("gone.json")), Err(SettingsFileError::Unreadable));
}

/// Both would hold a plain read forever: a pipe nobody writes to, and a device with no end.
#[cfg(unix)] // Named pipes and /dev.
#[test]
fn a_pipe_and_a_device_answer_at_once() {
    let dir = TestDir::new("settings_file_pipe");
    let pipe = dir.join("settings.json");
    let name = std::ffi::CString::new(pipe.to_string_lossy().as_bytes()).expect("no NUL");
    // SAFETY: (test) `name` is a NUL-terminated path that outlives the call.
    assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
    assert_eq!(read_bounded(&pipe), Err(SettingsFileError::NotAFile));
    assert_eq!(read_bounded(Path::new("/dev/zero")), Err(SettingsFileError::NotAFile));
}
