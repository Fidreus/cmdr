//! Files that go a few at a time, so the round trips to a server overlap ([`Window`]).
//!
//! A volume delete (`delete/volume_files.rs`) keeps its window full: the next file goes as soon as any
//! has answered. The originals of a move (`transfer/volume/source_sweep.rs`) and of a compress
//! (`delete/packed_sweep.rs`) go in groups ([`side_by_side`]): how many go together, what one file's
//! turn can come to, and what a group's turns add up to. `delete/DETAILS.md` § "Originals a compress
//! packed" and § "A few files on their way at once".
//!
//! ❗ In a group, each file goes right after its own answer ([`side_by_side`]), ❌ never once its whole group has
//! answered: a slow answer would age all the others, and a save in that time would be lost.

use std::future::{Future, poll_fn};
use std::pin::Pin;
use std::task::Poll;

use cmdr_fs::app_path::{AppPath, AppPathBuf};
use cmdr_fs::volume::{Volume, VolumeError};

/// The most files that go together on a server that takes requests side by side: enough to hide
/// the round trips, few enough that a Cancel waits for a handful of deletes.
const GOING_TOGETHER: usize = 16;

/// How many files of a folder go together: what the volume takes in one request, or at a time, and
/// one on a local disk. One on a phone over MTP too, which takes one request at a time.
pub(crate) fn going_together(volume: &dyn Volume) -> usize {
    if volume.supports_local_fs_access() || volume.stat_lists_the_parent() {
        return 1;
    }
    match volume.delete_batch_size() {
        Some(batch) => batch.get(),
        None => volume.max_concurrent_ops().clamp(1, GOING_TOGETHER),
    }
}

/// How many deletes a volume delete keeps under way on `volume`: what it takes at a time
/// (`Volume::max_concurrent_deletes`), and one request where a request is a whole batch.
pub(crate) fn deletes_at_once(volume: &dyn Volume) -> usize {
    match volume.delete_batch_size() {
        Some(_) => 1,
        None => volume.max_concurrent_deletes().get(),
    }
}

/// Calls under way together, each answering when it's through, whatever the others do. Of several
/// that are through, the one that went in first answers first, so a run is the same every time.
///
/// ❗ Dropping one that holds calls drops them, and with them the word on what they did: ask
/// [`Self::next`] until it's `None`.
pub(crate) struct Window<F: Future> {
    under_way: Vec<Placed<F>>,
    /// How many calls went in, so also the next one's place.
    sent: usize,
    /// The last call that went in beside another one.
    last_beside_another: Option<usize>,
}

/// One call's answer.
pub(crate) struct Answered<T> {
    /// Which call it was, counted from 0 in the order they went in.
    pub(crate) place: usize,
    /// Whether another call was under way at any time while this one was.
    pub(crate) had_company: bool,
    pub(crate) answer: T,
}

/// A call that remembers its place.
struct Placed<F> {
    place: usize,
    call: Pin<Box<F>>,
}

impl<F: Future> Window<F> {
    pub(crate) fn new() -> Self {
        Self {
            under_way: Vec::new(),
            sent: 0,
            last_beside_another: None,
        }
    }

    /// How many calls are under way.
    pub(crate) fn len(&self) -> usize {
        self.under_way.len()
    }

    /// Puts `call` beside the others. It starts at the next [`Self::next`].
    pub(crate) fn send(&mut self, call: F) {
        if !self.under_way.is_empty() {
            self.last_beside_another = Some(self.sent);
        }
        self.under_way.push(Placed {
            place: self.sent,
            call: Box::pin(call),
        });
        self.sent += 1;
    }

    /// Runs them all until one answers; `None` once none is left.
    pub(crate) async fn next(&mut self) -> Option<Answered<F::Output>> {
        if self.under_way.is_empty() {
            return None;
        }
        // All of them each time: a handful, and what woke this may be any.
        let (place, answer) = poll_fn(|context| {
            for at in 0..self.under_way.len() {
                if let Poll::Ready(answer) = self.under_way[at].call.as_mut().poll(context) {
                    return Poll::Ready((self.under_way.remove(at).place, answer));
                }
            }
            Poll::Pending
        })
        .await;
        Some(Answered {
            place,
            // One that went in at `place` or later met it: it hadn't answered by then.
            had_company: self.last_beside_another.is_some_and(|last| last >= place),
            answer,
        })
    }
}

