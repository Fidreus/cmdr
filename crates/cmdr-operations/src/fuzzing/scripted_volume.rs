//! [`ScriptedVolume`]: the outermost layer of every side the harness hands the
//! engine. It forwards the whole `Volume` trait (`forward_volume_methods!`'s
//! full form, so no answer reaches a trait default unseen) and records every
//! async call in one [`CallTrace`] the two sides share: a call's place in that
//! trace is its global count, which is what an interrupt's `k` will name.

use std::sync::{Arc, Mutex};
use std::thread::ThreadId;

use cmdr_fs::app_path::AppPathBuf;
use cmdr_fs::ignore_poison::IgnorePoison;
use cmdr_fs::volume::Volume;

/// Which side of the pair a volume plays. A same-volume pair is side A alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Side {
    /// The first side (bytes 1–2 of the input).
    A,
    /// The second side (bytes 3–4).
    B,
}

/// One async `Volume` call, as the engine made it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Call {
    /// The side whose volume took it.
    pub(crate) side: Side,
    /// The trait method's name.
    pub(crate) method: &'static str,
    /// Its `&AppPath` and `&[AppPathBuf]` arguments, in order.
    pub(crate) paths: Vec<AppPathBuf>,
    /// The thread that made the call, so a call off the runtime shows.
    pub(crate) thread: ThreadId,
}

/// Every call both sides took, in the order they were made.
// DEFAULT-OK: an empty trace is the truth before the first call.
#[derive(Debug, Default)]
pub(crate) struct CallTrace {
    calls: Mutex<Vec<Call>>,
}

impl CallTrace {
    /// The calls so far.
    pub(crate) fn calls(&self) -> Vec<Call> {
        self.calls.lock_ignore_poison().clone()
    }

    fn record(&self, call: Call) {
        self.calls.lock_ignore_poison().push(call);
    }
}

/// A side's outermost wrapper: every answer is the inner volume's, and every
/// async call lands in the shared trace as it's made (sync capability getters
/// carry no I/O and stay out of it).
///
/// A derived method (`open_read_stream_for_copy`, `delete_files`) reaches the
/// inner volume whole, so the trace names the call the ENGINE made, once,
/// whatever the inner volume's default does with it.
pub(crate) struct ScriptedVolume {
    inner: Arc<dyn Volume>,
    side: Side,
    trace: Arc<CallTrace>,
}

impl ScriptedVolume {
    /// Wraps `inner` as `side`, recording into `trace`.
    pub(crate) fn wrap(inner: Arc<dyn Volume>, side: Side, trace: Arc<CallTrace>) -> Arc<Self> {
        Arc::new(Self { inner, side, trace })
    }

    /// The `traced by` hook: one call, recorded as it's made.
    fn trace(&self, method: &'static str, paths: Vec<AppPathBuf>) {
        self.trace.record(Call {
            side: self.side,
            method,
            paths,
            thread: std::thread::current().id(),
        });
    }
}

crate::forward_volume_methods!(impl Volume for ScriptedVolume, inner => every_other_method; traced by trace {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
});

#[cfg(test)]
#[path = "scripted_volume_tests.rs"]
mod tests;
