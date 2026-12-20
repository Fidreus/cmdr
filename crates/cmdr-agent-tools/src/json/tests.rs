use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;

use super::*;

/// How a documented enum's `oneOf` of `const`s folds.
#[derive(Deserialize, JsonSchema, Debug)]
#[serde(rename_all = "camelCase")]
enum Mode {
    /// Look, don't touch.
    Peek,
    /// Do it.
    Apply,
}

#[derive(Deserialize, JsonSchema, Debug)]
#[serde(rename_all = "camelCase")]
enum Plain {
    One,
    Two,
}

#[derive(Deserialize, JsonSchema, Debug)]
#[serde(rename_all = "camelCase")]
#[allow(dead_code, reason = "a schema fixture: the field is read by the derive alone")]
struct Inner {
    /// A count.
    count: u32,
}

#[derive(Deserialize, JsonSchema, Debug)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[allow(dead_code, reason = "a schema fixture: the fields are read by the derive alone")]
struct Sample {
    /// What to do.
    mode: Mode,
    plain: Option<Plain>,
    /// A wrapped
    /// doc line.
    #[schemars(length(min = 1))]
    names: Option<Vec<String>>,
    inner: Option<Inner>,
    since: Option<i64>,
    flag: bool,
}

#[test]
fn a_documented_enum_folds_into_one_enum_with_its_docs_in_the_description() {
    let schema = schema_of::<Sample>();
    let mode = &schema["properties"]["mode"];
    assert_eq!(mode["type"], json!("string"));
    assert_eq!(mode["enum"], json!(["peek", "apply"]));
    assert_eq!(
        mode["description"],
        json!("What to do. peek: Look, don't touch. apply: Do it.")
    );
}

#[test]
fn an_option_reads_as_its_inner_type_and_isnt_required() {
    let schema = schema_of::<Sample>();
    assert_eq!(schema["required"], json!(["mode", "flag"]));
    assert_eq!(
        schema["properties"]["plain"],
        json!({ "type": "string", "enum": ["one", "two"] })
    );
    assert_eq!(schema["properties"]["since"], json!({ "type": "integer" }));
    assert_eq!(
        schema["properties"]["names"],
        json!({ "type": "array", "items": { "type": "string" }, "minItems": 1, "description": "A wrapped doc line." })
    );
}

#[test]
fn every_object_closes_down_to_the_leaves() {
    let schema = schema_of::<Sample>();
    assert_eq!(schema["additionalProperties"], json!(false));
    let inner = &schema["properties"]["inner"];
    assert_eq!(inner["type"], json!("object"));
    assert_eq!(
        inner["additionalProperties"],
        json!(false),
        "schemars alone closes only deny_unknown_fields"
    );
    assert_eq!(
        inner["properties"]["count"],
        json!({ "type": "integer", "minimum": 0, "description": "A count." })
    );
}

#[derive(Deserialize, JsonSchema, Debug)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[allow(dead_code, reason = "a decode fixture: the fields are read by the derive alone")]
struct Asked {
    id: String,
    limit: Option<u64>,
    names: Option<Vec<String>>,
    kind: Option<Plain>,
}

fn refusal_of(params: Value) -> ToolFailure {
    let schema = schema_of::<Asked>();
    match decode::<Asked>(&params) {
        Ok(asked) => panic!("decoded: {asked:?}"),
        Err(failure) => failure.into_tool_failure(&params, &schema),
    }
}

#[test]
fn a_bad_value_names_its_field_what_it_got_and_what_the_field_takes() {
    let failure = refusal_of(json!({ "id": "a", "limit": "ten" }));
    assert_eq!(failure.code, INVALID_PARAMS);
    assert_eq!(
        failure.message,
        "'limit' takes a non-negative whole number; got \"ten\"."
    );
    assert_eq!(
        failure.data,
        Some(json!({
            "refusal": "invalidParams",
            "field": "limit",
            "got": "ten",
            "takes": "a non-negative whole number",
        }))
    );
}

#[test]
fn a_bad_enum_value_lists_what_the_field_takes() {
    let failure = refusal_of(json!({ "id": "a", "kind": "three" }));
    assert_eq!(failure.message, "'kind' takes one of 'one' or 'two'; got \"three\".");
}

#[test]
fn a_bad_list_item_is_named_by_its_position() {
    let failure = refusal_of(json!({ "id": "a", "names": ["x", 7] }));
    assert_eq!(failure.message, "'names[1]' takes a string; got 7.");
    assert_eq!(
        failure.data.as_ref().and_then(|d| d.get("field")),
        Some(&json!("names[1]"))
    );
}

#[test]
fn a_missing_required_field_says_it_got_nothing() {
    let failure = refusal_of(json!({}));
    assert_eq!(failure.message, "'id' takes a string; got nothing.");
    let data = failure.data.expect("typed data");
    assert!(data.get("got").is_none(), "an absent field omits `got`");
}

#[test]
fn null_params_read_as_an_empty_object() {
    assert!(decode::<Asked>(&Value::Null).is_err(), "`id` is required");
    assert!(decode::<Plainer>(&Value::Null).is_ok());
}

#[derive(Deserialize, Debug)]
struct Plainer {}

#[test]
fn the_shared_failures_map_once() {
    let schema = schema_of::<Asked>();
    let params = json!({ "id": "a", "limit": 9000 });
    let range = failure_to_tool_failure::<crate::tool::NoRefusal>(
        Failure::InvalidParam {
            field: "limit",
            takes: Some("a whole number from 0 to 1000"),
        },
        &params,
        &schema,
    );
    assert_eq!(range.message, "'limit' takes a whole number from 0 to 1000; got 9000.");
    assert_eq!(range.code, INVALID_PARAMS);

    let internal = failure_to_tool_failure::<crate::tool::NoRefusal>(Failure::internal("boom"), &params, &schema);
    assert_eq!(
        (internal.code, internal.message.as_str(), internal.data),
        (INTERNAL_ERROR, "boom", None)
    );
}

#[test]
fn the_crates_refusal_tokens_are_listed_sorted_and_unique() {
    let tokens = refusal_tokens();
    for token in [
        "invalidParams",
        "notAsking",
        "notControllable",
        "notPaused",
        "notRunning",
        "settledMeanwhile",
        "unavailable",
        "unknownOperation",
    ] {
        assert!(tokens.iter().any(|listed| listed == token), "`{token}` isn't listed");
    }
    let mut sorted = tokens.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(tokens, sorted);
}

#[test]
fn a_stray_key_is_named_when_nothing_required_is_missing() {
    let failure = refusal_of(json!({ "id": "a", "bogus": 1 }));
    assert_eq!(
        failure.data.as_ref().and_then(|d| d.get("field")),
        Some(&json!("bogus"))
    );
}

#[test]
fn a_long_value_is_cut_in_the_sentence() {
    let failure = refusal_of(json!({ "id": "a", "limit": "x".repeat(500) }));
    assert!(failure.message.chars().count() < 200, "{}", failure.message);
}
