//! Where sessions begin: the ones the last run left, and a file somebody opens.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use cmdr_fs::app_path::PathArithmetic as _;
use cmdr_fs::ignore_poison::IgnorePoison;
use cmdr_operations::OriginalLook;
use cmdr_remote_edit::{Found, NewSession, Originals, RemoteFile, Session, SessionId, SessionStore};
use tokio::sync::mpsc;

use super::LOG_TARGET;
use super::actor::Actor;
use super::host::{Host, fresh_log_entry};
use super::outside::Outside;
use super::sessions::{Live, Msg, OpenRequest, Orphan, Sessions};

/// The sessions of this run, none yet: [`launch`] comes next.
pub(crate) fn new_host(outside: Arc<dyn Outside>, store: SessionStore, originals: Originals) -> Arc<Host> {
    let (again, mut to_open) = mpsc::unbounded_channel();
    let host = Host::new(outside, store, originals, again);
    let for_opening = Arc::clone(&host);
    tauri::async_runtime::spawn(async move {
        while let Some(request) = to_open.recv().await {
            open(&for_opening, request).await;
        }
    });
    host
}

/// Takes in what the last run left. Blocks: it hashes every kept copy. Once, before anything opens.
pub(crate) fn launch(host: &Arc<Host>) {
    let found = host.store.found_at_launch::<OriginalLook>(host.outside.now());
    for found in found.unwrap_or_else(|e| {
        log::warn!(target: LOG_TARGET, "couldn't look for the last run's edits: {:?}", e.kind());
        Vec::new()
    }) {
        match found {
            Found::Session { id, session, effects } => {
                log::info!(target: LOG_TARGET, "found an editing session, unsent: {}", session.has_unsent());
                start(host, id, session, Vec::new(), Msg::Found(effects));
            }
            Found::Orphan { id, files, reason } => {
                log::warn!(target: LOG_TARGET, "{} file(s) of an edit have no session: {reason:?}", files.len());
                host.sessions.lock_ignore_poison().orphans.push(Orphan { id, files });
            }
        }
    }
    host.opens.send_replace(true);
    host.chores_moved();
    host.changed();
}

/// Opens a server's file: a session of its own, or the one that's there already.
pub(crate) async fn open(host: &Arc<Host>, request: OpenRequest) {
    let mut opens = host.opens.subscribe();
    let file = RemoteFile {
        volume: request.volume_id.clone(),
        path: request.path.wire().into_owned(),
    };
    // One lock for the look and the start, so two presses can't make two sessions, and a wipe meets none
    // halfway.
    let mut sessions = loop {
        if opens.wait_for(|opens| *opens).await.is_err() || host.is_closed.load(Ordering::SeqCst) {
            return;
        }
        let sessions = host.sessions.lock_ignore_poison();
        if *host.opens.borrow() {
            break sessions;
        }
    };
    let request = match sessions.editing(&file) {
        Some(live) => match live.tx.send(Msg::Open(request)) {
            Ok(()) => return,
            // It ended a moment ago.
            Err(mpsc::error::SendError(Msg::Open(request))) => request,
            Err(_) => return,
        },
        None => request,
    };
    let server_name = request
        .path
        .file_name()
        .map(|name| name.shown().into_owned())
        .unwrap_or_default();
    let (session, effects) = Session::open(NewSession {
        file,
        server_name,
        log_entry: fresh_log_entry(),
        listed: request.listed,
    });
    let id = SessionId::fresh();
    start_in(host, &mut sessions, id, session, vec![request], Msg::New(effects));
    drop(sessions);
    host.changed();
}

fn start(host: &Arc<Host>, id: SessionId, session: Session<OriginalLook>, requests: Vec<OpenRequest>, first: Msg) {
    start_in(
        host,
        &mut host.sessions.lock_ignore_poison(),
        id,
        session,
        requests,
        first,
    );
}

fn start_in(
    host: &Arc<Host>,
    sessions: &mut Sessions,
    id: SessionId,
    session: Session<OriginalLook>,
    requests: Vec<OpenRequest>,
    first: Msg,
) {
    let key = host.next.fetch_add(1, Ordering::SeqCst);
    let (tx, rx) = mpsc::unbounded_channel();
    let _ = tx.send(first); // the receiver is right here
    let actor = Actor::new(Arc::clone(host), key, id.clone(), session.clone(), tx.clone(), requests);
    sessions.live.insert(
        key,
        Live {
            id,
            tx,
            session,
            opened: (0, None),
            is_server_away: false,
            unheard: 0,
        },
    );
    tauri::async_runtime::spawn(actor.run(rx));
}
