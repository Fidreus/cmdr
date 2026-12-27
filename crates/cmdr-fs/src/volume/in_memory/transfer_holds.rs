//! The in-memory volume's stand-in for a backend that keeps something warm
//! for a transfer reading from it (`Volume::hold_for_transfer`).

use super::InMemoryVolume;
use crate::app_path::PathArithmetic as _;
use crate::ignore_poison::{IgnorePoison, RwLockIgnorePoison};
use crate::volume::TransferHold;
use crate::volume::host::same_place::{OneConnection, PlaceLook, PlaceNow, SamePlace};
use std::sync::Arc;
use std::sync::atomic::Ordering;

/// What the double's place is told by.
pub(super) enum PlaceTold {
    /// A number ([`InMemoryVolume::is_the_place`]).
    ByNumber(PlaceLook),
    /// Its top folder, as a share is ([`InMemoryVolume::is_a_share_told_by`]).
    ByTopFolder {
        own: u64,
        judge: Arc<dyn SamePlace>,
        over: OneConnection,
    },
}

impl InMemoryVolume {
    /// Makes [`Volume::hold_for_transfer`](crate::volume::Volume::hold_for_transfer) answer a hold that counts while it
    /// lives ([`Self::live_transfer_holds`]), standing in for a backend that
    /// keeps something warm for a transfer reading from it.
    pub fn counting_transfer_holds(mut self) -> Self {
        self.transfer_holds = Some(Arc::default());
        self
    }

    /// How many holds [`Volume::hold_for_transfer`](crate::volume::Volume::hold_for_transfer) handed out are alive.
    pub fn live_transfer_holds(&self) -> usize {
        self.transfer_holds
            .as_ref()
            .map_or(0, |live| live.load(Ordering::SeqCst))
    }

    /// How many holds [`Volume::hold_same_place`](crate::volume::Volume::hold_same_place) handed out are alive.
    pub fn live_same_place_holds(&self) -> usize {
        self.same_place_holds.load(Ordering::SeqCst)
    }

    /// Makes this the place whose top folder has the number `own`, standing in for a share another
    /// server answers for. Until then it doesn't tell ([`Volume::place_now`](crate::volume::Volume::place_now)).
    pub fn is_the_place(&self, own: u64) {
        *self.place.lock_ignore_poison() = Some(PlaceTold::ByNumber(PlaceLook {
            own: Some(own),
            ..PlaceLook::default()
        }));
    }

    /// Makes this a share as `cmdr-smb` tells one: by the number behind each name in its top folder, over
    /// one connection or else by `judge`'s word. A staged save gives its file a new number.
    pub fn is_a_share_told_by(&self, own: u64, judge: Arc<dyn SamePlace>) {
        let over = OneConnection::new();
        *self.place.lock_ignore_poison() = Some(PlaceTold::ByTopFolder { own, judge, over });
    }

    /// The share's connection ends, and the next look makes another.
    pub fn hangs_up(&self) {
        if let Some(PlaceTold::ByTopFolder { over, .. }) = &mut *self.place.lock_ignore_poison() {
            *over = OneConnection::new();
        }
    }

    fn top_folder(&self, own: u64, over: &OneConnection) -> PlaceLook {
        let entries = self.entries.read_ignore_poison();
        let named = entries.iter().filter_map(|(path, entry)| {
            let is_in_top = path.parent() == Some(&*self.root);
            is_in_top.then(|| Some((path.file_name()?.wire().into_owned(), entry.node)))?
        });
        PlaceLook {
            own: Some(own),
            entries: named.collect(),
            over: Some(over.clone()),
            ..PlaceLook::default()
        }
    }

    /// What [`Volume::place_now`](crate::volume::Volume::place_now) answers.
    pub(super) fn place_told(&self, was: Option<&PlaceLook>) -> PlaceNow {
        let (now, is_same) = match &*self.place.lock_ignore_poison() {
            None => return PlaceNow::NotTold,
            Some(PlaceTold::ByNumber(now)) => (now.clone(), was.is_none_or(|was| was.own == now.own)),
            Some(PlaceTold::ByTopFolder { own, judge, over }) => {
                let now = self.top_folder(*own, over);
                let is_same = was.is_none_or(|was| was.over == now.over || judge.is_the_same(was, &now));
                (now, is_same)
            }
        };
        match is_same {
            true => PlaceNow::Same(now),
            false => PlaceNow::Another(Some(now)),
        }
    }

    /// What [`Volume::hold_for_transfer`](crate::volume::Volume::hold_for_transfer) answers: a counted hold when counting.
    pub(super) fn transfer_hold(&self) -> Option<TransferHold> {
        self.transfer_holds.as_ref().map(TransferHold::counted)
    }
}
