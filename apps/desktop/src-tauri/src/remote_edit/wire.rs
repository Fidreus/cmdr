//! What crosses IPC about editing servers' files (#2577): the list's snapshot, the events, and the
//! commands' answers. Types only; `snapshot.rs` fills them in from the sessions.

use cmdr_fs::volume::VolumeId;
use serde::{Deserialize, Serialize};

use crate::file_system::default_app::OpenPathError;
use crate::file_system::text_editor::{EditorOpenReport, OpenInEditorError};

/// Everything the frontend shows about editing servers' files. `remote-edits-changed` carries the whole of it,
/// and `list_remote_edits` answers it once for a window that just opened.
// DEFAULT-OK: nothing is being edited.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct RemoteEdits {
    /// The files being edited, oldest first. One opened with Enter or "Open with" is here while it
    /// downloads (`listed: false`), then leaves until its first save.
    pub sessions: Vec<RemoteEdit>,
    /// Files an earlier run left that may hold an edit, with no session to say where they belong.
    /// Each stays here until the person puts it in the Trash, across launches too.
    pub orphans: Vec<RemoteEditOrphan>,
}

/// `remote-edits-changed`: something about the files being edited moved. Upload and download
/// progress is coalesced to a few of these a second.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, tauri_specta::Event)]
pub struct RemoteEditsChanged(pub RemoteEdits);

/// What an open that didn't fail did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum OpenPathOutcome {
    /// An app got the file.
    Opened,
    /// A server's file: a working copy is on its way to this computer, and the app gets that one
    /// (`crate::remote_edit`). `remote-edit-open-ended` says how it went.
    WorkingCopyOnItsWay,
}

/// One server file being edited in the person's own app.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct RemoteEdit {
    /// What every command names it by.
    pub session_id: String,
    /// The volume the server file is on, and its path there as the panes spell it: "Show in pane".
    #[serde(with = "cmdr_fs::volume::stored_volume_id")]
    #[specta(type = String)]
    pub volume_id: VolumeId,
    pub path: String,
    /// The server file's own name.
    pub file_name: String,
    /// What the server is called in the location picker, `None` while Cmdr isn't connected to it.
    /// For a file inside a zip, the zip's own name.
    pub server_name: Option<String>,
    /// What its saves go to, which picks every sentence about it.
    pub place: RemoteEditPlace,
    /// Whether the corner item counts it. `false` only while a file opened with Enter or "Open
    /// with" downloads: show its progress and Cancel (`stop_remote_edit`), not a row.
    pub listed: bool,
    pub status: RemoteEditStatus,
    /// Whether its saves upload by themselves, the setting and the file's own choice considered.
    pub auto_upload: bool,
    /// They don't because Cmdr stopped it, after newer saves kept interrupting the uploads. Until the person
    /// chooses again.
    pub turned_manual: bool,
    /// The server may lack something the working copy holds. Stopping then has to ask what to do with it.
    pub has_unsent: bool,
    /// What became of the version first opened. `None` while it downloads.
    pub original: Option<RemoteEditOriginal>,
    /// Offer "Put back the original": one is kept, and the server holds something else.
    pub can_put_back: bool,
    /// An upload left the server file with a different owner or group.
    pub owner_changed: bool,
    /// An upload may have changed who can open the file, or dropped its tags, and nobody can tell.
    pub attributes_unsure: bool,
}

/// Where an edited file is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum RemoteEditPlace {
    /// On a server.
    Server,
    /// On a phone, a camera, or another device plugged into this computer.
    Device,
    /// Inside a zip, wherever that is: on this computer, a server, or a device.
    Zip,
}

/// What one file is up to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum RemoteEditStatus {
    /// Downloading, in bytes. `total` is `None` until the server said how much there is.
    Opening { done: u64, total: Option<u64> },
    /// Nothing changed yet.
    Clean,
    /// A save was seen, and its upload starts in a moment.
    Settling,
    /// Uploading, in bytes. `total` is 0 until it's known.
    Uploading { done: u64, total: u64 },
    /// The server has the newest save, since `at` (milliseconds since the Unix epoch).
    Saved { at: u64 },
    /// The server lacks the newest `saves` saves, and nothing sends them by itself.
    Unsent { saves: u32, reason: RemoteEditUnsentReason },
    /// The server is away. The upload goes on by itself once it's back.
    Waiting,
    /// The same, but something at the server's address answers, and it doesn't look like the server any more.
    /// It may be another one, or the same with its disks not up yet, or the same after much work in its
    /// top folder: offer "It's my server" (`accept_remote_edit_place`), naming `place`.
    Unrecognized { place: u64 },
    /// The server's file isn't the one Cmdr last read or wrote. `conflict` is what an answer names.
    Conflict {
        conflict: u64,
        server: ServerFileFacts,
        about: RemoteEditConflictAbout,
    },
    /// It can't go on by itself. The edit is safe.
    Refused { why: RemoteEditRefusal },
    /// The working copy is being replaced.
    Reloading,
    /// Stopping.
    Ending,
}

