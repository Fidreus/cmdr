//! What a transfer refuses: the sensitive gate's answers, the held destination, and the engine's.
//! One enum every transfer-family tool shares (copy, move, and the tools after them), so a token
//! means one thing across them. Apart from `transfer.rs` so the gate's functions
//! (`gate.rs`) can name it without a cycle.

use cmdr_operations::WriteOperationError;
use serde::Serialize;

use super::place::Side;
use super::tag::SourceGroup;
use crate::ctx::Caution;
use crate::host::WriteTargetRefusal;
use crate::tool::WireRefusal;

/// Why a source can't be read for the plan.
#[derive(Serialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) enum SourceState {
    /// Nothing is at the path.
    Gone,
    /// Something may be there, but it didn't answer.
    Unreadable,
}

/// What a transfer refuses, as tokens a model branches on.
#[derive(Serialize, Debug)]
#[serde(tag = "refusal", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub(crate) enum TransferRefusal {
    /// The sources are on more than one volume. One call is one operation and one undo, so send a
    /// call per volume.
    SourcesSpanVolumes { groups: Vec<SourceGroup> },
    /// An item the write would act on is credentials, a browser's profile, a message store, or
    /// Cmdr's own data, or a link leads there. `side` says which end; `kind` says which kind.
    Protected {
        side: Side,
        path: String,
        kind: WriteTargetRefusal,
    },
    /// Nothing proves where an item is (a hung mount, a path with no native spelling), so it
    /// fails closed.
    SourceUnchecked { path: String },
    /// The place takes no new entry from an agent: credentials, Cmdr's own data, or an autostart
    /// place, where an entry runs later. `kind` names which.
    WriteProtected { path: String, kind: WriteTargetRefusal },
    /// Nothing proves where the place is (a hung mount, no native spelling), so the write fails
    /// closed.
    WriteTargetUnchecked { path: String },
    /// The destination isn't the place it was when the write was planned: a link was swapped in,
    /// or the folder was replaced. Nothing was written.
    DestinationChanged { path: String },
    /// A source couldn't be read when the write was planned.
    SourceUnavailable { path: String, state: SourceState },
    /// An item that would move holds Cmdr's own data under it (the operation history among it).
    /// No one's yes changes it.
    HoldsCmdrData { path: String },
    /// Nothing at `path` can go to the Trash: a network share, a phone, a server, or an archive has
    /// none, and Cmdr never deletes for good. Nothing happened.
    NoTrashHere { path: String },
    /// The write needs a person's yes, and nobody was asked (direct mode): protected ground rides
    /// along, or a folder merges into it. `cautions` says which.
    NeedsPerson { cautions: Vec<Caution> },
    /// A person was supposed to be asked and wasn't shown this: the ask found nothing to ask about
    /// (an end it couldn't place), and by the start every end places. Nothing was written; ask again.
    ChangedWhileAsking,
    /// The engine refused to start it. `error` is the engine's typed reason.
    EngineRefused { error: Box<WriteOperationError> },
}

impl WireRefusal for TransferRefusal {
    fn message(&self) -> String {
        match self {
            Self::SourcesSpanVolumes { groups } => format!(
                "These paths are on {} volumes. One call moves items on one volume: send a call per group in groups.",
                groups.len()
            ),
            Self::Protected { side: Side::Source, .. } => "Cmdr keeps agents from copying, moving, compressing, or renaming credentials, Cmdr's own data, and the like: that would be reading them by another name. Nothing happened; `kind` says which. Tell the user.".into(),
            Self::Protected { side: Side::Destination, .. } => "That place is protected, so nothing happened. `kind` says which. Tell the user.".into(),
            Self::SourceUnchecked { path } => format!("Cmdr couldn't prove where {path} is, so it refused to touch it. Check that the volume answers, then retry."),
            Self::WriteProtected { .. } => "Cmdr keeps agents from putting things there: credentials, Cmdr's own data, and places a program starts from by itself are the user's to change. Nothing happened; `kind` says which. Tell the user.".into(),
            Self::WriteTargetUnchecked { path } => format!("Cmdr couldn't prove where {path} is, so it refused to write there. Check that the volume answers, then retry."),
            Self::DestinationChanged { path } => format!("{path} isn't the place it was when this was planned (a link was swapped in, or the folder was replaced), so nothing was written. Look again, and ask again if it still makes sense."),
            Self::SourceUnavailable { path, state: SourceState::Gone } => format!("{path} isn't there. Nothing happened."),
            Self::SourceUnavailable { path, state: SourceState::Unreadable } => format!("{path} didn't answer, so nothing happened."),
            Self::HoldsCmdrData { .. } => "That would move or remove Cmdr's own data (the operation history among it), which no agent does, whoever agrees. Nothing happened.".into(),
            Self::NoTrashHere { path } => format!("{path} is on a place with no Trash (a network share, a phone, a server, or inside an archive), and Cmdr never deletes for good, so nothing happened. Tell the user, who can delete it themselves."),
            Self::NeedsPerson { .. } => "This takes protected ground along or merges into it, so it needs the person's yes, and nobody was asked. Nothing happened. Ask the user to run it from Cmdr.".into(),
            Self::ChangedWhileAsking => "This changed since the question that should have come first (a volume came online), and nobody agreed to what it is now, so nothing happened. Try again.".into(),
            Self::EngineRefused { .. } => "Cmdr's engine refused to start it, so nothing happened. `error` says why.".into(),
        }
    }

    fn every_variant() -> Vec<Self> {
        vec![
            Self::SourcesSpanVolumes { groups: Vec::new() },
            Self::Protected {
                side: Side::Source,
                path: String::new(),
                kind: WriteTargetRefusal::Credentials,
            },
            Self::Protected {
                side: Side::Destination,
                path: String::new(),
                kind: WriteTargetRefusal::Credentials,
            },
            Self::SourceUnchecked { path: String::new() },
            Self::WriteProtected {
                path: String::new(),
                kind: WriteTargetRefusal::Autostart,
            },
            Self::WriteTargetUnchecked { path: String::new() },
            Self::DestinationChanged { path: String::new() },
            Self::SourceUnavailable {
                path: String::new(),
                state: SourceState::Gone,
            },
            Self::SourceUnavailable {
                path: String::new(),
                state: SourceState::Unreadable,
            },
            Self::HoldsCmdrData { path: String::new() },
            Self::NoTrashHere { path: String::new() },
            Self::NeedsPerson {
                cautions: vec![
                    Caution::HoldsProtected {
                        kinds: vec![WriteTargetRefusal::BrowserData],
                        path: String::new(),
                        inside: None,
                        more: 0,
                    },
                    Caution::LandsInProtected {
                        kinds: vec![WriteTargetRefusal::Autostart],
                        path: String::new(),
                        inside: None,
                        more: 0,
                    },
                ],
            },
            Self::ChangedWhileAsking,
            Self::EngineRefused {
                error: Box::new(WriteOperationError::SourceNotFound { path: String::new() }),
            },
        ]
    }
}
