//! Every tool's JSON input schema, one function per tool named after it. The host's table
//! entry says `schema: cmdr_agent_tools::schemas::<tool>()`.
//!
//! The wire bytes are pinned by the app's tools-list fixture, so each `json!` block is
//! authored in the order a model reads it: the app builds serde_json with
//! `preserve_order`, which keeps keys in authored order. Every schema closes itself
//! (`additionalProperties: false`), and every property has a `type`.

use serde_json::{Value, json};

/// `queue`: pause, resume, or cancel operations, or answer what they wait on.
pub fn queue() -> Value {
    json!({
        "type": "object",
        "properties": {
            "action": {
                "type": "string",
                "enum": ["pause", "resume", "cancel", "continue_without_gone", "skip_locked", "pause_all", "resume_all"],
                "description": "pause | resume | cancel | continue_without_gone | skip_locked | pause_all | resume_all. pause acts on a running operation; a queued one isn't touching a device yet, so pausing it is refused rather than silently ignored. cancel keeps what's already written. continue_without_gone answers an operation's pendingSourcesGone question by carrying on with the sources still there (cancel is the other answer). skip_locked answers a move's pendingLockedSources question by leaving the Locked items where they are and moving the rest (cancel is another answer)."
            },
            "operationId": {
                "type": "string",
                "description": "Operation to act on (required for pause / resume / cancel / continue_without_gone / skip_locked unless operationIds is given). See cmdr://state operations."
            },
            "operationIds": {
                "type": "array",
                "items": { "type": "string" },
                "description": "For cancel only: several operations to cancel at once."
            }
        },
        "required": ["action"],
        "additionalProperties": false
    })
}

/// `queue_move_locked`: answer a move's Locked-items question by unlocking them for the move.
pub fn queue_move_locked() -> Value {
    json!({
        "type": "object",
        "properties": {
            "operationId": {
                "type": "string",
                "description": "The move parked on a pendingLockedSources question. See cmdr://state operations."
            }
        },
        "required": ["operationId"],
        "additionalProperties": false
    })
}