/// Why an edit isn't on its way.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum RemoteEditUnsentReason {
    /// This file uploads by hand.
    Manual,
    /// It was there when Cmdr started.
    KeptFromLastRun,
    /// The person chose to keep it for later, or the original went back on the server.
    KeptForLater,
    /// The save left the file empty, and it wasn't: a full disk does that, or the person did. `upload_now`
    /// sends it.
    Emptied,
}

/// What met a changed server file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum RemoteEditConflictAbout {
    /// Uploading an edit: answers `saveMineAsCopy`, `replaceServers`, `useServers`.
    Edit,
    /// Putting the original back: answers `replaceServers`, `useServers`, `dropPutBack`.
    PutBack,
}

/// Why something can't go on until the person does something.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum RemoteEditRefusal {
    /// The server won't let this account write there.
    NoPermission,
    /// The server has no room.
    NoRoom,
    /// The file is gone from the server: offer "save as a copy" (`save_remote_edit_as_copy`).
    Gone,
    /// A save would change who can open the file, so nothing was uploaded: offer the same.
    AccessWouldChange,
    /// The file is in a zip, and the zip isn't there any more.
    ZipGone,
    /// The file is in a zip Cmdr can't change without harm to something else in it.
    ZipCantChange,
    /// The server said no for a reason of its own.
    Other,
    /// The working copy isn't there any more.
    CopyMissing,
    /// The working copy can't be read.
    CopyUnreadable,
    /// This computer has no room for a snapshot of the save, or to put a server's zip together.
    NoLocalRoom,
    /// The Trash didn't take the edit, so nothing was discarded.
    Trash,
}

/// What became of the version first opened. All normal, never a fault.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum RemoteEditOriginal {
    /// Kept, so it can go back.
    Kept,
    /// Over the size limit in Settings.
    TooBig,
    /// The person keeps none.
    Off,
    /// Cleaned up, or there never was one.
    Gone,
}

/// A server's file, as the server describes it now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ServerFileFacts {
    /// In bytes, when the server says.
    pub size: Option<u64>,
    /// Unix seconds, when the server says.
    pub modified_at: Option<u64>,
}

/// Files an earlier run left.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct RemoteEditOrphan {
    /// What `show_remote_edit_orphan` and `trash_remote_edit_orphan` name it by.
    pub orphan_id: String,
    /// The name of the likeliest file.
    pub file_name: String,
    /// How many files may hold the edit.
    pub file_count: u32,
}

/// One edited server file the server doesn't have in full: what the quit question names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct UnsentEdit {
    pub session_id: String,
    pub file_name: String,
    /// As [`RemoteEdit::server_name`].
    pub server_name: Option<String>,
    /// As [`RemoteEdit::place`].
    pub place: RemoteEditPlace,
}

/// `remote-edit-open-ended`: how opening a server's file ended, once per open that answered
/// `workingCopyOnItsWay` (or an "Open with" pick), except one the person canceled.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type, tauri_specta::Event)]
#[serde(rename_all = "camelCase")]
pub struct RemoteEditOpenEnded {
    #[serde(with = "cmdr_fs::volume::stored_volume_id")]
    #[specta(type = String)]
    pub volume_id: VolumeId,
    pub path: String,
    pub file_name: String,
    /// As [`RemoteEdit::place`].
    pub place: RemoteEditPlace,
    pub outcome: RemoteEditOpenOutcome,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum RemoteEditOpenOutcome {
    /// F4: an editor got the working copy. The report is what `open_in_editor` answers for a file on
    /// this computer, so the same toasts apply.
    OpenedInEditor { report: EditorOpenReport },
    /// Enter, Open, or "Open with": an app got the working copy.
    Opened,
    /// No app was started, and why.
    NotOpened { why: RemoteEditNotOpened },
}

/// Why a server's file didn't open.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum RemoteEditNotOpened {
    /// It's bigger than Cmdr opens this way (`limit` bytes).
    TooLarge { size: u64, limit: u64 },
    /// This computer has no room for the copy.
    NoLocalRoom,
    /// It isn't on the server any more.
    Gone,
    /// It's a folder, or something else no app edits.
    NotAFile,
    /// It's encrypted in its zip. Cmdr can show such a file, and has no way to save it back
    /// encrypted.
    PasswordProtected,
    /// The server won't let this account read it.
    NoPermission,
    /// The server went away, or doesn't answer.
    ServerAway,
    /// Anything else that kept the copy from being made.
    Unreadable,
    /// It's a program or a script, and it was opened with others: a selection never starts those
    /// (`file_system::open_selection`).
    RunsWhenOpened,
    /// The copy is there, and the editor (F4) didn't take it.
    Editor { error: OpenInEditorError },
    /// The copy is there, and the app (Enter, Open, "Open with") didn't take it.
    App { error: OpenPathError },
}

