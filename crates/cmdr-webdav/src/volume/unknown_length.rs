//! An upload whose length nobody knows until its source ends (a single `.gz`,
//! decoded as it goes): whether this server takes one, and the proof that it
//! kept all of it. `DETAILS.md` § "An upload of unknown length".
//!
//! Such an upload is a `PUT` with no `Content-Length` (`writes.rs`), which every
//! server we've watched stores byte for byte. ❗ A 2xx alone proves nothing
//! about the ones we haven't: a proxy or a FastCGI hand-off that doesn't speak
//! chunked bodies can answer 201 and store none of it, or a part, and with no
//! length on the request the server had nothing to check either. So each one is
//! asked back for its length, and one that didn't take sends the file again with
//! its length. Whether the SERVER then counts as needing lengths, until the next
//! connect, is [`UnknownLengths`]' to weigh.

use std::ops::ControlFlow;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::Duration;

use cmdr_fs::log_error::LogError;
use cmdr_fs::log_private::LogPrivate;
use cmdr_fs::pluralize::pluralize_grouped;
use cmdr_fs::volume::{StreamLength, VolumeError};
use reqwest::{Response, StatusCode};

use super::WebdavVolume;
use crate::errors::{Attempted, map_refusal};
use crate::transport::WebdavClient;

/// How often an upload reports progress while its body, or a question about
/// it, is on its way: how long a Cancel can go unheard.
pub(super) const PROGRESS_TICK: Duration = Duration::from_millis(200);

/// What an upload tells its caller as it goes: the bytes sent so far. `Break`
/// cancels it.
pub(super) type OnSent<'a> = &'a (dyn Fn(u64) -> ControlFlow<()> + Sync);

/// Why an upload of unknown length has to go again with its length.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LengthNeeded {
    /// The server refused it with this status, which says nothing about the
    /// file itself ([`Self::behind`]).
    Refused(StatusCode),
    /// It answered 2xx before the body ended, so it can't have stored it all.
    AnsweredEarly,
    /// The connection ended with no answer, and the server is still there: it
    /// answered a fresh `OPTIONS` within its budget.
    CutOff,
    /// It answered 2xx, and lists the file at another length.
    StoredOtherwise,
    /// It answered 2xx, and gave no length to check that by.
    Unconfirmed,
}

impl LengthNeeded {
    /// What a refusal of such an upload with `status` says about its length:
    /// `None` when it states a fact the same file would meet with its length
    /// too, about the account, the target, or the room, or when `error`, what
    /// it maps to, is the connection's fault. Then `error` is the answer.
    ///
    /// ❗ Any other might be about the length, and few servers say so well (a
    /// 400 from a proxy, a 500 from a hand-off that lost the body). Sending the
    /// file once more with it finds out, and a wrong guess ends with that
    /// upload's own refusal.
    pub(super) fn behind(status: StatusCode, error: &VolumeError) -> Option<Self> {
        let states_a_fact = matches!(
            status,
            StatusCode::UNAUTHORIZED
                | StatusCode::FORBIDDEN
                | StatusCode::NOT_FOUND
                | StatusCode::CONFLICT
                | StatusCode::PAYLOAD_TOO_LARGE
                | StatusCode::LOCKED
                | StatusCode::INSUFFICIENT_STORAGE
        );
        (!states_a_fact && error.transport_fault().is_none()).then_some(Self::Refused(status))
    }

    /// Whether this alone shows that the server needs lengths. The rest fits a
    /// healthy one too: a busy server's 503, a kept-alive connection closed just
    /// as the upload took it, a listing that didn't come.
    fn is_conclusive(self) -> bool {
        match self {
            // It wants a length (411), or doesn't know the transfer coding that
            // does without one (501, RFC 9112 § 6.1).
            Self::Refused(status) => matches!(status, StatusCode::LENGTH_REQUIRED | StatusCode::NOT_IMPLEMENTED),
            Self::AnsweredEarly | Self::StoredOtherwise => true,
            Self::CutOff | Self::Unconfirmed => false,
        }
    }
}

/// Whether the server on this connection takes uploads of unknown length, as
/// far as they've shown: yes, until one shows conclusively that it doesn't, or
/// [`Self::SETTLED`] in a row, with none landing in between, suggest it.
///
/// One number, the strikes against it, so there's no state between "settled"
/// and "not" for parallel uploads to tear.
pub(super) struct UnknownLengths(AtomicU8);

impl UnknownLengths {
    /// The strikes that settle it. A conclusive one counts for all of them.
    const SETTLED: u8 = 2;

    pub(super) fn new() -> Self {
        Self(AtomicU8::new(0))
    }

    fn are_taken(&self) -> bool {
        self.0.load(Ordering::Relaxed) < Self::SETTLED
    }

