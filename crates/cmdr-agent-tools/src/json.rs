//! The JSON adapter: the one place a typed [`Tool`] meets the wire. It decodes a call's params
//! into the tool's request, runs it, shapes the answer, and maps every failure onto a
//! [`ToolFailure`]. It also derives the tool's input schema from the request type.
//!
//! - **Decoding** names a bad field from the deserializer's path (`serde_path_to_error`), the
//!   value it got from the params at that path, and what the field takes from its schema,
//!   ❌ never from serde's message.
//! - **The schema** comes from `schemars`, tidied to the keywords every provider takes (see
//!   [`schema_of`]).
//! - **Failures map once**, here: a tool's refusal puts its token in `data.refusal`, its fields
//!   beside it, and its sentence in `message`.

use schemars::JsonSchema;
use schemars::generate::SchemaSettings;
use serde_json::{Map, Value, json};

use crate::ctx::{CallCtx, INTERNAL_ERROR, INVALID_PARAMS, ToolAnswer, ToolFailure};
use crate::host::Host;
use crate::tool::{Failure, Tool, WireRefusal};

/// Decode, run, shape: the one adapter every typed tool's handler fn calls.
pub(crate) async fn run<T: Tool>(host: &Host, call: &CallCtx, params: &Value) -> ToolAnswer {
    let request = match decode::<T::Request>(params) {
        Ok(request) => request,
        Err(failure) => return Err(failure.into_tool_failure(params, &schema_of::<T::Request>())),
    };
    match T::run(host, call, request).await {
        Ok(answer) => Ok(T::shape(answer, host.max_result_tokens())),
        Err(failure) => Err(failure_to_tool_failure(failure, params, &schema_of::<T::Request>())),
    }
}

/// Read `params` as a request, for a caller that runs the pieces of a tool apart (the host's ask
/// plan reads the same request the handler does). A failure names its field, as a handler's does.
pub(crate) fn decode_request<R: serde::de::DeserializeOwned + JsonSchema>(params: &Value) -> Result<R, ToolFailure> {
    decode::<R>(params).map_err(|failure| failure.into_tool_failure(params, &schema_of::<R>()))
}

/// A failure of an operation that was run apart from its handler, on the wire: the same failure
/// the handler would have answered for `params`.
pub(crate) fn failure_for<Q: JsonSchema, R: WireRefusal>(failure: Failure<R>, params: &Value) -> ToolFailure {
    failure_to_tool_failure(failure, params, &schema_of::<Q>())
}

/// Every refusal token this crate's tools can answer, sorted and unique: each tool's own
/// refusals (read off [`WireRefusal::every_variant`]) and the shared `invalidParams` and
/// `unavailable`. The app's token list checks itself against it.
pub fn refusal_tokens() -> Vec<String> {
    fn tokens_of<R: WireRefusal>(into: &mut Vec<String>) {
        for refusal in R::every_variant() {
            if let Some(token) = wire(&refusal).get("refusal").and_then(Value::as_str) {
                into.push(token.to_string());
            }
        }
    }
    let mut tokens = vec!["invalidParams".to_string(), "unavailable".to_string()];
    tokens_of::<crate::jobs::QueueRefusal>(&mut tokens);
    tokens_of::<crate::jobs::LogRefusal>(&mut tokens);
    tokens_of::<crate::jobs::RollbackToolRefusal>(&mut tokens);
    tokens_of::<crate::write::CreateRefusal>(&mut tokens);
    tokens_of::<crate::write::TagRefusal>(&mut tokens);
    tokens_of::<crate::read::SearchRefusal>(&mut tokens);
    tokens_of::<crate::read::ListDirRefusal>(&mut tokens);
    tokens_of::<crate::write::TransferRefusal>(&mut tokens);
    tokens_of::<crate::write::ExtractRefusal>(&mut tokens);
    tokens.sort();
    tokens.dedup();
    tokens
}

/// A value as the wire carries it. A derived `Serialize` over plain values can't fail; a type
/// that could would answer `null` here, which a golden cell would catch.
pub(crate) fn wire<S: serde::Serialize>(value: &S) -> Value {
    serde_json::to_value(value).unwrap_or(Value::Null)
}

// ---------------------------------------------------------------------------------------------
// Decoding
// ---------------------------------------------------------------------------------------------

/// One step of the path to a field.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Step {
    Key(String),
    Index(usize),
}

/// A request that wouldn't decode: where, as the deserializer's path says.
struct DecodeFailure {
    path: Vec<Step>,
}

