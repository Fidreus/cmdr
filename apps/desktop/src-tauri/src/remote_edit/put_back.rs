//! "Put back the original", from the list, from the toast after editing stopped, and from the operation
//! log. Two steps: look at what it would replace ([`PutBacks::prepare`]), then a yes to exactly that
//! ([`PutBacks::confirm`]).
//!
//! A session that's there does it itself, so its working copy follows. For any other it's the write
//! engine's undo of the log entry (`Operations::undo_edit`), and a session of that entry hears of it
//! like of every rollback (`Host::original_went_back`).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use cmdr_fs::app_path::AppPathBuf;
use cmdr_fs::app_path::app_text::read_on_volume;
use cmdr_fs::ignore_poison::IgnorePoison;
use cmdr_fs::volume::VolumeId;
use cmdr_fs::volume::host::same_place::PlaceLook;
use cmdr_operation_log::query::get_operation;
use cmdr_operation_log::rollback::RollbackRefusal;
use cmdr_operation_log::store::open_read_connection;
use cmdr_operation_log::types::{Initiator, NotRollbackableReason, OpKind, OperationId, RollbackState, SkipReason};
use cmdr_operations::{OperationEventSink, Operations, OriginalLook};
use cmdr_remote_edit::{Action, Event, LogEntryId, OriginalState, Session};

use super::host::Host;
use super::server::{self, ServerPlace};
use super::sessions::Live;
use super::snapshot;
use super::wire::{PutBackCheck, PutBackOutcome, PutBackRefusal, PutBackTarget, RemoteEditNotOpened, RemoteEditPlace};

/// How many unanswered checks are kept: a person has one dialog up, two at most.
const CHECKS_KEPT: usize = 16;

/// What each check showed, until it's answered.
#[derive(Default)]
pub(crate) struct PutBacks {
    checks: Mutex<HashMap<String, Check>>,
}

struct Check {
    of: Of,
    shown: OriginalLook,
    is_changed: bool,
    /// Where a log entry's file is, for the undo.
    place: Option<ServerPlace>,
    /// The question said that an unsent edit goes to the Trash.
    has_unsent: bool,
}

#[derive(Debug, Clone)]
enum Of {
    Session(String),
    Entry(OperationId),
}

/// What a question says of its file.
struct About {
    file_name: String,
    place: RemoteEditPlace,
}

impl About {
    fn of(session: &Session<OriginalLook>) -> Self {
        Self {
            file_name: snapshot::name_of(session),
            place: snapshot::place_of(session),
        }
    }
}

/// The file a log entry is about, as its last save left it.
struct Logged {
    volume: VolumeId,
    path: AppPathBuf,
    size: Option<i64>,
    mtime: Option<i64>,
}

impl PutBacks {
    pub(crate) async fn prepare(&self, host: &Host, target: PutBackTarget) -> Result<PutBackCheck, PutBackRefusal> {
        host.copies_checked().await;
        match target {
            PutBackTarget::Operation { operation_id } => {
                self.check_entry(host, OperationId::from_wire(operation_id)).await
            }
            PutBackTarget::Session { session_id } => {
                let finished = {
                    let sessions = host.sessions.lock_ignore_poison();
                    let ended = sessions.finished.iter().find(|(id, _)| id.as_str() == session_id);
                    match sessions.find(&session_id) {
                        Some(_) => None,
                        None => Some(ended.map(|(_, finished)| finished.clone())),
                    }
                };
                match finished {
                    None => self.check_session(host, session_id).await,
                    Some(Some(finished)) => {
                        self.check_entry(host, OperationId::from_wire(finished.log_entry.as_str()))
                            .await
                    }
                    Some(None) => Err(PutBackRefusal::NoSuchEdit),
                }
            }
        }
    }

