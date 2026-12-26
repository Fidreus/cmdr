//! Cancellation tokens for AI calls that live inside `ai`: `stream_folder_suggestions`, which the
//! frontend also stops by its request id, and the calls nobody names (a search or selection
//! translation, a model-list refresh, a connection check), which take a [`CallRegistration`].
//!
//! Turning cloud AI off trips all of them but the ones the on-device model answers ([`cancel_cloud`]).
//! ❗ Register BEFORE the call's consent check: a "no" after the check then always finds the entry.
//!
//! Why a separate registry rather than reusing `MANAGER`: this state is purely about
//! AI call lifecycle, not file-manager AI state. Keeping it isolated avoids
//! expanding `ManagerState` and lets us drop entries on task end without a wider lock.

use crate::ignore_poison::IgnorePoison;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex};
use tokio_util::sync::CancellationToken;

struct Entry {
    token: CancellationToken,
    /// Whether the on-device model answers it. A call counts as cloud until it says otherwise.
    on_device: bool,
}

static STREAM_CANCEL_TOKENS: LazyLock<Mutex<HashMap<String, Entry>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

/// Registers a fresh `CancellationToken` for `request_id` and returns a clone for the
/// task to await. If `request_id` collides with an existing entry (UUID collision is
/// astronomically unlikely; buggy frontend possible) the prior token is silently
/// orphaned; the prior task will keep running until natural completion.
pub(crate) fn register_stream(request_id: &str) -> CancellationToken {
    let token = CancellationToken::new();
    let entry = Entry {
        token: token.clone(),
        on_device: false,
    };
    STREAM_CANCEL_TOKENS
        .lock_ignore_poison()
        .insert(request_id.to_owned(), entry);
    token
}

/// Says where the call registered as `request_id` goes, so cloud AI going off leaves an on-device one be.
///
/// ❗ `true` only once a backend past its gates is the local one, and `false` again BEFORE asking for the
/// next: a call that may go to the cloud has to be there for a "no" to find.
pub(super) fn set_on_device(request_id: &str, on_device: bool) {
    if let Some(entry) = STREAM_CANCEL_TOKENS.lock_ignore_poison().get_mut(request_id) {
        entry.on_device = on_device;
    }
}

/// Removes the token for `request_id` from the registry. The task calls this from its
/// RAII guard; safe to call even if `cancel_stream` already removed the entry.
pub(super) fn unregister_stream(request_id: &str) {
    STREAM_CANCEL_TOKENS.lock_ignore_poison().remove(request_id);
}

/// Cancels and removes the token for `request_id`. Idempotent: missing id is a no-op
/// (the stream may have already completed and unregistered). `CancellationToken::cancel`
/// is itself idempotent.
pub fn cancel_stream(request_id: &str) {
    if let Some(entry) = STREAM_CANCEL_TOKENS.lock_ignore_poison().remove(request_id) {
        entry.token.cancel();
    }
}

/// The place of a call nobody stops by name, for as long as this lives.
pub(super) struct CallRegistration {
    id: String,
    token: CancellationToken,
}

impl CallRegistration {
    pub(super) fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        // Can't meet a suggestion's id, which is a UUID.
        let id = format!("call-{}", NEXT.fetch_add(1, Ordering::Relaxed));
        let token = register_stream(&id);
        Self { id, token }
    }

    /// [`set_on_device`] for this call.
    pub(super) fn set_on_device(&self, on_device: bool) {
        set_on_device(&self.id, on_device);
    }

    pub(super) fn is_stopped(&self) -> bool {
        self.token.is_cancelled()
    }

    /// Runs `call`, or drops it the moment it's stopped (`None`), which closes its connection. A
    /// call stopped before this never starts.
    pub(super) async fn unless_stopped<T>(&self, call: impl Future<Output = T>) -> Option<T> {
        tokio::select! {
            biased;
            () = self.token.cancelled() => None,
            answer = call => Some(answer),
        }
    }
}

impl Drop for CallRegistration {
    fn drop(&mut self) {
        unregister_stream(&self.id);
    }
}

/// Cancel and remove every registered call: the organization's AI policy narrowed. Returns how many
/// were cancelled.
pub(super) fn cancel_all() -> usize {
    cancel_where(|_| true)
}

/// The same for the calls that go to a cloud service: the person turned cloud AI off, which says nothing
/// about the model on their own machine.
pub(super) fn cancel_cloud() -> usize {
    cancel_where(|entry| !entry.on_device)
}

fn cancel_where(goes: impl Fn(&Entry) -> bool) -> usize {
    let taken: Vec<Entry> = STREAM_CANCEL_TOKENS
        .lock_ignore_poison()
        .extract_if(|_, entry| goes(entry))
        .map(|(_, entry)| entry)
        .collect();
    for entry in &taken {
        entry.token.cancel();
    }
    taken.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A finished call leaves nothing behind, and one stopped before it starts never does.
    #[tokio::test]
    async fn a_registered_call_runs_until_it_is_stopped() {
        let call = CallRegistration::new();
        assert_eq!(call.unless_stopped(async { 7 }).await, Some(7));

        assert_eq!(cancel_all(), 1);
        assert!(call.is_stopped());
        assert_eq!(call.unless_stopped(async { 7 }).await, None);

        drop(CallRegistration::new());
        assert_eq!(cancel_all(), 0);
    }

    /// Turning cloud AI off stops every open suggestion stream at once. The registry is a
    /// process-global, so the ids are deliberately unlike the UUIDs the app uses.
    #[test]
    fn cancel_all_trips_every_registered_stream() {
        let first = register_stream("cancel-all-test-1");
        let second = register_stream("cancel-all-test-2");

        assert!(cancel_all() >= 2, "both streams were registered");
        assert!(first.is_cancelled());
        assert!(second.is_cancelled());
        unregister_stream("cancel-all-test-1");
        unregister_stream("cancel-all-test-2");
    }
}