/// Read the params as the tool's request. An absent `arguments` reads as `{}`.
fn decode<R: serde::de::DeserializeOwned>(params: &Value) -> Result<R, DecodeFailure> {
    let empty = json!({});
    let params = if params.is_null() { &empty } else { params };
    serde_path_to_error::deserialize(params).map_err(|error| DecodeFailure {
        path: error
            .path()
            .iter()
            .filter_map(|segment| match segment {
                serde_path_to_error::Segment::Map { key } => Some(Step::Key(key.clone())),
                serde_path_to_error::Segment::Seq { index } => Some(Step::Index(*index)),
                serde_path_to_error::Segment::Enum { .. } | serde_path_to_error::Segment::Unknown => None,
            })
            .collect(),
    })
}

impl DecodeFailure {
    /// The path of the field that failed. A failure at the root names no field of its own: a
    /// required field the params lack, or one the schema doesn't declare. Both read off the
    /// schema and the params, not serde's words.
    fn culprit(self, params: &Value, schema: &Value) -> Vec<Step> {
        if self.path.is_empty() {
            root_culprit(params, schema)
        } else {
            self.path
        }
    }

    fn into_tool_failure(self, params: &Value, schema: &Value) -> ToolFailure {
        let path = self.culprit(params, schema);
        invalid_param_failure(&path, params, schema, None)
    }
}

/// The field a root-level decode failure is about: the first required property the params lack,
/// else the first key the schema doesn't declare.
fn root_culprit(params: &Value, schema: &Value) -> Vec<Step> {
    let given = params.as_object();
    let missing = schema
        .get("required")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .find(|name| given.is_none_or(|map| map.get(*name).is_none_or(Value::is_null)));
    if let Some(name) = missing {
        return vec![Step::Key(name.to_string())];
    }
    let declared = schema.get("properties").and_then(Value::as_object);
    let stray = given
        .into_iter()
        .flatten()
        .map(|(key, _)| key)
        .find(|key| declared.is_none_or(|map| !map.contains_key(*key)));
    stray.map(|key| vec![Step::Key(key.clone())]).unwrap_or_default()
}

/// A field's path as a caller spells it: `operationIds[1]`, `filter.kind`.
fn field_name(path: &[Step]) -> String {
    let mut out = String::new();
    for step in path {
        match step {
            Step::Key(key) if out.is_empty() => out.push_str(key),
            Step::Key(key) => {
                out.push('.');
                out.push_str(key);
            }
            Step::Index(index) => out.push_str(&format!("[{index}]")),
        }
    }
    if out.is_empty() { "params".to_string() } else { out }
}

fn value_at<'a>(params: &'a Value, path: &[Step]) -> Option<&'a Value> {
    let mut at = params;
    for step in path {
        at = match step {
            Step::Key(key) => at.get(key)?,
            Step::Index(index) => at.get(*index)?,
        };
    }
    Some(at)
}

fn schema_at<'a>(schema: &'a Value, path: &[Step]) -> Option<&'a Value> {
    let mut at = schema;
    for step in path {
        at = match step {
            Step::Key(key) => at.get("properties")?.get(key)?,
            Step::Index(_) => at.get("items")?,
        };
    }
    Some(at)
}

/// `refusal: "invalidParams"` with `field`, `got`, and `takes`. A field that was absent (or
/// null) omits `got` and reads "got nothing".
fn invalid_param_failure(path: &[Step], params: &Value, schema: &Value, takes: Option<&str>) -> ToolFailure {
    let field = field_name(path);
    let got = value_at(params, path).filter(|value| !value.is_null());
    let takes = takes.map(str::to_string).unwrap_or_else(|| {
        schema_at(schema, path).map_or_else(|| "a value the tool declares".to_string(), takes_in_words)
    });
    let got_words = got.map_or_else(|| "nothing".to_string(), |value| cap_chars(&value.to_string()));
    let mut data = Map::new();
    data.insert("refusal".into(), json!("invalidParams"));
    data.insert("field".into(), json!(field));
    if let Some(got) = got {
        data.insert("got".into(), got.clone());
    }
    data.insert("takes".into(), json!(takes));
    ToolFailure {
        code: INVALID_PARAMS,
        message: format!("'{field}' takes {takes}; got {got_words}."),
        data: Some(Value::Object(data)),
    }
}

/// A value as a sentence quotes it: long text is cut, so a pasted blob doesn't ride back in a refusal.
fn cap_chars(text: &str) -> String {
    const MAX: usize = 80;
    if text.chars().count() <= MAX {
        return text.to_string();
    }
    let head: String = text.chars().take(MAX).collect();
    format!("{head}…")
}