    pub(crate) async fn confirm(
        &self,
        host: &Host,
        check_id: &str,
        events: Arc<dyn OperationEventSink>,
    ) -> Result<PutBackOutcome, PutBackRefusal> {
        let check = self.checks.lock_ignore_poison().remove(check_id);
        let Check {
            of,
            shown,
            is_changed,
            place: drive,
            has_unsent,
        } = check.ok_or(PutBackRefusal::CheckOver)?;
        let op_id = match of {
            Of::Session(id) => {
                host.copies_checked().await;
                let has_unsent_now = {
                    let sessions = host.sessions.lock_ignore_poison();
                    sessions.find(&id).is_some_and(Live::may_lack_a_save)
                };
                if has_unsent_now && !has_unsent {
                    // Saved while the question was up, which said nothing of an edit that goes.
                    let check = self.check_session(host, id).await?;
                    return Ok(PutBackOutcome::ChangedAgain { check });
                }
                let event = match is_changed {
                    true => Event::PutBackOver(shown),
                    false => Event::Acted(Action::PutBackOriginal),
                };
                if host.tell(&id, event) {
                    return Ok(PutBackOutcome::Started);
                }
                // It ended since the check.
                return Err(PutBackRefusal::CheckOver);
            }
            Of::Entry(op_id) => op_id,
        };
        let engine = host.outside.operations().ok_or(PutBackRefusal::NoSuchEdit)?;
        // ❗ Until the undo is over. It asks about the place itself, but only by what a session knows: for an edit
        // from an earlier run, the place the question was about is all there is.
        let _held = drive.as_ref().and_then(|drive| drive.drive.hold_same_place());
        if let Some(drive) = &drive {
            drive.is_still_there().await.map_err(|_| PutBackRefusal::ServerAway)?;
        }
        let asked = op_id.clone();
        // It reads the journal before it starts anything.
        let undo = tauri::async_runtime::spawn_blocking(move || {
            engine.undo_edit(&asked, Initiator::User, Some(shown), events)
        })
        .await
        .map_err(|_| PutBackRefusal::Refused)?
        .map_err(|why| refusal_of(&why))?;
        let undone = undo.ended().await.ok_or(PutBackRefusal::Refused)?;
        if undone.landed.is_some() {
            return Ok(PutBackOutcome::Done);
        }
        let left_for = |reason| undone.report.skips.iter().any(|skip| skip.reason == reason);
        if left_for(SkipReason::Drift) {
            let check = self.check_entry(host, op_id).await?;
            return Ok(PutBackOutcome::ChangedAgain { check });
        }
        Err(match left_for(SkipReason::KeptOriginalGone) {
            true => PutBackRefusal::OriginalGone,
            false => PutBackRefusal::Refused,
        })
    }

    async fn check_session(&self, host: &Host, id: String) -> Result<PutBackCheck, PutBackRefusal> {
        let (file, known, about, has_unsent, known_place) = {
            let sessions = host.sessions.lock_ignore_poison();
            let live = sessions.find(&id).ok_or(PutBackRefusal::NoSuchEdit)?;
            let session = &live.session;
            if session.original() != Some(OriginalState::Kept) {
                return Err(PutBackRefusal::OriginalGone);
            }
            let (Some(file), Some(known)) = (session.file(), session.last_known()) else {
                return Err(PutBackRefusal::NoSuchEdit);
            };
            let place = session.place().cloned();
            (file.clone(), *known, About::of(session), live.may_lack_a_save(), place)
        };
        let path = read_on_volume(&file.path).map_err(|_| PutBackRefusal::NoSuchEdit)?;
        let (now, place) = look_now(host, &file.volume, &path, known_place).await?;
        place.tell_panes_if_new(now, Some(known));
        Ok(self.keep_check(Of::Session(id), about, now, now != known, None, has_unsent))
    }

    async fn check_entry(&self, host: &Host, op_id: OperationId) -> Result<PutBackCheck, PutBackRefusal> {
        let entry = LogEntryId::try_from(op_id.as_str().to_owned()).map_err(|_| PutBackRefusal::NoSuchEdit)?;
        let (originals, engine) = (
            host.originals.clone(),
            host.outside.operations().ok_or(PutBackRefusal::NoSuchEdit)?,
        );
        let asked = op_id.clone();
        let logged = tauri::async_runtime::spawn_blocking(move || {
            let logged = read_entry(&engine, &asked)?;
            // The log can lag behind an OS that emptied its temp folder.
            originals
                .find(&entry)
                .map(|_| logged)
                .ok_or(PutBackRefusal::OriginalGone)
        })
        .await
        .map_err(|_| PutBackRefusal::Refused)??;
        let known_place = host.place_of_edit(&op_id);
        let (now, place) = look_now(host, &logged.volume, &logged.path, known_place).await?;
        let is_same = |now: Option<u64>, then: Option<i64>| now.and_then(|now| i64::try_from(now).ok()) == then;
        let is_changed = !is_same(now.size(), logged.size) || !is_same(now.modified_at(), logged.mtime);
        if is_changed {
            place.tell_panes_if_new(now, None);
        }
        let has_unsent = {
            let sessions = host.sessions.lock_ignore_poison();
            let its = |live: &&Live| {
                live.session
                    .log_entry()
                    .is_some_and(|entry| entry.as_str() == op_id.as_str())
            };
            sessions.live.values().find(its).is_some_and(Live::may_lack_a_save)
        };
        let about = About {
            file_name: snapshot::shown_name(&logged.path),
            place: snapshot::place(&logged.volume, &logged.path),
        };
        Ok(self.keep_check(Of::Entry(op_id), about, now, is_changed, Some(place), has_unsent))
    }

