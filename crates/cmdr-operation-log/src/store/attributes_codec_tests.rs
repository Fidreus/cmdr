use cmdr_fs::metadata::{AttributeValues, DosAttributes, UserFlags};

use super::{change_of_columns, decode, encode};

fn values(mode: Option<u32>, flags: UserFlags, dos: DosAttributes) -> AttributeValues {
    AttributeValues { mode, flags, dos }
}

/// The text is durable: a row written today must read the same in every later build, so the
/// exact spelling is pinned, not only the round trip.
#[test]
fn the_text_spells_every_field_and_bit_by_name() {
    assert_eq!(
        encode(&values(
            Some(0o755),
            UserFlags::LOCKED | UserFlags::HIDDEN,
            DosAttributes::READ_ONLY
        )),
        r#"{"mode":493,"flags":["hidden","locked"],"dos":["readOnly"]}"#
    );
    assert_eq!(
        encode(&values(
            None,
            UserFlags::APPEND_ONLY | UserFlags::NO_DUMP,
            DosAttributes::ALL
        )),
        r#"{"mode":null,"flags":["appendOnly","noDump"],"dos":["readOnly","hidden","system","archive"]}"#
    );
    assert_eq!(
        encode(&values(Some(0), UserFlags::NONE, DosAttributes::NONE)),
        r#"{"mode":0,"flags":[],"dos":[]}"#
    );
}

#[test]
fn every_value_round_trips() {
    for mode in [None, Some(0), Some(0o644), Some(0o7777)] {
        for flags in [
            UserFlags::NONE,
            UserFlags::LOCKED,
            UserFlags::HIDDEN | UserFlags::NO_DUMP,
        ] {
            for dos in [DosAttributes::NONE, DosAttributes::SYSTEM | DosAttributes::ARCHIVE] {
                let original = values(mode, flags, dos);
                assert_eq!(decode(&encode(&original)), Some(original));
            }
        }
    }
}

/// ❗ Strict: anything [`encode`] never writes reads as undecodable, so the undo skips the row
/// rather than restoring a guess.
#[test]
fn text_the_encoder_never_writes_is_undecodable() {
    for text in [
        "",
        "not json",
        r#"{"mode":493,"flags":[]}"#,
        r#"{"flags":[],"dos":[]}"#,
        r#"{"mode":493,"flags":[],"dos":[],"owner":"x"}"#,
        r#"{"mode":493,"flags":["immutable"],"dos":[]}"#,
        r#"{"mode":493,"flags":[],"dos":["compressed"]}"#,
        r#"{"mode":493,"flags":["locked","locked"],"dos":[]}"#,
        r#"{"mode":4096,"flags":[],"dos":[]}"#,
        r#"{"mode":-1,"flags":[],"dos":[]}"#,
        r#"{"mode":"755","flags":[],"dos":[]}"#,
        r#"{"mode":493,"flags":"locked","dos":[]}"#,
    ] {
        assert_eq!(decode(text), None, "{text:?} must not decode");
    }
}

#[test]
fn a_row_needs_both_columns_to_carry_a_change() {
    let text = encode(&values(Some(0o644), UserFlags::NONE, DosAttributes::NONE));
    assert_eq!(change_of_columns(0, None, None), None, "a row of another kind");
    assert_eq!(change_of_columns(0, Some(text.clone()), None), None, "half a record");
    assert_eq!(change_of_columns(0, Some(text.clone()), Some("{}".into())), None);
    let change = change_of_columns(0, Some(text.clone()), Some(text)).expect("both decode");
    assert_eq!(change.before, change.after);
}
