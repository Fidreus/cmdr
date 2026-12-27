//! What the frontend sees of the sessions: the crate's words into the wire's (`wire.rs`).

use cmdr_fs::app_path::app_text::read_on_volume;
use cmdr_fs::app_path::{AppPath, PathArithmetic as _};
use cmdr_fs::volume::{VolumeId, VolumeScheme};
use cmdr_operations::{LeftoversKeptEvent, OriginalLook};
use cmdr_remote_edit::{
    ConflictAbout, CopyTrouble, Notice, OriginalState, Refusal, Session, SessionId, Settings, Status, UnsentReason,
};

use super::in_zip;
use super::outside::Outside;
use super::sessions::{Live, Sessions};
use super::wire::{
    RemoteEdit, RemoteEditConflictAbout, RemoteEditNotice, RemoteEditNoticeKind, RemoteEditOriginal, RemoteEditOrphan,
    RemoteEditPlace, RemoteEditRefusal, RemoteEditStatus, RemoteEditUnsentReason, RemoteEdits, ServerFileFacts,
    UnsentEdit,
};

pub(super) fn of(sessions: &Sessions, settings: &Settings, outside: &dyn Outside) -> RemoteEdits {
    RemoteEdits {
        sessions: sessions
            .live
            .values()
            .filter_map(|live| row(live, settings, outside))
            .collect(),
        orphans: sessions
            .orphans
            .iter()
            .filter_map(|orphan| {
                let name = orphan.files.first()?.file_name()?;
                Some(RemoteEditOrphan {
                    orphan_id: orphan.id.as_str().to_owned(),
                    file_name: name.to_string_lossy().into_owned(),
                    file_count: u32::try_from(orphan.files.len()).unwrap_or(u32::MAX),
                })
            })
            .collect(),
    }
}

/// The files whose newest saves their server may lack.
pub(super) fn unsent(sessions: &Sessions, outside: &dyn Outside) -> Vec<UnsentEdit> {
    let unsent = sessions.live.values().filter(|live| live.may_lack_a_save());
    unsent
        .map(|live| UnsentEdit {
            session_id: live.id.as_str().to_owned(),
            file_name: name_of(&live.session),
            server_name: server_name(&live.session, outside),
            place: place_of(&live.session),
        })
        .collect()
}

pub(super) fn notice(id: &SessionId, session: &Session<OriginalLook>, notice: Notice) -> RemoteEditNotice {
    RemoteEditNotice {
        session_id: id.as_str().to_owned(),
        file_name: name_of(session),
        place: place_of(session),
        notice: match notice {
            Notice::SwitchedToManual => RemoteEditNoticeKind::SwitchedToManual,
            Notice::Conflict => RemoteEditNoticeKind::Conflict,
            Notice::Unrecognized => RemoteEditNoticeKind::Unrecognized,
            Notice::Emptied => RemoteEditNoticeKind::Emptied,
            Notice::Refused(why) => RemoteEditNoticeKind::Refused { why: refusal(why) },
        },
    }
}

/// The word on a file that may be open to other people now: on the zip, for one inside a zip.
pub(super) fn unsure(session: &Session<OriginalLook>, outside: &dyn Outside) -> LeftoversKeptEvent {
    let path = session.file().and_then(|file| read_on_volume(&file.path).ok());
    let zip = path.as_deref().and_then(in_zip::archive_of);
    let volume = session.file().and_then(|file| outside.volume(&file.volume));
    LeftoversKeptEvent::attributes_unsure(
        volume.map(|volume| volume.name().to_owned()).unwrap_or_default(),
        zip.map_or_else(|| name_of(session), |zip| shown_name(&zip)),
    )
}

/// `path`'s own name, as the pane draws it.
pub(super) fn shown_name(path: &AppPath) -> String {
    path.file_name()
        .map(|name| name.shown().into_owned())
        .unwrap_or_default()
}

pub(super) fn name_of(session: &Session<OriginalLook>) -> String {
    let path = session.file().and_then(|file| read_on_volume(&file.path).ok());
    path.map(|path| shown_name(&path)).unwrap_or_default()
}

pub(super) fn place_of(session: &Session<OriginalLook>) -> RemoteEditPlace {
    let file = session.file();
    let path = file.and_then(|file| Some((&file.volume, read_on_volume(&file.path).ok()?)));
    path.map_or(RemoteEditPlace::Server, |(volume, path)| place(volume, &path))
}

/// Read off the volume's id, so it holds while a phone is unplugged.
pub(super) fn place(volume: &VolumeId, path: &AppPath) -> RemoteEditPlace {
    if in_zip::is_inside_an_archive(path) {
        return RemoteEditPlace::Zip;
    }
    match VolumeScheme::of(volume.as_str()) {
        VolumeScheme::Mtp | VolumeScheme::Adb => RemoteEditPlace::Device,
        VolumeScheme::Smb
        | VolumeScheme::Sftp
        | VolumeScheme::Webdav
        | VolumeScheme::S3
        | VolumeScheme::Nfs
        // No place of these has working copies outside a zip.
        | VolumeScheme::Root
        | VolumeScheme::Local
        | VolumeScheme::Path
        | VolumeScheme::Cloud
        | VolumeScheme::Favorite
        | VolumeScheme::Unknown => RemoteEditPlace::Server,
    }
}