    /// One had to go again with its length. Whether it's settled now.
    fn strike(&self, why: LengthNeeded) -> bool {
        let strikes = if why.is_conclusive() { Self::SETTLED } else { 1 };
        let before = self.0.try_update(Ordering::Relaxed, Ordering::Relaxed, |before| {
            Some(before.saturating_add(strikes).min(Self::SETTLED))
        });
        before.is_ok_and(|before| before + strikes >= Self::SETTLED)
    }

    /// One landed whole. ❗ Clears a suggestion, ❌ never a settled answer: it may
    /// have been on its way since before that.
    fn landed(&self) {
        // allowed-discarded-outcome: a miss means there's no lone strike to clear.
        let _ = self.0.compare_exchange(1, 0, Ordering::Relaxed, Ordering::Relaxed);
    }

    /// A new connection: whatever is behind the address now is asked afresh.
    pub(super) fn forget(&self) {
        self.0.store(0, Ordering::Relaxed);
    }
}

impl WebdavVolume {
    /// Whether this server still counts as taking an upload of unknown length:
    /// yes until it has shown otherwise. A reconnect asks it afresh.
    pub(super) fn takes_unknown_lengths(&self) -> bool {
        self.inner.unknown_lengths.are_taken()
    }

    /// Holds `why` against the server for what it's worth, and answers the error
    /// that has the transfer engine measure the file and send it again.
    pub(super) fn length_required(&self, target: &str, why: LengthNeeded) -> VolumeError {
        let from_now_on = if self.inner.unknown_lengths.strike(why) {
            "every file whose length shows only at its end is measured first until the next connect"
        } else {
            "this file is measured first; the next one like it isn't"
        };
        log::info!(
            target: "volume",
            "WebdavVolume::write_from_stream: {target}: the upload needs its length up front ({why:?}); {from_now_on}",
            target = LogPrivate::file_path(&target)
        );
        VolumeError::LengthRequired(target.to_string())
    }

    /// What `refusal`, of any request an upload of `length` to `target` takes,
    /// comes to: the ask for its length, when it named none and that may be why
    /// ([`LengthNeeded::behind`]), else the refusal itself.
    ///
    /// ❗ The whole answer, ❌ not its status alone: a 401 marked as a Digest
    /// nonce that ran out is the connection's fault, and only `map_refusal` sees
    /// the mark.
    pub(super) fn refused_upload(&self, target: &str, length: StreamLength, refusal: &Response) -> VolumeError {
        let error = map_refusal(refusal, target, Attempted::Reaching);
        match LengthNeeded::behind(refusal.status(), &error) {
            Some(why) if length == StreamLength::Unknown => self.length_required(target, why),
            _ => error,
        }
    }

    /// Asks the server how long the file at `target` is, after a 2xx to an
    /// upload of `sent` bytes that named no length. `Ok` only for exactly that.
    ///
    /// ❗ Cleans up nothing, like `stream_put`: a caller removes what's at
    /// `target` on any `Err`. A question the transport cut off is that failure;
    /// any other non-answer counts as a server whose word can't be checked.
    pub(super) async fn confirm_stored(
        &self,
        client: &WebdavClient,
        target: &str,
        sent: u64,
        on_sent: OnSent<'_>,
    ) -> Result<(), VolumeError> {
        let stored = match self.ticking(self.stat(client, target), sent, on_sent).await? {
            Ok(entry) => entry.size,
            Err(e) if e.transport_fault().is_some() => return Err(e),
            Err(e) => {
                log::debug!(
                    "WebdavVolume::write_from_stream: {target}: no length to check the upload by: {e}",
                    target = LogPrivate::file_path(&target),
                    e = LogError(&e)
                );
                None
            }
        };
        let why = match stored {
            Some(stored) if stored == sent => {
                self.inner.unknown_lengths.landed();
                return Ok(());
            }
            Some(_) => LengthNeeded::StoredOtherwise,
            None => LengthNeeded::Unconfirmed,
        };
        log::warn!(
            target: "volume",
            "WebdavVolume::write_from_stream: {target}: sent {sent}, and the server lists {stored:?}",
            sent = pluralize_grouped(sent, "byte"),
            target = LogPrivate::file_path(&target)
        );
        Err(self.length_required(target, why))
    }

    /// Waits for `work`, reporting `sent` every tick meanwhile, so a Cancel
    /// ends a wait that has no body on its way to end it.
    pub(super) async fn ticking<T>(
        &self,
        work: impl Future<Output = T>,
        sent: u64,
        on_sent: OnSent<'_>,
    ) -> Result<T, VolumeError> {
        let mut work = std::pin::pin!(work);
        let mut tick = tokio::time::interval(PROGRESS_TICK);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                done = &mut work => return Ok(done),
                _ = tick.tick() => {
                    if on_sent(sent).is_break() {
                        return Err(VolumeError::Cancelled(self.volume_id().to_string().into()));
                    }
                }
            }
        }
    }
}
