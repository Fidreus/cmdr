//! What a session is told ([`Event`]), what it asks for ([`Effect`]), and what a person sees of it
//! ([`Status`]). Plain data: the host runs every effect and answers with an event.

use std::time::Duration;

use cmdr_fs::volume::VolumeId;
use cmdr_fs::volume::host::same_place::PlaceLook;
use serde::{Deserialize, Serialize};

use crate::ids::{ContentHash, LogEntryId, Millis, Ticket};

/// The person's settings, as they are at the moment of a step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Settings {
    /// Upload each save by itself. A file's own choice ([`Action::SetAutoUpload`]) goes first.
    pub auto_upload: bool,
    /// How long the working copy must lie still before a save is read. Saves that keep coming are read
    /// every ten seconds all the same.
    pub quiet_period: Duration,
    /// The biggest original kept for undo, in bytes. 0 keeps none.
    pub keep_originals_up_to: u64,
}

/// A file on a server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteFile {
    /// The volume it's on.
    #[serde(with = "cmdr_fs::volume::stored_volume_id")]
    pub volume: VolumeId,
    /// Its path there, as the app spells paths.
    pub path: String,
}

/// What it takes to start a session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewSession {
    /// The file to edit.
    pub file: RemoteFile,
    /// Its name on the server, which the working copy's comes from.
    pub server_name: String,
    /// The operation log entry this session will write to, minted now.
    pub log_entry: LogEntryId,
    /// Show it in the list right away (F4), or only from its first save (Enter, "Open with").
    pub listed: bool,
}

/// Something that happened. Every effect that carries a [`Ticket`] is answered by exactly one event
/// with the same ticket (progress aside), and an answer nobody waits for any more changes nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event<L> {
    /// How [`Effect::Download`] ended.
    Opened(OpenAnswer<L>),
    /// The watcher saw the working copy, or its folder, change. Says nothing about content.
    CopyTouched,
    /// The host's now-and-then timer, at the latest when [`Session::goes_stale_at`](crate::Session::goes_stale_at)
    /// says. Ends a dormant session that went stale.
    TimeWentBy,
    /// Read the working copy now, for a save no watcher reported. After its answer, [`Session::has_unsent`]
    /// is true to the disk.
    ///
    /// [`Session::has_unsent`]: crate::Session::has_unsent
    LookNow,
    /// Everything Cmdr keeps is about to go: end, if nothing is unsent and nothing is going on. Uploads
    /// nothing, and an edit found on the way stays.
    EndIfSaved,
    /// An [`Effect::ArmTimer`] ran out.
    QuietPeriodOver {
        /// The timer's ticket.
        timer: Ticket,
    },
    /// How an [`Effect::ReadCopy`] ended.
    CopyRead {
        /// The read's ticket.
        read: Ticket,
        /// What it found.
        answer: ReadAnswer,
    },
    /// An upload moved.
    UploadProgressed {
        /// The upload's ticket.
        upload: Ticket,
        /// Bytes sent.
        done: u64,
        /// Bytes in all.
        total: u64,
    },
    /// How an [`Effect::StartUpload`] ended, asked to cancel or not.
    UploadEnded {
        /// The upload's ticket.
        upload: Ticket,
        /// How it ended.
        answer: UploadAnswer<L>,
    },
    /// What an [`Effect::CheckServer`] found.
    ServerChecked {
        /// The check's ticket.
        check: Ticket,
        /// What the server holds.
        answer: ServerCheck<L>,
    },
    /// How an [`Effect::ReloadCopy`] ended.
    CopyReloaded {
        /// The reload's ticket.
        reload: Ticket,
        /// How it ended.
        answer: ReloadAnswer<L>,
    },
    /// How an [`Effect::EndSession`] ended.
    EndAnswered {
        /// The ending's ticket.
        end: Ticket,
        /// How it ended.
        answer: EndAnswer,
    },
    /// The server [`Effect::AwaitServer`] waits for can be reached.
    ServerBack,
    /// Who answered while [`Effect::AwaitServer`] waits, when it isn't the session's server: something at its
    /// address that can't be told to be the same place, as it looks now. `None` once nobody answers, or it
    /// won't say what it is.
    AnotherPlace(Option<PlaceLook>),
    /// The kept original turned out to be missing. Normal: the OS empties its temp folder.
    OriginalGone,
    /// The person opened the server file again, any way there is. Always ends in an
    /// [`Effect::OpenInApp`], after a refresh of the working copy where nothing stands against it.
    Reopened {
        /// Show it in the list right away (F4).
        listed: bool,
        /// The working copy's size now.
        bytes: u64,
        /// The server file now, by one fresh look, and its size. `None` when it couldn't be asked.
        server: Option<(L, u64)>,
        /// An operation log entry minted for this opening, for when it starts afresh.
        log_entry: LogEntryId,
    },
    /// The original went back on the server outside this session, from the operation log. The working copy
    /// follows, unless it holds an unsent edit, which then waits for the person.
    UndoneElsewhere {
        /// The server file now.
        look: L,
        /// What it holds, read under that look. Anything but the original changes nothing: somebody saved
        /// over it since, and the next upload meets that as the change it is.
        holds: ContentHash,
        /// The entry later saves belong to: the old one was rolled back and stays so.
        next_entry: LogEntryId,
    },
    /// Put the original back over exactly this version, which the person was shown.
    PutBackOver(L),
    /// What to know the place the file is on by, from now on: the server just told, and it's the same
    /// place as before. ❗ Told before what it goes with ([`Event::Opened`], a landed upload).
    PlaceSeen(PlaceLook),
    /// The settings changed.
    SettingsChanged,
    /// The person did something.
    Acted(Action),
    /// Cmdr is quitting, and this is what the person chose, or the quit gate did.
    Quitting(QuitAnswer),
}