/// What a field's schema takes, in words a model reads: "a whole number from 0 to 55", "one of
/// 'exact' or 'prefix'", "an array of strings".
pub(crate) fn takes_in_words(schema: &Value) -> String {
    if let Some(tokens) = schema.get("enum").and_then(Value::as_array) {
        let quoted: Vec<String> = tokens
            .iter()
            .filter_map(Value::as_str)
            .map(|token| format!("'{token}'"))
            .collect();
        return match quoted.as_slice() {
            [] => "a value from a fixed set".to_string(),
            [only] => format!("only {only}"),
            [first, second] => format!("one of {first} or {second}"),
            [rest @ .., last] => format!("one of {}, or {last}", rest.join(", ")),
        };
    }
    match schema.get("type").and_then(Value::as_str) {
        Some("integer") => {
            let bound = |key: &str| schema.get(key).and_then(Value::as_i64);
            match (bound("minimum"), bound("maximum")) {
                (Some(min), Some(max)) => format!("a whole number from {min} to {max}"),
                (Some(0), None) => "a non-negative whole number".to_string(),
                (Some(min), None) => format!("a whole number, {min} or more"),
                (None, Some(max)) => format!("a whole number, {max} or less"),
                (None, None) => "a whole number".to_string(),
            }
        }
        Some("number") => "a number".to_string(),
        Some("boolean") => "true or false".to_string(),
        Some("string") => "a string".to_string(),
        Some("array") => {
            let of = schema
                .get("items")
                .and_then(|items| items.get("type"))
                .and_then(Value::as_str)
                .map(|kind| match kind {
                    "string" => "strings",
                    "integer" => "whole numbers",
                    "number" => "numbers",
                    "boolean" => "booleans",
                    _ => "values",
                })
                .unwrap_or("values");
            let non_empty = schema
                .get("minItems")
                .and_then(Value::as_u64)
                .is_some_and(|min| min >= 1);
            format!("{} array of {of}", if non_empty { "a non-empty" } else { "an" })
        }
        Some("object") => "an object".to_string(),
        _ => "a value the tool declares".to_string(),
    }
}

// ---------------------------------------------------------------------------------------------
// Failures
// ---------------------------------------------------------------------------------------------

/// A failure of a run that has no params of its own (a helper another door shares, like
/// `search`'s run for `ai_search`), on the wire.
pub(crate) fn tool_failure<R: WireRefusal>(failure: Failure<R>) -> ToolFailure {
    failure_to_tool_failure(failure, &Value::Null, &Value::Null)
}

fn failure_to_tool_failure<R: WireRefusal>(failure: Failure<R>, params: &Value, schema: &Value) -> ToolFailure {
    match failure {
        Failure::Tool(refusal) => ToolFailure {
            code: INVALID_PARAMS,
            message: refusal.message(),
            data: Some(wire(&refusal)),
        },
        Failure::InvalidParam { field, takes } => {
            invalid_param_failure(&[Step::Key(field.to_string())], params, schema, takes)
        }
        Failure::Unavailable(seam) => ToolFailure::unavailable(seam),
        Failure::Internal(message) => ToolFailure {
            code: INTERNAL_ERROR,
            message,
            data: None,
        },
    }
}

// ---------------------------------------------------------------------------------------------
// The schema
// ---------------------------------------------------------------------------------------------

/// A tool's input schema, derived from its request type and tidied to the keywords every
/// provider takes: `type`, `properties`, `required`, `additionalProperties`, `items`, `enum`,
/// `minimum`, `maximum`, `minItems`, `maxItems`, `description`.
///
/// The tidy pass inlines subschemas, closes every object (nested too: `schemars` closes only a
/// `deny_unknown_fields` struct), reads an `Option` as its inner type (and not required), folds
/// a documented enum's `oneOf` of `const`s into one `enum` with the variants' docs moved into the
/// field's description, and drops `default`, `format`, `title`, and `$schema`. Keys come out in
/// the order a model reads them, so the app's tools-list fixture is stable.
pub(crate) fn schema_of<R: JsonSchema>() -> Value {
    match raw_schema_of::<R>() {
        Value::Object(object) => {
            let mut tidied = tidy(object);
            // The request struct's own doc is for readers of the code; a model reads the fields.
            tidied.remove("description");
            Value::Object(tidied)
        }
        other => other,
    }
}

/// The request type's schema as `schemars` derives it, subschemas inlined, before the tidy pass:
/// what the path-field walk reads (`path_fields.rs`), marks included.
pub(crate) fn raw_schema_of<R: JsonSchema>() -> Value {
    let settings = SchemaSettings::draft2020_12().with(|settings| {
        settings.inline_subschemas = true;
        settings.meta_schema = None;
    });
    settings.into_generator().into_root_schema_for::<R>().to_value()
}

/// Keys the tidy pass drops: provider-unsafe or noise, and the path mark (host-side only).
const DROPPED: [&str; 7] = [
    "$schema",
    "$defs",
    "default",
    "format",
    "title",
    "examples",
    crate::path_fields::MARK,
];

