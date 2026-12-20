//! The `About` seam: one item's card, gathered whole and handed over once.
//!
//! The card is the app's ("Tell me about this"): its plan, jobs, budgets, and gates. The host
//! gathers it through the one path the window's card takes and answers what the model may read,
//! already past the sensitive gate. The crate words it and fits it to a result.

use std::future::Future;
use std::pin::Pin;

use cmdr_about::fact::FactKind;
use cmdr_about::model::ModelCard;
use tokio_util::sync::CancellationToken;

use crate::place::{Location, LocationInput, LocationMissResult};

/// What a lookup found: the item's place, the model's projection of its card, and which rows
/// the card has and which hadn't answered.
#[derive(Debug)]
pub struct AboutLookup {
    /// Where the resolver placed the item (tilde expanded, rebased).
    pub location: Location,
    /// What may leave the machine about the item, past the sensitive gate.
    pub card: ModelCard,
    /// Every row the card has, in display order.
    pub rows: Vec<FactKind>,
    /// Rows that hadn't answered when the lookup stopped waiting.
    pub still_out: Vec<FactKind>,
    /// Cmdr started the turn itself, so the rows that read the item's volume weren't asked.
    pub refused_in_background: bool,
}

/// The host's card lookup.
pub trait About: Send + Sync {
    /// Looks up the item at `place` until its card settles, the host's deadline passes, or
    /// `cancel` trips. `user_started` says a person started the turn: Cmdr's own turn
    /// (`false`) asks no network or device volume, since a background read can wake a sleeping
    /// NAS nobody asked about. A place that can't be described answers the location contract's
    /// miss.
    fn look_up<'a>(
        &'a self,
        place: LocationInput,
        user_started: bool,
        cancel: &'a CancellationToken,
    ) -> Pin<Box<dyn Future<Output = Result<AboutLookup, Box<LocationMissResult>>> + Send + 'a>>;
}