/// How opening ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenAnswer<L> {
    /// The working copy is in place.
    Ready {
        /// The server file, as the download read it.
        look: L,
        /// What it holds.
        hash: ContentHash,
        /// Its size.
        bytes: u64,
    },
    /// No working copy. The host says why.
    NotOpened,
}

/// What reading the working copy found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadAnswer {
    /// It holds this. With `keep`, a snapshot of exactly these bytes exists under the read's ticket.
    Holds {
        /// The hash, of the snapshot itself when there is one.
        hash: ContentHash,
        /// The size.
        bytes: u64,
    },
    /// It couldn't be read or snapshotted, and no snapshot was left.
    Trouble(CopyTrouble),
}

/// Why the working copy couldn't be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CopyTrouble {
    /// There's nothing at its path.
    Missing,
    /// It's there and can't be read.
    Unreadable,
    /// This computer's disk has no room for a snapshot.
    NoLocalRoom,
}

/// How an upload ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UploadAnswer<L> {
    /// The server has it, even if we'd asked to cancel.
    Landed {
        /// The server file now.
        look: L,
        /// Its owner or group ended up different.
        owner_changed: bool,
        /// Who may open it, or its tags, may not be what they were, and nobody can tell.
        attributes_unsure: bool,
        /// The entry later saves belong to, when the one this upload named was rolled back meanwhile.
        next_entry: Option<LogEntryId>,
    },
    /// It landed as a new file in the old one's folder ([`UploadTarget::NewFile`]).
    LandedBeside {
        /// The new file, which the session edits from now on.
        file: RemoteFile,
        /// The new file's own operation log entry.
        log_entry: LogEntryId,
        /// The new file now.
        look: L,
        /// Its owner or group isn't the old file's.
        owner_changed: bool,
        /// Other people than the old file's may be able to open it, and nobody can tell.
        attributes_unsure: bool,
    },
    /// The server file isn't the one the guard names. Nothing was written.
    OriginalChanged {
        /// What's there now.
        server: L,
    },
    /// It was canceled, and the server file is certainly untouched.
    Canceled,
    /// The connection went. The upload may have landed or not.
    ServerAway,
    /// The server, or this disk, won't take it. Nothing was written.
    Refused(Refusal),
    /// The snapshot or the original it was to send is missing. Nothing was written.
    SourceGone,
}