fn tidy(mut node: Map<String, Value>) -> Map<String, Value> {
    collapse_optional(&mut node);
    fold_documented_enum(&mut node);
    strip_null_type(&mut node);
    if let Some(Value::Array(tokens)) = node.get_mut("enum") {
        tokens.retain(|token| !token.is_null());
    }

    let is_object = node.get("type").and_then(Value::as_str) == Some("object") || node.contains_key("properties");
    let mut out = Map::new();
    for key in ["type", "enum"] {
        if let Some(value) = node.remove(key) {
            out.insert(key.into(), value);
        }
    }
    if let Some(items) = node.remove("items") {
        out.insert("items".into(), tidy_value(items));
    }
    for key in ["minimum", "maximum", "minItems", "maxItems"] {
        if let Some(value) = node.remove(key) {
            out.insert(key.into(), value);
        }
    }
    if is_object {
        let properties = match node.remove("properties") {
            Some(Value::Object(properties)) => properties,
            _ => Map::new(),
        };
        out.insert(
            "properties".into(),
            Value::Object(
                properties
                    .into_iter()
                    .map(|(key, value)| (key, tidy_value(value)))
                    .collect(),
            ),
        );
        out.insert("required".into(), node.remove("required").unwrap_or_else(|| json!([])));
        out.insert("additionalProperties".into(), json!(false));
        node.remove("additionalProperties");
    }
    if let Some(description) = node
        .remove("description")
        .and_then(|value| value.as_str().map(tidy_description))
    {
        out.insert("description".into(), json!(description));
    }
    for key in DROPPED {
        node.remove(key);
    }
    // Whatever's left is a construct this pass doesn't know. Keep it, so the allowed-keyword
    // cell fails loudly instead of the schema quietly losing it.
    out.extend(node);
    out
}

fn tidy_value(value: Value) -> Value {
    match value {
        Value::Object(object) => Value::Object(tidy(object)),
        other => other,
    }
}

/// A doc comment's wrapped lines read as one line; a blank line stays a paragraph break.
fn tidy_description(text: &str) -> String {
    text.trim()
        .split("\n\n")
        .map(|paragraph| paragraph.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect::<Vec<_>>()
        .join("\n\n")
}

fn is_null_schema(branch: &Value) -> bool {
    branch.get("type").and_then(Value::as_str) == Some("null")
}

/// `anyOf` / `oneOf` of one real branch and a null one is an `Option<T>`: the real branch, with
/// the outer keys (a field's description) kept.
fn collapse_optional(node: &mut Map<String, Value>) {
    for key in ["anyOf", "oneOf"] {
        let Some(Value::Array(branches)) = node.get(key) else {
            continue;
        };
        let real: Vec<&Value> = branches.iter().filter(|branch| !is_null_schema(branch)).collect();
        if real.len() != 1 || real.len() == branches.len() {
            continue;
        }
        let Some(Value::Object(inner)) = real.first().map(|branch| (*branch).clone()) else {
            continue;
        };
        node.remove(key);
        for (inner_key, value) in inner {
            node.entry(inner_key).or_insert(value);
        }
    }
}

/// A `oneOf` whose every branch is a `const` (what a documented enum derives to) becomes one
/// `enum`; each variant's doc moves into the field's description as a line of its own.
fn fold_documented_enum(node: &mut Map<String, Value>) {
    let Some(Value::Array(branches)) = node.get("oneOf") else {
        return;
    };
    let all_consts = !branches.is_empty() && branches.iter().all(|branch| branch.get("const").is_some());
    if !all_consts {
        return;
    }
    let mut tokens = Vec::new();
    let mut docs = Vec::new();
    for branch in branches {
        let token = branch.get("const").cloned().unwrap_or(Value::Null);
        if let (Some(name), Some(doc)) = (token.as_str(), branch.get("description").and_then(Value::as_str)) {
            docs.push(format!("{name}: {}", tidy_description(doc)));
        }
        tokens.push(token);
    }
    node.remove("oneOf");
    node.insert("type".into(), json!("string"));
    node.insert("enum".into(), Value::Array(tokens));
    if !docs.is_empty() {
        let own = node
            .get("description")
            .and_then(Value::as_str)
            .map(tidy_description)
            .unwrap_or_default();
        let joined = if own.is_empty() {
            docs.join(" ")
        } else {
            format!("{own} {}", docs.join(" "))
        };
        node.insert("description".into(), json!(joined));
    }
}

/// `"type": ["integer", "null"]` is an `Option`: the type without the null.
fn strip_null_type(node: &mut Map<String, Value>) {
    let Some(Value::Array(kinds)) = node.get("type") else {
        return;
    };
    let real: Vec<Value> = kinds
        .iter()
        .filter(|kind| kind.as_str() != Some("null"))
        .cloned()
        .collect();
    let replacement = if real.len() == 1 {
        real[0].clone()
    } else {
        Value::Array(real)
    };
    node.insert("type".into(), replacement);
}

#[cfg(test)]
mod tests;
