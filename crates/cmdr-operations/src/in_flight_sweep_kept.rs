//! What a sweep does with an item whose record gives the ` (recovered)` name it was on its way to
//! (`in_flight_keeping.rs`): one that has it is said to the person, and one that never moved settles
//! by its kind's rule.

use std::borrow::Borrow;

use super::notices::{announce_landing_kept, announce_newer_version_kept, announce_original_kept};
use super::surface::{RescueNames, Standing, Surface};
use super::{At, ItemKind, Located, Outcome, TrackedItem, locate, name_matches_kind};
use crate::host::EngineHost;
use crate::unique_name::RESCUE_NAME_ATTEMPTS;

/// Settles `item`, on its way to `name`. `None` when it's still where its record says, so its kind's
/// rule decides, with no name given any more.
pub(super) async fn settle(host: &EngineHost, item: &TrackedItem, name: &str) -> Option<Outcome> {
    match locate(host, item).await {
        Located::Local(at) => settle_at(host, item, at, name).await,
        Located::Volume(at) => settle_at(host, item, at, name).await,
        Located::Unreachable => Some(Outcome::Deferred),
        Located::OutOfItsSpace => None,
    }
}

async fn settle_at<S: Surface>(host: &EngineHost, item: &TrackedItem, at: At<S>, name: &str) -> Option<Outcome> {
    let path: &S::Path = at.path.borrow();
    if !name_matches_kind(&item.kind, S::name_of(path)) {
        return None;
    }
    let (surface, drive_name) = (&at.surface, at.drive_name.as_deref());
    match surface.standing_at(path).await {
        Standing::Missing => {}
        Standing::Unknown => return Some(Outcome::Deferred),
        Standing::File { .. } | Standing::Other => return None,
    }
    let destination: &S::Path = at.destination.as_ref()?.borrow();
    let kept = rescue_name::<S>(destination, name)?;
    let kept: &S::Path = kept.borrow();
    let standing = surface.standing_at(kept).await;
    match (&item.kind, &standing) {
        // Another drive may answer for this one, as for any aside that isn't there.
        (_, Standing::Missing) if drive_name.is_some() && surface.has_no_folder(path).await => {
            return Some(Outcome::Deferred);
        }
        // The person has moved it on since.
        (_, Standing::Missing) => return Some(Outcome::AlreadyGone),
        (_, Standing::Unknown) => return Some(Outcome::Deferred),
        // Whole new bytes beside a name that's taken aren't said by a sweep that finishes them
        // either (`put_back::recover`).
        (ItemKind::Landing { expected_size, .. }, Standing::File { size, .. }) if size == expected_size => {}
        (ItemKind::Landing { .. }, _) => announce_landing_kept::<S>(host, drive_name, destination, kept),
        (
            ItemKind::FileAside {
                expected_size,
                only: Some(_),
                ..
            },
            _,
        ) if matches!(surface.standing_at(destination).await, Standing::File { size, .. } if size == *expected_size) => {
            announce_newer_version_kept::<S>(host, drive_name, destination, kept);
        }
        _ => announce_original_kept::<S>(host, drive_name, destination, kept),
    }
    Some(Outcome::Recovered)
}

/// The one of the names a rescue tries for `destination` that a record spells as `name`. ❗ `None` for
/// any other: a record can't point the look, or the notice, anywhere else.
fn rescue_name<S: Surface>(destination: &S::Path, name: &str) -> Option<S::Owned> {
    let is_it = |path: &S::Owned| S::journal_name(path.borrow()).as_deref() == Some(name);
    let first = S::recovered(destination)?;
    if is_it(&first) {
        return Some(first);
    }
    let mut candidates = S::candidates(first.borrow());
    while candidates.attempts() < RESCUE_NAME_ATTEMPTS {
        let next = candidates.next_name()?;
        if is_it(&next) {
            return Some(next);
        }
    }
    None
}
