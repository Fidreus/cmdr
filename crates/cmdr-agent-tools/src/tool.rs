//! The typed unit behind each tool: a request, an answer, and refusals as types, and one `run`
//! over the host's seams. Only [`Tool::shape`] and the adapter in `json.rs` know the wire.
//!
//! A trait, not a macro: the associated types give the adapter one generic `json::run::<T>`
//! that reads every part typed, the signature stays visible to readers and codegraph, and a
//! compile error points at the tool's own code. Static dispatch only, so no `async_trait` and
//! no `dyn`.

use std::future::Future;

use schemars::JsonSchema;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::ctx::CallCtx;
use crate::host::Host;

/// One caller-facing verb over explicit places: a typed request, a typed answer, typed
/// failures, and a run over the host's seams.
///
/// ❌ No `serde_json::Value` in the request, the answer, or a refusal: JSON lives in `shape` and
/// the adapter. A request's fields are `pub(crate)` and derive only `Deserialize`, `JsonSchema`,
/// and `Debug`, so a field the operation never reads is a compiler warning (a derived
/// `Serialize` or `PartialEq` would read every field and silence it).
pub(crate) trait Tool {
    /// What the caller asked, its page included. Its derived schema is the tool's input schema.
    type Request: DeserializeOwned + JsonSchema + Send;
    /// What it found or did: raw values, no spoken twins, no budget cut. A miss is an answer.
    type Answer: Send;
    /// What only this tool refuses; [`NoRefusal`] for a tool with none.
    type Refusal: WireRefusal + Send;

    /// The operation. `+ Send`, so the table's boxed handler future stays `Send`.
    fn run(
        host: &Host,
        call: &CallCtx,
        request: Self::Request,
    ) -> impl Future<Output = Result<Self::Answer, Failure<Self::Refusal>>> + Send;

    /// The adapter's half: the answer as a model reads it, fitted to the budget, numbers spoken.
    fn shape(answer: Self::Answer, budget: usize) -> Value;

    /// TEMPORARY, deleted with the refusal commit: the sentence this tool's hand parser gave a
    /// bad or missing `field` (the params' top-level key), so the conversion commit holds every
    /// golden while the failures are still `data: null`.
    fn legacy_sentence(field: &str, params: &Value) -> String;
}

/// A tool's own refusal, serialized internally tagged (`#[serde(tag = "refusal")]`): the
/// variant's camelCase name is `data.refusal`, its fields are `data`'s other keys. Always
/// JSON-RPC -32602 (invalid params): a tool refuses what the caller asked.
pub(crate) trait WireRefusal: Serialize + Sized {
    /// The sentence a model reads (`message`).
    fn message(&self) -> String;
    /// One value of every variant (a variant with a typed field once per value of it): the
    /// per-variant cells and `refusal_tokens()` read it.
    fn every_variant() -> Vec<Self>;
}

/// The refusal of a tool that has none of its own.
#[derive(Serialize, Debug)]
pub(crate) enum NoRefusal {}

impl WireRefusal for NoRefusal {
    fn message(&self) -> String {
        match *self {}
    }

    fn every_variant() -> Vec<Self> {
        Vec::new()
    }
}

/// What any operation can fail with besides its own refusals.
#[derive(Debug)]
pub(crate) enum Failure<R> {
    /// -32602, `data` from `R`.
    Tool(R),
    /// -32602, `refusal: "invalidParams"` with `field`, `got`, `takes`: a check past decoding (a
    /// range, a pairing). `takes: None` reads the field's schema; the adapter fills `got` from
    /// the params.
    InvalidParam {
        /// The request field, as the caller spells it.
        field: &'static str,
        /// What the field takes, in words, when its schema can't say it.
        takes: Option<&'static str>,
    },
    /// -32603, `refusal: "unavailable"` with `seam`: this host didn't supply what the tool reads.
    Unavailable(&'static str),
    /// -32603, `data: null`: something on the host's side broke. Not a refusal, so no token.
    Internal(String),
}

impl<R> Failure<R> {
    /// Something on the host's side broke.
    pub(crate) fn internal(error: impl ToString) -> Self {
        Self::Internal(error.to_string())
    }
}
