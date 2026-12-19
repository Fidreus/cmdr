use serde_json::{Value, json};

use super::*;

/// Every schema the crate derives, by tool name.
fn derived() -> Vec<(&'static str, Value)> {
    vec![
        ("queue", queue()),
        ("queue_move_locked", queue_move_locked()),
        ("operations_list", operations_list()),
        ("operations_get", operations_get()),
        ("operation_status", operation_status()),
        ("about_item", about_item()),
        ("create_folder", create_folder()),
        ("create_file", create_file()),
        ("tag_items", tag_items()),
    ]
}

/// The keywords every provider takes: the ones the hand schemas used.
const ALLOWED: [&str; 11] = [
    "type",
    "properties",
    "required",
    "additionalProperties",
    "items",
    "enum",
    "minimum",
    "maximum",
    "minItems",
    "maxItems",
    "description",
];

/// Every disallowed keyword, closed-object, and untyped-property finding in a schema node.
fn findings(node: &Value, at: &str, out: &mut Vec<String>) {
    let Some(object) = node.as_object() else { return };
    for key in object.keys() {
        if !ALLOWED.contains(&key.as_str()) {
            out.push(format!("{at}: keyword `{key}` isn't allowed"));
        }
    }
    if object.get("type").is_none() {
        out.push(format!("{at}: no `type`"));
    }
    if object.get("type") == Some(&json!("object")) && object.get("additionalProperties") != Some(&json!(false)) {
        out.push(format!("{at}: object isn't closed"));
    }
    if let Some(Value::Object(properties)) = object.get("properties") {
        for (name, property) in properties {
            findings(property, &format!("{at}.{name}"), out);
        }
    }
    if let Some(items) = object.get("items") {
        findings(items, &format!("{at}[]"), out);
    }
}

#[test]
fn every_derived_schema_uses_only_the_allowed_keywords() {
    for (tool, schema) in derived() {
        let mut found = Vec::new();
        findings(&schema, tool, &mut found);
        assert!(found.is_empty(), "{found:#?}");
        assert_eq!(schema["type"], json!("object"), "{tool}: a flat object at the top");
        assert!(
            schema.get("oneOf").is_none() && schema.get("anyOf").is_none(),
            "{tool}: no top-level union"
        );
    }
}

/// The hand schema the derived one replaced, in the order the wire carries it. The one content
/// change is `minimum: 0` on `waitSeconds`, which it already had; none loosens a contract.
#[test]
fn operation_status_derives_to_the_schema_its_hand_twin_had() {
    let hand = json!({
        "type": "object",
        "properties": {
            "operationId": {
                "type": "string",
                "description": "The operation's id, as a write tool, operations_list, or cmdr://state operations gives it."
            },
            "waitSeconds": {
                "type": "integer",
                "minimum": 0,
                "maximum": 55,
                "description": "Wait up to this long for the operation to settle, or to stop on a question it needs answered, then answer. Default 0: answer at once. A wait that runs out answers waited: timedOut with the state then."
            }
        },
        "required": ["operationId"],
        "additionalProperties": false
    });
    assert_eq!(operation_status(), hand);
}

/// The hand schema `about_item` had before it derived, as the wire carried it. Derived, it's
/// identical.
#[test]
fn about_item_derives_to_the_schema_its_hand_twin_had() {
    let hand = json!({
        "type": "object",
        "properties": {
            "path": { "type": "string", "description": "Absolute or ~-relative file or folder." },
            "volumeId": { "type": "string", "description": "From list_volumes or a result's location; omit for a path on a connected volume." }
        },
        "required": ["path"],
        "additionalProperties": false
    });
    assert_eq!(about_item(), hand);
}