/// Why something can't go on until the person does something. The edit is safe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// The server won't let us write there.
    NoPermission,
    /// The server has no room.
    NoRoom,
    /// The file is gone from the server.
    Gone,
    /// The file is in a zip, and the zip isn't there any more.
    ZipGone,
    /// The file is in a zip that can't take the save without harm to something else in it.
    ZipCantChange,
    /// This computer has no room to put a server's zip together.
    NoLocalRoom,
    /// More or fewer people could open the new file than the old one. It can still go beside it
    /// ([`Action::SaveAsNewFile`]).
    AccessWouldChange,
    /// The server said no for a reason of its own.
    Other,
    /// The working copy couldn't be read.
    Copy(CopyTrouble),
    /// The Trash didn't take the working copy, so nothing was discarded.
    Trash,
}

/// What the server holds, for telling our own bytes from someone else's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServerCheck<L> {
    /// It holds this.
    Holds {
        /// The file, as this read saw it.
        look: L,
        /// Its content's hash.
        hash: ContentHash,
    },
    /// The connection went.
    ServerAway,
    /// It couldn't be read.
    Unreadable,
}

/// How replacing the working copy ended. On every answer but the two `From…`, no version took its place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReloadAnswer<L> {
    /// The copy is the server's version now, and what it held is in the Trash.
    FromServer {
        /// The server file, as the download read it.
        look: L,
        /// What it holds.
        hash: ContentHash,
    },
    /// The copy is the original now, and what it held is in the Trash.
    FromOriginal {
        /// What it holds.
        hash: ContentHash,
    },
    /// The working copy holds something else than [`Effect::ReloadCopy`] named: a save nobody was asked
    /// about, so it stays.
    CopyDiffers {
        /// What it holds.
        hash: ContentHash,
    },
    /// Not replaced.
    NotReplaced(Refusal),
}

/// How ending a session ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndAnswer {
    /// Its folder is gone, or whatever is left in it is no edit.
    Ended,
    /// The working copy holds something else than what may go, so nothing was removed.
    CopyDiffers {
        /// What it holds.
        hash: ContentHash,
    },
    /// Nothing was removed: the Trash said no, or the copy couldn't be read.
    NotEnded(Refusal),
}

/// What the person can do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Send the working copy now.
    UploadNow,
    /// Upload this file's saves by themselves, or not, whatever the setting says.
    SetAutoUpload(bool),
    /// Answer a conflict.
    ResolveConflict {
        /// The conflict the person was shown ([`Status::Conflict`]). An answer to an older one does nothing.
        conflict: Ticket,
        /// Their choice.
        answer: ConflictAnswer,
    },
    /// What answers at the server's address is the person's server all the same: the numbers it was known by
    /// can all change while people work there. ❗ The only thing that ever makes another place the session's.
    AcceptPlace {
        /// What the person was shown ([`Status::Unrecognized`]). A yes to an earlier one does nothing.
        place: Ticket,
    },
    /// Upload the edit as a new file, and edit that one from now on. Only for a file that's gone from the
    /// server ([`Refusal::Gone`]), or that a save would open to other people than now
    /// ([`Refusal::AccessWouldChange`]); beside it, [`Self::UploadNow`] looks again.
    SaveAsNewFile,
    /// Put the version first opened back on the server and in the working copy.
    PutBackOriginal,
    /// Stop editing.
    Stop(StopHow),
}

/// What to do with a server file that isn't the one we last read or wrote.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConflictAnswer {
    /// Upload the edit as a new file beside it, and edit that one from now on.
    SaveMineAsCopy,
    /// Overwrite the version the person was shown.
    ReplaceServers,
    /// Take the server's version. The edit goes to the Trash.
    UseServers,
    /// Leave the original where it is. Only for [`ConflictAbout::PutBack`]: an edit's conflict stays
    /// until it's answered.
    DropPutBack,
}

