//! The items nobody can tell about: the one step that gave them their name at the destination went out,
//! and a server that was lost never said whether it did it.
//!
//! **In two halves**, since who sends that step doesn't know whose item it is, and who knows the item
//! doesn't see the step. The step marks the place ([`InTheAir`], [`NotSure::may_have_landed`]); the
//! item's own route, which is [`UntilSure`], reads the mark as it ends. An item that turns out to have
//! landed takes its mark back, so one that rode out a drop is never listed.
//!
//! ❗ A dropped future counts as well: a concurrent sibling the driver lets go, a wait a Cancel ends.
//! Both types answer in their `Drop`, the step's before the item's.
//!
//! ❗ A landing that a disk of this computer refused, and whose temp nobody could take away again, ends
//! the operation the same way ([`NotSure::was_refused`]), but it isn't listed: that file didn't arrive.
//!
//! It's apart from what failed: that provably didn't land. An item here ends the operation
//! ([`NotSure::is_unsure_of`]), and no route that ends in an error puts an item in a ledger of what was
//! carried, so a move keeps its original. Only for an operation that carries on past failures: any
//! other marks nothing.

use std::path::Path;
use std::sync::Mutex;

use cmdr_fs::app_path::AppPath;
use cmdr_fs::ignore_poison::IgnorePoison;

use super::mounted_dates::is_on_a_mounted_share;
use super::types::NotSureItem;
use super::wire_paths::engine_text;

/// What one operation isn't sure of. Lives with the rest of what it carries on past
/// (`carry_on.rs::CarryOn`).
// DEFAULT-OK: lists nothing, like the operation that stops at its first failure.
#[derive(Debug, Default)]
pub(crate) struct NotSure {
    is_kept: bool,
    noted: Mutex<Noted>,
}

/// The marked places, and the items whose route has ended on one.
// DEFAULT-OK: nothing sent yet.
#[derive(Debug, Default)]
struct Noted {
    places: Vec<Marked>,
    items: Vec<NotSureItem>,
    /// The route of one that [was refused](Why::Refused) has ended.
    ended_on_a_refusal: bool,
}

#[derive(Debug)]
struct Marked {
    /// Its wire path at the destination.
    place: String,
    why: Why,
}

/// What a mark says. Only what's told about the item hangs on it: the operation stops on either.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Why {
    MayHaveLanded,
    /// It didn't land, and what it left behind is still there.
    Refused,
}

impl NotSure {
    /// From here on it's kept.
    pub(crate) fn keep(&mut self) {
        self.is_kept = true;
    }

    /// A step that may have put an item at `place` (its wire text) got no answer.
    pub(crate) fn may_have_landed(&self, place: impl FnOnce() -> String) {
        self.mark(place, Why::MayHaveLanded);
    }

    /// A disk of this computer refused to put an item at `place`, and its temp stayed.
    pub(crate) fn was_refused(&self, place: impl FnOnce() -> String) {
        self.mark(place, Why::Refused);
    }

    /// ❗ A doubt outlasts a refusal: whatever was refused later, the earlier step may have landed it.
    fn mark(&self, place: impl FnOnce() -> String, why: Why) {
        if !self.is_kept {
            return;
        }
        let place = place();
        let mut noted = self.noted.lock_ignore_poison();
        match noted.places.iter_mut().find(|marked| marked.place == place) {
            Some(marked) if why == Why::MayHaveLanded => marked.why = why,
            Some(_) => {}
            None => noted.places.push(Marked { place, why }),
        }
    }

    /// Lists `item`, which the operation ends on.
    pub(crate) fn list(&self, item: NotSureItem) {
        if self.is_kept {
            self.noted.lock_ignore_poison().items.push(item);
        }
    }

    /// Whether nobody can tell about the item that was to take `place`, or about any item that has
    /// ended. ❗ The operation stops then, whatever the item's own error says.
    pub(crate) fn is_unsure_of(&self, place: &str) -> bool {
        let noted = self.noted.lock_ignore_poison();
        !noted.items.is_empty() || noted.ended_on_a_refusal || noted.places.iter().any(|marked| marked.place == place)
    }

    pub(crate) fn items(&self) -> Vec<NotSureItem> {
        self.noted.lock_ignore_poison().items.clone()
    }

    /// Takes the mark at `place` back, and answers what it said.
    fn take_mark(&self, place: &str) -> Option<Why> {
        let mut noted = self.noted.lock_ignore_poison();
        let marked = noted.places.iter().position(|marked| marked.place == place)?;
        Some(noted.places.swap_remove(marked).why)
    }
}

/// One item on its way to one place, held by the route that knows both for as long as it works on it.
pub(crate) struct UntilSure<'a> {
    not_sure: &'a NotSure,
    /// Taken as it's listed. `None` for an operation that stops at its first failure, which lists nothing.
    item: Option<NotSureItem>,
}

impl<'a> UntilSure<'a> {
    pub(crate) fn of(not_sure: &'a NotSure, item: impl FnOnce() -> NotSureItem) -> Self {
        let item = not_sure.is_kept.then(item);
        Self { not_sure, item }
    }

    /// It's at its place, whatever went unanswered on the way there.
    pub(crate) fn landed(mut self) {
        if let Some(item) = self.item.take() {
            self.not_sure.take_mark(&item.place);
        }
    }
}

impl Drop for UntilSure<'_> {
    fn drop(&mut self) {
        let Some(item) = self.item.take() else { return };
        match self.not_sure.take_mark(&item.place) {
            Some(Why::MayHaveLanded) => self.not_sure.list(item),
            // The disk that refused may be one with a share mounted below it, and the item is on that share.
            Some(Why::Refused) if !item.on_this_computer => self.not_sure.list(item),
            Some(Why::Refused) => self.not_sure.noted.lock_ignore_poison().ended_on_a_refusal = true,
            None => {}
        }
    }
}

/// A request that puts an item at its final name by itself, from before it goes out until its answer.
/// Dropped before that, it marks the place.
pub(crate) struct InTheAir<'a> {
    not_sure: &'a NotSure,
    place: Option<&'a AppPath>,
}

impl<'a> InTheAir<'a> {
    /// `place`: `None` for a request that can't.
    pub(crate) fn to(not_sure: &'a NotSure, place: Option<&'a AppPath>) -> Self {
        Self { not_sure, place }
    }

    /// The answer came, and says what the request did.
    pub(crate) fn answered(mut self) {
        self.place = None;
    }
}

impl Drop for InTheAir<'_> {
    fn drop(&mut self) {
        if let Some(place) = self.place {
            self.not_sure.may_have_landed(|| place.wire().into_owned());
        }
    }
}

/// The local routes' [`UntilSure`]: they take one item at a time, so every mark is about the `source`
/// whose step ended in an error, wherever a clash sent it.
pub(crate) fn list_local(not_sure: &NotSure, source: &Path, is_folder: bool) {
    if !not_sure.is_kept {
        return;
    }
    let places = std::mem::take(&mut not_sure.noted.lock_ignore_poison().places);
    for Marked { place, .. } in places {
        let on_a_share = Path::new(&place).parent().is_some_and(is_on_a_mounted_share);
        not_sure.list(NotSureItem {
            path: engine_text(source),
            is_folder,
            place,
            on_this_computer: !on_a_share,
        });
    }
}

#[cfg(test)]
#[path = "not_sure_tests.rs"]
mod tests;
