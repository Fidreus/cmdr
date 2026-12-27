//! What can happen to a session, and how often the random stories say it does.

use super::*;

#[derive(Debug, Clone)]
pub(super) enum Op {
    Save(Content),
    /// The same, noticed and read before anything else moves: what meets a running upload.
    SaveAndNotice(Content),
    SomeoneElseSaves(Content),
    /// The look changes, the content doesn't.
    SomeoneElseTouches,
    /// The n-th thing going on finishes, `luck` deciding between the ways it can.
    Finish {
        n: prop::sample::Index,
        luck: Luck,
    },
    SomeoneElseDeletes,
    /// A moment, with whatever timers it holds late.
    Wait(u64),
    /// Long enough for originals to go, and maybe dormant sessions.
    DaysPass(u64),
    /// The person cancels the upload in the queue window.
    CancelInTheQueue,
    NetworkDown,
    NetworkUp,
    /// This place answers at the server's address from now on.
    SomethingElseAnswers(u64),
    /// The person says that what's there is their server.
    ItsMyServer,
    UploadNow,
    SaveAsNewFile,
    SetAuto(bool),
    Resolve(ConflictAnswer),
    PutBack,
    /// The same, over the version there is right now, which the person was shown.
    PutBackOver,
    /// The operation log's "Roll back", while the file is still what the session left.
    RollBackFromTheLog,
    /// The person opens the file again.
    Reopen {
        listed: bool,
    },
    Stop(StopHow),
    Quit(QuitAnswer),
    OriginalGone,
    LookNow,
    /// "Delete all Cmdr data".
    EndIfSaved,
    /// An answer to something long over.
    LateAnswer(prop::sample::Index),
    /// The app dies once the next step has run this many effects; the copy may be saved while it's gone.
    Crash {
        after_effects: usize,
        lands: bool,
        saved_meanwhile: Option<Content>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Luck {
    Good,
    /// Refused by the server or the Trash.
    Refused,
    /// A canceled or cut-off upload that landed all the same.
    LandsAnyway,
}

pub(super) fn ops() -> impl Strategy<Value = Vec<Op>> {
    let luck = prop_oneof![6 => Just(Luck::Good), 1 => Just(Luck::Refused), 3 => Just(Luck::LandsAnyway)];
    let op = prop_oneof![
        5 => (0u8..5).prop_map(Op::Save),
        6 => (0u8..5).prop_map(Op::SaveAndNotice),
        2 => (0u8..8).prop_map(Op::SomeoneElseSaves),
        1 => Just(Op::SomeoneElseTouches),
        1 => Just(Op::SomeoneElseDeletes),
        5 => (100u64..4_000).prop_map(Op::Wait),
        2 => (1u64..4).prop_map(Op::DaysPass),
        2 => Just(Op::SaveAsNewFile),
        24 => (any::<prop::sample::Index>(), luck).prop_map(|(n, luck)| Op::Finish { n, luck }),
        2 => Just(Op::NetworkDown),
        3 => Just(Op::NetworkUp),
        3 => (1u64..4).prop_map(Op::SomethingElseAnswers),
        2 => Just(Op::ItsMyServer),
        2 => Just(Op::UploadNow),
        2 => any::<bool>().prop_map(Op::SetAuto),
        4 => prop_oneof![
            Just(ConflictAnswer::SaveMineAsCopy),
            Just(ConflictAnswer::ReplaceServers),
            Just(ConflictAnswer::UseServers),
            Just(ConflictAnswer::DropPutBack),
        ].prop_map(Op::Resolve),
        1 => Just(Op::PutBack),
        1 => Just(Op::PutBackOver),
        2 => Just(Op::RollBackFromTheLog),
        3 => any::<bool>().prop_map(|listed| Op::Reopen { listed }),
        1 => prop_oneof![Just(StopHow::UploadFirst), Just(StopHow::TrashEdit)].prop_map(Op::Stop),
        1 => prop_oneof![Just(QuitAnswer::UploadAndQuit), Just(QuitAnswer::KeepForLater)].prop_map(Op::Quit),
        1 => Just(Op::OriginalGone),
        2 => any::<prop::sample::Index>().prop_map(Op::LateAnswer),
        1 => Just(Op::CancelInTheQueue),
        1 => Just(Op::LookNow),
        1 => Just(Op::EndIfSaved),
        2 => (0usize..5, any::<bool>(), prop::option::of(0u8..5)).prop_map(|(after_effects, lands, saved_meanwhile)| {
            Op::Crash { after_effects, lands, saved_meanwhile }
        }),
    ];
    prop::collection::vec(op, 1..80)
}