/// What a stop does with an edit the server doesn't have.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopHow {
    /// Upload it, then stop. In a conflict, or if the upload is refused, the session stays.
    UploadFirst,
    /// Move it to the Trash.
    TrashEdit,
}

/// The answer to the quit question.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuitAnswer {
    /// Send everything unsent, and quit once no session [`is_busy`](crate::Session::is_busy).
    UploadAndQuit,
    /// Quit now. The edits stay on disk, and the next launch says so.
    KeepForLater,
}

/// Something the host does. A step's effects run in order, and one session's never overlap where a
/// later one reads what an earlier one writes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect<L> {
    /// Write the record ([`SessionStore::save`](crate::SessionStore::save)) before anything after it runs.
    SaveRecord,
    /// Fetch the server file into the working copy ([`Event::Opened`]).
    Download,
    /// Remove the folder of a session whose working copy nobody has seen.
    DiscardFolder,
    /// Keep the working copy as this entry's original. If it can't be kept: [`Event::OriginalGone`].
    KeepOriginal {
        /// Its key.
        log_entry: LogEntryId,
        /// What it has to hold. A copy somebody saved in meanwhile is no original.
        holds: ContentHash,
    },
    /// Keep an original under another entry's key, as if it had been that one's all along.
    MoveOriginal {
        /// Its key so far.
        from: LogEntryId,
        /// Its key from now on.
        to: LogEntryId,
    },
    /// The session ended or went dormant: start the original's last hours.
    ReleaseOriginal {
        /// Its key.
        log_entry: LogEntryId,
    },
    /// Nothing was ever uploaded, so there's nothing to undo: remove the original.
    ClearOriginal {
        /// Its key.
        log_entry: LogEntryId,
    },
    /// Open the working copy in the app the person's rules pick.
    OpenInApp,
    /// Send [`Event::QuietPeriodOver`] after this long. A newer timer replaces it.
    ArmTimer {
        /// The timer's ticket.
        timer: Ticket,
        /// How long.
        after: Duration,
    },
    /// Read the working copy ([`Event::CopyRead`]).
    ReadCopy {
        /// The read's ticket.
        read: Ticket,
        /// Snapshot it under this ticket first, and hash the snapshot.
        keep: bool,
    },
    /// Remove a snapshot, if it's there.
    DropSnapshot {
        /// The ticket of the read that made it.
        snapshot: Ticket,
    },
    /// Upload ([`Event::UploadEnded`]). The session has at most one upload going.
    StartUpload {
        /// The upload's ticket.
        upload: Ticket,
        /// What to send.
        source: UploadSource,
        /// Where to.
        target: UploadTarget<L>,
    },
    /// Cancel an upload. It still answers, and may still say it landed.
    CancelUpload {
        /// The upload's ticket.
        upload: Ticket,
    },
    /// Send [`Event::ServerBack`] once the server can be reached, at once if it can now.
    AwaitServer,
    /// Read what the server file holds, changing nothing ([`Event::ServerChecked`]).
    CheckServer {
        /// The check's ticket.
        check: Ticket,
    },
    /// Fetch a version, move the working copy to the Trash, and put the version in its place
    /// ([`Event::CopyReloaded`]).
    ReloadCopy {
        /// The reload's ticket.
        reload: Ticket,
        /// Which version.
        from: ReloadFrom,
        /// What the copy held when the person chose this, or was opened again with nothing unsent. Anything else
        /// in it is an edit nobody was asked about: [`ReloadAnswer::CopyDiffers`].
        instead_of: ContentHash,
    },
    /// Remove the session's folder ([`Event::EndAnswered`]).
    EndSession {
        /// The ending's ticket.
        end: Ticket,
        /// What the server has. A copy that holds anything else is an edit.
        saved: ContentHash,
        /// What to do with an edit.
        how: EndHow,
    },
    /// Tell the person.
    Notify(Notice),
}

/// What an upload sends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UploadSource {
    /// The snapshot this read made.
    Snapshot(Ticket),
    /// The kept original.
    Original(LogEntryId),
}