/// `remote-edit-notice`: worth a notification, for a file the person may not be looking at.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type, tauri_specta::Event)]
#[serde(rename_all = "camelCase")]
pub struct RemoteEditNotice {
    pub session_id: String,
    pub file_name: String,
    /// As [`RemoteEdit::place`].
    pub place: RemoteEditPlace,
    pub notice: RemoteEditNoticeKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum RemoteEditNoticeKind {
    /// Two saves in a row came before their upload could finish, so this file uploads by hand now.
    SwitchedToManual,
    /// The server's file changed under the edit.
    Conflict,
    /// A save waits, and what answers where its server was may be another one
    /// ([`RemoteEditStatus::Unrecognized`]).
    Unrecognized,
    /// The save left the file empty, so it wasn't uploaded ([`RemoteEditUnsentReason::Emptied`]).
    Emptied,
    /// Something was refused.
    Refused { why: RemoteEditRefusal },
}

/// `remote-edit-list-requested`: open the list. The person came back to Cmdr after a
/// `remote-edit-notice` about this file, which still needs them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type, tauri_specta::Event)]
#[serde(rename_all = "camelCase")]
pub struct RemoteEditListRequested {
    pub session_id: String,
}

/// Why a command about one file did nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type, thiserror::Error)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum RemoteEditActionError {
    /// No such session: it ended meanwhile.
    #[error("the editing session is over")]
    SessionOver,
    /// The file manager wasn't asked, or the Trash said no. The files are where they were.
    #[error("the files stayed where they are")]
    FilesStayed,
}

/// The person's answer to a conflict.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum RemoteEditConflictAnswer {
    /// Upload the edit as `name (my edit).ext`, and go on editing that one.
    SaveMineAsCopy,
    /// Replace the version the person was shown.
    ReplaceServers,
    /// Take the server's version. The edit goes to the Trash.
    UseServers,
    /// Leave the original where it is. Only for a conflict about `putBack`.
    DropPutBack,
}

/// What stopping does with an edit the server lacks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum RemoteEditStop {
    /// Upload it, then stop. A conflict or a refused upload keeps the session.
    UploadFirst,
    /// Move it to the Trash, then stop. Also what cancels a file that's still downloading.
    TrashEdit,
}

/// The two files a conflict is between, for the compare window (`compare_open`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct RemoteEditComparison {
    pub mine: RemoteEditSide,
    pub server: RemoteEditSide,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct RemoteEditSide {
    #[serde(with = "cmdr_fs::volume::stored_volume_id")]
    #[specta(type = String)]
    pub volume_id: VolumeId,
    pub path: String,
}

/// Which edit to take back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum PutBackTarget {
    /// A file in the list, or one whose editing ended in this run of the app and whose original is
    /// still kept.
    Session { session_id: String },
    /// An "Edited …" entry of the operation log.
    Operation { operation_id: String },
}

/// What putting an original back would meet, for the question before it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct PutBackCheck {
    /// What `confirm_put_back` takes: a yes to exactly this. Good once.
    pub check_id: String,
    pub file_name: String,
    /// As [`RemoteEdit::place`].
    pub place: RemoteEditPlace,
    /// The server's file as it is now, when somebody else changed it since the last upload. The
    /// yes replaces THAT version.
    pub changed: Option<ServerFileFacts>,
    /// The working copy holds saves the server lacks. From the list they go to the Trash with the
    /// copy; from the operation log they stay in the copy, unsent.
    pub has_unsent: bool,
}

/// Why an original can't go back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type, thiserror::Error)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum PutBackRefusal {
    /// The session, or the log's entry, isn't there any more.
    #[error("there's no such edit any more")]
    NoSuchEdit,
    /// It was put back already, or something else is undoing it now.
    #[error("the edit was undone already")]
    AlreadyUndone,
    /// The original isn't kept any more, or never was.
    #[error("the original isn't kept")]
    OriginalGone,
    /// The file is gone from the server.
    #[error("the file is gone from the server")]
    FileGone,
    /// Cmdr isn't connected to the server, or it doesn't answer.
    #[error("the server is away")]
    ServerAway,
    /// The server, or the operation log, said no for another reason.
    #[error("it was refused")]
    Refused,
    /// The check was used, or is from before a restart: check again.
    #[error("the check is over")]
    CheckOver,
}

/// What a confirmed put-back came to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum PutBackOutcome {
    /// From the list: on its way, and the file's status says how it goes.
    Started,
    /// From the operation log, or for a session that ended: the original is back on the server.
    Done,
    /// The server's file changed again since the check, or the working copy holds an unsent save that the
    /// question didn't speak of, so nothing was replaced. Ask once more, with this.
    ChangedAgain { check: PutBackCheck },
}