pub(super) fn facts(look: &OriginalLook) -> ServerFileFacts {
    ServerFileFacts {
        size: look.size(),
        modified_at: look.modified_at(),
    }
}

fn server_name(session: &Session<OriginalLook>, outside: &dyn Outside) -> Option<String> {
    let file = session.file()?;
    let path = read_on_volume(&file.path).ok()?;
    // What a file inside a zip goes back into is the zip, wherever that is.
    if let Some(zip) = in_zip::archive_of(&path) {
        return Some(shown_name(&zip));
    }
    Some(outside.volume(&file.volume)?.name().to_owned())
}

/// Listed ones, and the ones that are fetching something the person waits for.
fn row(live: &Live, settings: &Settings, outside: &dyn Outside) -> Option<RemoteEdit> {
    let session = &live.session;
    let status = status(live)?;
    let is_fetching = matches!(status, RemoteEditStatus::Opening { .. } | RemoteEditStatus::Reloading);
    if !session.is_listed() && !is_fetching {
        return None;
    }
    let file = session.file()?;
    Some(RemoteEdit {
        session_id: live.id.as_str().to_owned(),
        volume_id: file.volume.clone(),
        path: file.path.clone(),
        file_name: name_of(session),
        server_name: server_name(session, outside),
        place: place_of(session),
        listed: session.is_listed(),
        status,
        auto_upload: session.auto_uploads(settings),
        turned_manual: session.turned_manual(),
        has_unsent: session.has_unsent(),
        original: session.original().map(|original| match original {
            OriginalState::Kept => RemoteEditOriginal::Kept,
            OriginalState::TooBig => RemoteEditOriginal::TooBig,
            OriginalState::Off => RemoteEditOriginal::Off,
            OriginalState::Gone => RemoteEditOriginal::Gone,
        }),
        can_put_back: session.can_put_back(),
        owner_changed: session.owner_changed(),
        attributes_unsure: session.attributes_unsure(),
    })
}

/// `None` once it's over.
fn status(live: &Live) -> Option<RemoteEditStatus> {
    let (done, total) = live.opened;
    Some(match live.session.status() {
        Status::Opening => RemoteEditStatus::Opening { done, total },
        Status::Clean => RemoteEditStatus::Clean,
        Status::Settling => RemoteEditStatus::Settling,
        Status::Uploading { .. } if live.is_server_away => RemoteEditStatus::Waiting,
        Status::Uploading { done, total } => RemoteEditStatus::Uploading { done, total },
        Status::Saved { at } => RemoteEditStatus::Saved { at: at.0 },
        Status::Unsent { saves, reason } => RemoteEditStatus::Unsent {
            saves,
            reason: match reason {
                UnsentReason::Manual => RemoteEditUnsentReason::Manual,
                UnsentReason::KeptFromLastRun => RemoteEditUnsentReason::KeptFromLastRun,
                UnsentReason::KeptForLater => RemoteEditUnsentReason::KeptForLater,
                UnsentReason::Emptied => RemoteEditUnsentReason::Emptied,
            },
        },
        Status::Waiting => RemoteEditStatus::Waiting,
        Status::Unrecognized { place } => RemoteEditStatus::Unrecognized { place: place.0 },
        Status::Conflict {
            conflict,
            server,
            about,
        } => RemoteEditStatus::Conflict {
            conflict: conflict.0,
            server: facts(&server),
            about: match about {
                ConflictAbout::Edit => RemoteEditConflictAbout::Edit,
                ConflictAbout::PutBack => RemoteEditConflictAbout::PutBack,
            },
        },
        Status::Refused(why) => RemoteEditStatus::Refused { why: refusal(why) },
        Status::Reloading => RemoteEditStatus::Reloading,
        Status::Ending => RemoteEditStatus::Ending,
        Status::Ended => return None,
    })
}

fn refusal(why: Refusal) -> RemoteEditRefusal {
    match why {
        Refusal::NoPermission => RemoteEditRefusal::NoPermission,
        Refusal::NoRoom => RemoteEditRefusal::NoRoom,
        Refusal::Gone => RemoteEditRefusal::Gone,
        Refusal::ZipGone => RemoteEditRefusal::ZipGone,
        Refusal::ZipCantChange => RemoteEditRefusal::ZipCantChange,
        Refusal::NoLocalRoom => RemoteEditRefusal::NoLocalRoom,
        Refusal::AccessWouldChange => RemoteEditRefusal::AccessWouldChange,
        Refusal::Other => RemoteEditRefusal::Other,
        Refusal::Copy(CopyTrouble::Missing) => RemoteEditRefusal::CopyMissing,
        Refusal::Copy(CopyTrouble::Unreadable) => RemoteEditRefusal::CopyUnreadable,
        Refusal::Copy(CopyTrouble::NoLocalRoom) => RemoteEditRefusal::NoLocalRoom,
        Refusal::Trash => RemoteEditRefusal::Trash,
    }
}