/// How one file's turn ended. `K`: why a file stays.
pub(crate) enum Turn<K> {
    Went,
    /// Something else had taken it already.
    WasGone,
    Stays(K),
    /// A Cancel or a Pause came before its delete was sent.
    Halted,
    /// The question or the delete failed. `sent`: the delete was out by then, so a dropped
    /// connection leaves open whether it went.
    Failed {
        error: VolumeError,
        sent: bool,
    },
}

impl<K> Turn<K> {
    pub(crate) fn not_sent(error: VolumeError) -> Self {
        Self::Failed { error, sent: false }
    }

    pub(crate) fn of_delete(answer: Result<(), VolumeError>) -> Self {
        match answer {
            Ok(()) => Self::Went,
            Err(VolumeError::NotFound(_)) => Self::WasGone,
            Err(error) => Self::Failed { error, sent: true },
        }
    }
}

/// One turn for each of `files`, in order, all under way together. `take` asks about one file and
/// deletes it on that answer.
pub(crate) async fn side_by_side<'f, K, F>(files: &'f [AppPathBuf], take: impl Fn(&'f AppPath) -> F) -> Vec<Turn<K>>
where
    F: Future<Output = Turn<K>>,
{
    let mut window = Window::new();
    for file in files {
        window.send(take(file));
    }
    let mut turns: Vec<Answered<Turn<K>>> = Vec::with_capacity(files.len());
    while let Some(turn) = window.next().await {
        turns.push(turn);
    }
    turns.sort_unstable_by_key(|turn| turn.place);
    turns.into_iter().map(|turn| turn.answer).collect()
}

/// Why no further file goes for now.
pub(crate) enum Stop {
    Halted,
    /// The connection went, or the volume says the operation was cancelled.
    Lost(VolumeError),
}

/// What a group's turns came to, once each was counted.
pub(crate) struct GroupEnd<'f> {
    pub(crate) stop: Option<(&'f AppPathBuf, Stop)>,
    /// The files the volume wouldn't delete, or say anything about, in order.
    pub(crate) refused: Vec<(&'f AppPathBuf, VolumeError)>,
}

/// Hands each file's turn to `count`, and sorts out what they leave to do. ❗ All of them are counted
/// before anything ends the run. A halt is the reason that counts, then a dropped connection, which is
/// waited for: a refusal beside one says nothing yet.
pub(crate) fn settle_group<'f, K>(
    files: &'f [AppPathBuf],
    turns: Vec<Turn<K>>,
    mut count: impl FnMut(&'f AppPath, &Turn<K>),
) -> GroupEnd<'f> {
    let mut end = GroupEnd {
        stop: None,
        refused: Vec::new(),
    };
    for (file, turn) in files.iter().zip(turns) {
        count(file, &turn);
        match turn {
            Turn::Went | Turn::WasGone | Turn::Stays(_) => {}
            Turn::Halted => end.stop = Some((file, Stop::Halted)),
            Turn::Failed { error, .. } if matches!(error, VolumeError::Cancelled(_)) => {
                if !matches!(end.stop, Some((_, Stop::Halted))) {
                    end.stop = Some((file, Stop::Lost(error)));
                }
            }
            Turn::Failed { error, .. } if ends_the_sweep(&error) => {
                end.stop.get_or_insert((file, Stop::Lost(error)));
            }
            Turn::Failed { error, .. } => end.refused.push((file, error)),
        }
    }
    end
}

/// Whether a file that `volume` turned down in a group of `together` gets one more turn, by itself: a
/// server may refuse one only for being busy with the one beside it (WebDAV's `423` from a server that
/// locks as it deletes). A batch is one request, so nothing was beside it.
pub(crate) fn earns_a_turn_alone(volume: &dyn Volume, together: usize) -> bool {
    together > 1 && volume.delete_batch_size().is_none()
}

/// Whether a server may say `error` of a file only for being busy with the one beside it: a lock it
/// takes to delete, or, over SMB, a `._` file that goes along with its own.
pub(crate) fn may_be_a_busy_neighbor(error: &VolumeError) -> bool {
    matches!(error, VolumeError::FileInUse(_) | VolumeError::DeletePending(_))
}

/// Whether `error` is about the connection or a Cancel, and so about no single file.
pub(crate) fn ends_the_sweep(error: &VolumeError) -> bool {
    error.transport_fault().is_some() || matches!(error, VolumeError::Cancelled(_))
}
