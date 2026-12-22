//! What changed about the slot since the thread's last turn: the model, and how much of the chat it
//! remembers. Each change becomes a timeline row and a live event. `../DETAILS.md` § Slot-change
//! events.

use super::LOG_TARGET;
use super::events::{AgentChatEvent, ChatEventSink, emit};
use super::types::TurnParams;
use crate::agent::store;

/// Record both facets, on the turn's first completed `respond`.
pub(super) fn record_slot_changes(conn: &rusqlite::Connection, params: &TurnParams<'_>, sink: &ChatEventSink) {
    record_model_transition(conn, params, sink);
    record_chat_memory_transition(conn, params, sink);
}

/// On the turn's first completed `respond`: if the effective model differs from the
/// conversation's last recorded one, persist a UI-facing model-change event row (BEFORE
/// this turn's user row, so the line sits between the turns) and tell the live rail;
/// then stamp `last_model`. Running at the first `End` on purpose: a failed first
/// attempt records nothing (crash case b), and the next successful turn re-runs this
/// comparison — the event is deferred, never lost. A conversation with no recorded model
/// yet (its first turn) only stamps; there is nothing to switch from.
fn record_model_transition(conn: &rusqlite::Connection, params: &TurnParams<'_>, sink: &ChatEventSink) {
    let last = match store::conversation_last_model(conn, params.conversation_id) {
        Ok(last) => last,
        Err(e) => {
            log::warn!(target: LOG_TARGET, "reading the conversation's last model failed: {e}");
            return;
        }
    };
    if last.as_deref() == Some(params.model.as_str()) {
        return;
    }
    if last.is_some() {
        let event = store::ConversationEvent::ModelChanged {
            model: params.model.clone(),
        };
        match store::append_event(conn, params.conversation_id, &event, params.now_secs) {
            Ok((message_id, seq)) => emit(
                sink,
                AgentChatEvent::ModelChanged {
                    message_id,
                    seq,
                    model: params.model.clone(),
                },
            ),
            Err(e) => log::warn!(target: LOG_TARGET, "recording the model-change event failed: {e}"),
        }
    }
    if let Err(e) = store::set_conversation_last_model(conn, params.conversation_id, &params.model) {
        log::warn!(target: LOG_TARGET, "stamping the conversation's model failed: {e}");
    }
}

/// The same comparison for the CHAT MEMORY SIZE: this turn's resolved prompt budget against
/// the one the conversation last used. A change means every reply from here on sees a
/// different amount of the chat, which a user who shrank the setting would otherwise only
/// notice as vaguer answers.
///
/// Its own comparison and its own event beside [`record_model_transition`], deliberately: a
/// model switch usually moves the budget too, and "switched to X" doesn't say by how much.
/// Both facets stamp only on the first `End`, so a failed attempt records neither and the
/// next successful turn re-runs both comparisons.
fn record_chat_memory_transition(conn: &rusqlite::Connection, params: &TurnParams<'_>, sink: &ChatEventSink) {
    let last = match store::conversation_last_chat_memory(conn, params.conversation_id) {
        Ok(last) => last,
        Err(e) => {
            log::warn!(target: LOG_TARGET, "reading the conversation's last chat memory size failed: {e}");
            return;
        }
    };
    if last == Some(params.chat_memory_tokens) {
        return;
    }
    if last.is_some() {
        let event = store::ConversationEvent::ChatMemoryChanged {
            chat_memory_tokens: params.chat_memory_tokens,
        };
        match store::append_event(conn, params.conversation_id, &event, params.now_secs) {
            Ok((message_id, seq)) => emit(
                sink,
                AgentChatEvent::ChatMemoryChanged {
                    message_id,
                    seq,
                    chat_memory_tokens: params.chat_memory_tokens,
                },
            ),
            Err(e) => log::warn!(target: LOG_TARGET, "recording the chat-memory-change event failed: {e}"),
        }
    }
    if let Err(e) = store::set_conversation_last_chat_memory(conn, params.conversation_id, params.chat_memory_tokens) {
        log::warn!(target: LOG_TARGET, "stamping the conversation's chat memory size failed: {e}");
    }
}