    fn keep_check(
        &self,
        of: Of,
        About { file_name, place }: About,
        shown: OriginalLook,
        is_changed: bool,
        in_place: Option<ServerPlace>,
        has_unsent: bool,
    ) -> PutBackCheck {
        let check_id = uuid::Uuid::new_v4().to_string();
        let mut checks = self.checks.lock_ignore_poison();
        if checks.len() >= CHECKS_KEPT {
            checks.clear(); // abandoned dialogs; an answer to one asks again
        }
        checks.insert(
            check_id.clone(),
            Check {
                of,
                shown,
                is_changed,
                place: in_place,
                has_unsent,
            },
        );
        PutBackCheck {
            check_id,
            file_name,
            place,
            changed: is_changed.then(|| snapshot::facts(&shown)),
            has_unsent,
        }
    }
}

/// The file as it's there now, and where that is. `known`: the place it was in, where that was told.
async fn look_now(
    host: &Host,
    volume: &VolumeId,
    path: &AppPathBuf,
    known: Option<PlaceLook>,
) -> Result<(OriginalLook, ServerPlace), PutBackRefusal> {
    let mut place = ServerPlace {
        outside: Arc::clone(&host.outside),
        volume_id: volume.clone(),
        path: path.clone(),
        drive: host.outside.volume(volume).ok_or(PutBackRefusal::ServerAway)?,
        known,
    };
    match server::look(&place).await {
        Ok(now) => {
            place.known = now.place;
            Ok((now.look, place))
        }
        Err(RemoteEditNotOpened::Gone) => Err(PutBackRefusal::FileGone),
        Err(RemoteEditNotOpened::ServerAway) => Err(PutBackRefusal::ServerAway),
        Err(_) => Err(PutBackRefusal::Refused),
    }
}

/// The entry, if its edit can still be undone. Blocks.
fn read_entry(engine: &Operations, op_id: &OperationId) -> Result<Logged, PutBackRefusal> {
    let writer = engine.operation_log().writer().ok_or(PutBackRefusal::NoSuchEdit)?;
    let conn = open_read_connection(writer.db_path()).map_err(|_| PutBackRefusal::Refused)?;
    let detail = get_operation(&conn, op_id, 1, 0)
        .map_err(|_| PutBackRefusal::Refused)?
        .filter(|detail| detail.operation.kind == OpKind::Edit)
        .ok_or(PutBackRefusal::NoSuchEdit)?;
    match detail.operation.rollback_state {
        RollbackState::Rollbackable | RollbackState::PartiallyRolledBack => {}
        RollbackState::RollingBack | RollbackState::RolledBack => return Err(PutBackRefusal::AlreadyUndone),
        RollbackState::NotRollbackable => return Err(PutBackRefusal::OriginalGone),
    }
    let item = detail.items.first().ok_or(PutBackRefusal::NoSuchEdit)?;
    Ok(Logged {
        volume: detail
            .operation
            .source_volume_id
            .clone()
            .ok_or(PutBackRefusal::NoSuchEdit)?,
        path: read_on_volume(&item.source_path).map_err(|_| PutBackRefusal::NoSuchEdit)?,
        size: item.size,
        mtime: item.mtime,
    })
}

fn refusal_of(why: &RollbackRefusal) -> PutBackRefusal {
    match why {
        RollbackRefusal::UnknownOperation => PutBackRefusal::NoSuchEdit,
        RollbackRefusal::AlreadyRollingBack | RollbackRefusal::AlreadyRolledBack => PutBackRefusal::AlreadyUndone,
        RollbackRefusal::NotRollbackable(
            NotRollbackableReason::OriginalTooBig
            | NotRollbackableReason::OriginalsOff
            | NotRollbackableReason::OriginalNoLongerKept,
        ) => PutBackRefusal::OriginalGone,
        RollbackRefusal::VolumeUnavailable { .. } => PutBackRefusal::ServerAway,
        RollbackRefusal::IsARollback | RollbackRefusal::NotRollbackable(_) | RollbackRefusal::Selection(_) => {
            PutBackRefusal::Refused
        }
    }
}
