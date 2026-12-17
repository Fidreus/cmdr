use serde_json::json;

use super::*;

fn bits(on: u32, off: u32) -> ModeBits {
    ModeBits {
        on,
        off,
        smart_execute: false,
    }
}

#[test]
fn three_octal_digits_set_the_nine_rwx_bits_and_leave_the_specials_alone() {
    assert_eq!(parse_octal("644"), Ok(bits(0o644, 0o133)));
}

#[test]
fn four_octal_digits_set_all_twelve_bits() {
    assert_eq!(parse_octal("4755"), Ok(bits(0o4755, 0o3022)));
    assert_eq!(parse_octal("0000"), Ok(bits(0, 0o7777)));
}

#[test]
fn an_octal_mode_that_isnt_three_or_four_octal_digits_is_refused() {
    for text in ["", "7", "75", "75555", "648", "rwx"] {
        assert!(parse_octal(text).is_err(), "{text:?} should be refused");
    }
}

#[test]
fn plus_and_minus_touch_only_the_named_bits() {
    assert_eq!(parse_symbolic("u+x,g-w"), Ok(bits(0o100, 0o020)));
    assert_eq!(parse_symbolic("go-rwx"), Ok(bits(0, 0o077)));
}

#[test]
fn no_who_means_everyone() {
    assert_eq!(parse_symbolic("+r"), Ok(bits(0o444, 0)));
    assert_eq!(parse_symbolic("a-w"), Ok(bits(0, 0o222)));
}

#[test]
fn equals_turns_the_rest_of_the_named_classes_off_specials_included() {
    // `u=rw`: owner read and write on; owner execute and setuid off.
    assert_eq!(parse_symbolic("u=rw"), Ok(bits(0o600, 0o4100)));
    // `o=`: everything others hold, sticky included, off.
    assert_eq!(parse_symbolic("o="), Ok(bits(0, 0o1007)));
}

#[test]
fn several_actions_in_one_clause_and_later_clauses_win() {
    assert_eq!(parse_symbolic("u+x-w"), Ok(bits(0o100, 0o200)));
    assert_eq!(parse_symbolic("u+x,u-x"), Ok(bits(0, 0o100)));
}

#[test]
fn s_and_t_reach_the_special_bit_of_each_named_class() {
    assert_eq!(parse_symbolic("u+s"), Ok(bits(0o4000, 0)));
    assert_eq!(parse_symbolic("g+s"), Ok(bits(0o2000, 0)));
    assert_eq!(parse_symbolic("+t"), Ok(bits(0o1000, 0)));
    // The owner has no sticky bit and others have no setuid: nothing to turn on.
    assert_eq!(parse_symbolic("u+t,o+s"), Ok(bits(0, 0)));
}

#[test]
fn capital_x_turns_execute_on_the_smart_way() {
    assert_eq!(
        parse_symbolic("a+rX"),
        Ok(ModeBits {
            on: 0o555,
            off: 0,
            smart_execute: true
        })
    );
}

#[test]
fn capital_x_never_takes_execute_away_or_mixes_with_a_plain_x() {
    assert!(parse_symbolic("a-X").is_err());
    assert!(parse_symbolic("u+x,g+X").is_err());
    // Taking a plain x away beside a smart X is fine: only turning on is smart.
    assert!(parse_symbolic("o-x,u+X").is_ok());
}

#[test]
fn malformed_clauses_are_refused() {
    for text in ["", "u", "ux", "q+x", "u+z", "u+x,", "u+x,,g-w"] {
        assert!(parse_symbolic(text).is_err(), "{text:?} should be refused");
    }
}

#[test]
fn the_params_become_the_dialogs_request() {
    let request = request_from_params(&json!({
        "pane": "left",
        "symbolic": "g-w",
        "flagsOn": ["locked"],
        "dosOff": ["hidden", "archive"],
        "inside": "both",
        "smartExecute": true,
    }))
    .expect("a request");
    assert_eq!(
        request,
        AttributeChangeRequest {
            mode_on: 0,
            mode_off: 0o020,
            flags_on: vec![AttributeFlag::Locked],
            flags_off: vec![],
            dos_on: vec![],
            dos_off: vec![AttributeDos::Hidden, AttributeDos::Archive],
            smart_execute: true,
            inside: Some(AttributesInsideChoice::Both),
        }
    );
}

#[test]
fn no_change_named_is_an_untouched_request() {
    let request = request_from_params(&json!({ "pane": "left" })).expect("a request");
    assert_eq!(request.mode_on | request.mode_off, 0);
    assert!(request.flags_on.is_empty() && request.dos_off.is_empty() && request.inside.is_none());
}

#[test]
fn contradictory_params_are_refused() {
    for params in [
        json!({ "pane": "left", "mode": "644", "symbolic": "u+x" }),
        json!({ "pane": "left", "flagsOn": ["hidden"], "flagsOff": ["hidden"] }),
        json!({ "pane": "left", "dosOn": ["system"], "dosOff": ["system"] }),
        json!({ "pane": "left", "inside": "everything" }),
        json!({ "pane": "left", "flagsOn": ["immutable"] }),
    ] {
        assert!(request_from_params(&params).is_err(), "{params} should be refused");
    }
}

#[test]
fn the_request_crosses_to_the_dialog_in_its_wire_shape() {
    let request = request_from_params(&json!({ "pane": "left", "mode": "750", "inside": "files" })).expect("a request");
    assert_eq!(
        serde_json::to_value(request).expect("encodes"),
        json!({
            "modeOn": 0o750,
            "modeOff": 0o027,
            "flagsOn": [],
            "flagsOff": [],
            "dosOn": [],
            "dosOff": [],
            "smartExecute": false,
            "inside": "files",
        })
    );
}