/// Where an upload goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UploadTarget<L> {
    /// Over the session's server file, only while it still is this one.
    Over(L),
    /// To a new file in its folder, named `name (my edit).ext` or the next one that's free, never replacing
    /// anything ([`UploadAnswer::LandedBeside`]).
    NewFile,
}

/// Which version a reload takes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReloadFrom {
    /// The server's.
    Server,
    /// The kept original.
    Original(LogEntryId),
}

/// What ending does with an edit the server doesn't have.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndHow {
    /// Refuse to end ([`EndAnswer::CopyDiffers`]).
    OnlyIfSaved,
    /// Move it to the Trash.
    TrashEdit {
        /// What it held when the person said so: a save since then is another edit, and nothing ends
        /// ([`EndAnswer::CopyDiffers`]). `None` for a copy that couldn't be read then.
        edit: Option<ContentHash>,
    },
}

/// Worth a notification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Notice {
    /// Two saves in a row came before their upload could finish, so this file is manual now.
    SwitchedToManual,
    /// The server file changed under the edit.
    Conflict,
    /// A save waits, and what answers where its server was isn't known to be it ([`Status::Unrecognized`]).
    Unrecognized,
    /// The working copy is empty now, and wasn't: [`UnsentReason::Emptied`].
    Emptied,
    /// Something was refused.
    Refused(Refusal),
}

/// What a person sees of a session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status<L> {
    /// Downloading.
    Opening,
    /// Nothing changed yet.
    Clean,
    /// The copy is known to hold a save the server lacks, and it's about to go up. ❌ Not a mere touch.
    Settling,
    /// Uploading.
    Uploading {
        /// Bytes sent.
        done: u64,
        /// Bytes in all, 0 until it's known.
        total: u64,
    },
    /// The server has the newest save.
    Saved {
        /// Since when.
        at: Millis,
    },
    /// The server doesn't have the newest save, and nothing will send it by itself.
    Unsent {
        /// How many saves it's behind, as far as we saw.
        saves: u32,
        /// Why.
        reason: UnsentReason,
    },
    /// The server is away. It uploads by itself once it's back.
    Waiting,
    /// The same, but something that looks different answers at its address: another server, or one whose
    /// disks aren't up yet, or the very same after much work in its top folder. A person can say so
    /// ([`Action::AcceptPlace`]).
    Unrecognized {
        /// What an answer names.
        place: Ticket,
    },
    /// The server file isn't the one we last read or wrote.
    Conflict {
        /// What an answer names.
        conflict: Ticket,
        /// What's on the server.
        server: L,
        /// What met it.
        about: ConflictAbout,
    },
    /// It can't go on by itself. The edit is safe.
    Refused(Refusal),
    /// The working copy is being replaced.
    Reloading,
    /// Stopping.
    Ending,
    /// Over.
    Ended,
}

/// Why an edit isn't on its way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnsentReason {
    /// This file uploads by hand.
    Manual,
    /// It was there when Cmdr started.
    KeptFromLastRun,
    /// The person quit and chose to keep it, or the original is back on the server and the copy
    /// couldn't follow.
    KeptForLater,
    /// The working copy is empty, and the server's file isn't: what's left of a save when an editor empties
    /// the file and the disk is full. Or the person emptied it, so it's theirs to say: with this shown,
    /// [`Action::UploadNow`] and [`StopHow::UploadFirst`] send it.
    Emptied,
}

/// What ran into a changed server file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConflictAbout {
    /// Uploading an edit.
    Edit,
    /// Putting the original back.
    PutBack,
}

/// What became of the version first opened. Every one of these is normal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum OriginalState {
    /// Kept, as far as we know.
    Kept,
    /// Over the size limit.
    TooBig,
    /// The person keeps none.
    Off,
    /// Cleaned up, or never made; also a file "save mine as a copy" created, which had none.
    Gone,
}

impl OriginalState {
    pub(crate) fn for_a_file_of(bytes: u64, settings: &Settings) -> Self {
        match settings.keep_originals_up_to {
            0 => Self::Off,
            limit if bytes > limit => Self::TooBig,
            _ => Self::Kept,
        }
    }
}
