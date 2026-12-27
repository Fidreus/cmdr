//! The books: every session of this run as everyone but its actor sees it, and what an actor can be told.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::time::Instant;

use cmdr_fs::app_path::AppPathBuf;
use cmdr_fs::volume::VolumeId;
use cmdr_fs::volume::host::same_place::PlaceLook;
use cmdr_operations::OriginalLook;
use cmdr_remote_edit::{ContentHash, Effect, Event, LogEntryId, RemoteFile, Session, SessionId, Status, Ticket};
use futures_util::future::BoxFuture;
use tokio::sync::mpsc;

use super::server::{NotRead, ServerNow, ServerRead, is_one_place};
use super::wire::RemoteEditOpenOutcome;

/// Hands the working copy to an app, and says how that went.
pub(crate) type Launch = Box<dyn FnOnce(PathBuf) -> BoxFuture<'static, RemoteEditOpenOutcome> + Send>;

/// One press of F4, Enter, or an "Open with" pick on a server's file.
pub(crate) struct OpenRequest {
    pub(crate) volume_id: VolumeId,
    pub(crate) path: AppPathBuf,
    /// Show it in the list right away (F4), or from its first save.
    pub(crate) listed: bool,
    pub(crate) launch: Launch,
}

/// A session as everyone but its actor sees it.
pub(crate) struct Live {
    pub(crate) id: SessionId,
    pub(super) tx: mpsc::UnboundedSender<Msg>,
    pub(crate) session: Session<OriginalLook>,
    /// How far its download has got.
    pub(crate) opened: (u64, Option<u64>),
    /// The write engine is waiting for the server in the middle of an upload.
    pub(crate) is_server_away: bool,
    /// Questions to everyone (`Host::ask`) its actor hasn't taken in yet.
    pub(crate) unheard: u32,
}

impl Live {
    /// Whether the server may lack its newest save, as far as anyone can say: one that was asked and hasn't
    /// answered yet (`Host::check_copies`) may be reading a save. While a file opens, no app has a copy to save.
    pub(super) fn may_lack_a_save(&self) -> bool {
        self.session.has_unsent() || (self.unheard > 0 && self.session.status() != Status::Opening)
    }
}

/// A session that ended in this run, whose original may still go back.
#[derive(Debug, Clone)]
pub(crate) struct Finished {
    pub(crate) volume: VolumeId,
    /// Where the file is ([`Session::place`]).
    pub(crate) place: Option<PlaceLook>,
    pub(crate) log_entry: LogEntryId,
}

/// An earlier run's leftover.
pub(crate) struct Orphan {
    pub(crate) id: SessionId,
    pub(crate) files: Vec<PathBuf>,
}

#[derive(Default)]
pub(crate) struct Sessions {
    /// By the order they came in.
    pub(crate) live: BTreeMap<u64, Live>,
    pub(crate) finished: HashMap<SessionId, Finished>,
    pub(crate) orphans: Vec<Orphan>,
}

impl Sessions {
    pub(crate) fn find(&self, id: &str) -> Option<&Live> {
        self.live.values().find(|live| live.id.as_str() == id)
    }

    /// The place the file of a log entry is on, from the session that writes it or did in this run.
    pub(super) fn place_of_entry(&self, entry: &str) -> Option<PlaceLook> {
        let live = self
            .live
            .values()
            .map(|live| (live.session.log_entry(), live.session.place()));
        let over = self
            .finished
            .values()
            .map(|over| (Some(&over.log_entry), over.place.as_ref()));
        let its = |(of, _): &(Option<&LogEntryId>, _)| of.is_some_and(|of| of.as_str() == entry);
        live.chain(over).find(its).and_then(|(_, place)| place.cloned())
    }

    pub(super) fn editing(&self, file: &RemoteFile) -> Option<&Live> {
        self.live.values().find(|live| live.session.file() == Some(file))
    }
}

/// What a volume's place is known by, from right behind a landing there. Every staged save gives its file a
/// new number, and those numbers are what the place is told by.
#[derive(Debug, Clone)]
pub(crate) struct PlaceMoved {
    /// What the place was known by before, where somebody knew.
    pub(crate) was: Option<PlaceLook>,
    pub(crate) now: PlaceLook,
    pub(crate) seen_at: Instant,
}

impl PlaceMoved {
    /// Whether this is about the place somebody knows as `known`. ❗ Two sessions on one volume can know two
    /// places, when another server answered under its id for a while: ❌ never tell one of the other's.
    pub(crate) fn is_of(&self, known: &PlaceLook) -> bool {
        let was = self.was.as_ref();
        was.is_some_and(|was| is_one_place(known, was)) || is_one_place(known, &self.now)
    }
}

/// What an actor is told.
pub(crate) enum Msg {
    /// The first message of a new session: what opens it.
    New(Vec<Effect<OriginalLook>>),
    /// The first message of one the last run left.
    Found(Vec<Effect<OriginalLook>>),
    Event(Event<OriginalLook>),
    /// Something happened to the working copy, or beside it.
    Touched,
    /// This session's own upload landed, and what it left the place known by. Told before the upload's end.
    LandedIn(PlaceLook, Instant),
    /// Somebody else's did, on the same volume.
    PlaceMoved(PlaceMoved),
    /// The person opened the file again.
    Open(OpenRequest),
    /// What the server said for that.
    Looked {
        listed: bool,
        server: Option<ServerNow>,
    },
    /// The download is over.
    Downloaded(Result<ServerRead, NotRead>),
    /// The server's version for a reload is here, or isn't.
    Fetched {
        reload: Ticket,
        /// What the copy may hold by now, and nothing else.
        instead_of: ContentHash,
        read: Result<ServerRead, NotRead>,
    },
    /// The write engine put the original back from the operation log.
    WentBack(OriginalLook),
    /// For everyone, and answered once it's taken in (`Host::ask`).
    Asked(Event<OriginalLook>, Sender<()>),
    /// The same, for a look at the copy where nothing proves that it's the one last read (`Host::check_copies`).
    CheckCopy(Sender<()>),
    Close,
}
