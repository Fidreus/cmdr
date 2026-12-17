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

/// Properties over generated text. The column is our own (no other writer), so libFuzzer
/// would add nothing over serde_json's own fuzzing: what's ours is the strict reading, which
/// a reference model of "exactly what `encode` could write" pins here.
mod properties {
    use cmdr_fs::metadata::{AttributeValues, DosAttributes, MODE_BITS, UserFlags};
    use proptest::prelude::*;

    use super::super::{decode, encode};

    const FLAG_NAMES: [&str; 4] = ["hidden", "locked", "appendOnly", "noDump"];
    const FLAGS: [UserFlags; 4] = [
        UserFlags::HIDDEN,
        UserFlags::LOCKED,
        UserFlags::APPEND_ONLY,
        UserFlags::NO_DUMP,
    ];
    const DOS_NAMES: [&str; 4] = ["readOnly", "hidden", "system", "archive"];
    const DOS: [DosAttributes; 4] = [
        DosAttributes::READ_ONLY,
        DosAttributes::HIDDEN,
        DosAttributes::SYSTEM,
        DosAttributes::ARCHIVE,
    ];

    fn flags_of(bits: u8) -> UserFlags {
        (0..4)
            .filter(|at| bits & (1 << at) != 0)
            .fold(UserFlags::NONE, |set, at| set | FLAGS[at])
    }

    fn dos_of(bits: u8) -> DosAttributes {
        (0..4)
            .filter(|at| bits & (1 << at) != 0)
            .fold(DosAttributes::NONE, |set, at| set | DOS[at])
    }

    prop_compose! {
        fn values()(mode in proptest::option::of(0u32..=MODE_BITS), flags in 0u8..16, dos in 0u8..16) -> AttributeValues {
            AttributeValues { mode, flags: flags_of(flags), dos: dos_of(dos) }
        }
    }

    /// A name list as a writer might spell it: known names, an unknown one, repeats, any order.
    fn names(known: &'static [&'static str; 4]) -> impl Strategy<Value = Vec<String>> {
        proptest::collection::vec(
            prop_oneof![
                8 => proptest::sample::select(&known[..]).prop_map(str::to_owned),
                1 => Just("immutable".to_owned()),
                1 => Just("Hidden".to_owned()),
            ],
            0..6,
        )
    }

    /// One field of a stored object, or a stray one.
    #[derive(Debug, Clone)]
    enum Field {
        Mode(Option<i64>),
        ModeText,
        Flags(Vec<String>),
        Dos(Vec<String>),
        Stray,
    }

    fn field() -> impl Strategy<Value = Field> {
        prop_oneof![
            4 => proptest::option::of(prop_oneof![0i64..=0o7777, -2i64..=0o20000]).prop_map(Field::Mode),
            1 => Just(Field::ModeText),
            4 => names(&FLAG_NAMES).prop_map(Field::Flags),
            4 => names(&DOS_NAMES).prop_map(Field::Dos),
            1 => Just(Field::Stray),
        ]
    }

    fn list(names: &[String]) -> String {
        let quoted: Vec<String> = names.iter().map(|name| format!("\"{name}\"")).collect();
        format!("[{}]", quoted.join(","))
    }

    fn text(fields: &[Field]) -> String {
        let parts: Vec<String> = fields
            .iter()
            .map(|field| match field {
                Field::Mode(Some(mode)) => format!("\"mode\":{mode}"),
                Field::Mode(None) => "\"mode\":null".to_owned(),
                Field::ModeText => "\"mode\":\"755\"".to_owned(),
                Field::Flags(names) => format!("\"flags\":{}", list(names)),
                Field::Dos(names) => format!("\"dos\":{}", list(names)),
                Field::Stray => "\"owner\":0".to_owned(),
            })
            .collect();
        format!("{{{}}}", parts.join(", "))
    }

    /// The set `names` spells, or `None` for an unknown or repeated name.
    fn set_of(names: &[String], known: &[&str; 4]) -> Option<u8> {
        let mut bits = 0u8;
        for name in names {
            let at = known.iter().position(|known| known == name)?;
            if bits & (1 << at) != 0 {
                return None;
            }
            bits |= 1 << at;
        }
        Some(bits)
    }

    /// What a strict reader makes of `fields`: each of the three exactly once, nothing else,
    /// a mode in `0..=0o7777` or `null`, every name known and named once.
    fn reference(fields: &[Field]) -> Option<AttributeValues> {
        let (mut mode, mut flags, mut dos) = (None, None, None);
        for field in fields {
            match field {
                Field::Mode(value) if mode.is_none() => mode = Some(*value),
                Field::Flags(names) if flags.is_none() => flags = Some(names),
                Field::Dos(names) if dos.is_none() => dos = Some(names),
                _ => return None,
            }
        }
        let mode = match mode? {
            None => None,
            Some(mode) => Some(u32::try_from(mode).ok().filter(|mode| mode & !MODE_BITS == 0)?),
        };
        Some(AttributeValues {
            mode,
            flags: flags_of(set_of(flags?, &FLAG_NAMES)?),
            dos: dos_of(set_of(dos?, &DOS_NAMES)?),
        })
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(2048))]

        #[test]
        fn every_value_round_trips(original in values()) {
            prop_assert_eq!(decode(&encode(&original)), Some(original));
        }

        /// The decoder reads exactly what a strict reader would, never a guess: a missing,
        /// repeated, or stray field, an unknown or repeated name, a mode out of range or
        /// spelled as text all read as undecodable, in any field order.
        #[test]
        fn the_decoder_reads_exactly_the_strict_reference(fields in proptest::collection::vec(field(), 0..5)) {
            let text = text(&fields);
            prop_assert_eq!(decode(&text), reference(&fields), "{}", text);
        }

        /// Any text at all: an answer, never a panic.
        #[test]
        fn any_text_decodes_or_refuses(text in any::<String>()) {
            let _ = decode(&text);
        }
    }
}
