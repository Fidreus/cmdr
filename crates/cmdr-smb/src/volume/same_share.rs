//! Whether a share that answers again is still the one an operation started on (#2582).
//!
//! A NAS that restarts can answer before its disks are up, and then serves an empty folder under
//! the share's name. An operation that carried on into it would put a move's files there and
//! delete the originals. So while an operation holds the share ([`SmbVolume::hold_same_share`]),
//! a rebuilt session is installed only once the share's top folder is provably the one it was.
//! The host judges that (`cmdr_fs::volume::host::same_place`); this takes the looks.
//!
//! With nobody holding it, a reconnect compares nothing and costs nothing more: whatever answers
//! is what the person sees, and the next look starts from there. `DETAILS.md` § "Is it still the
//! same share?".

use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Weak};

use cmdr_fs::ignore_poison::IgnorePoison;
use cmdr_fs::log_error::LogError;
use cmdr_fs::log_private::LogPrivate;
use cmdr_fs::volume::host::same_place::{OneConnection, PlaceLook, PlaceNow};
use cmdr_fs::volume::{TransferHold, VolumeError};
use log::{debug, info};
use smb2::FileNotifyAction;
use smb2::client::Connection;
use smb2::client::tree::Tree;

use super::session::SessionLease;
use super::state::SessionGeneration;
use super::{SmbVolume, SmbVolumeInner};

/// With fewer known names than this in the top folder, each new one is worth another look: an
/// operation can replace or finish that many between two of them.
const ENOUGH_NAMES: usize = 8;

/// What's known of the share's top folder, and who needs it to stay the same.
#[derive(Default)]
pub(super) struct SameShare {
    /// Operations naming this share, running or waiting their turn.
    holders: AtomicUsize,
    /// Whether a session was turned away for them, so the share is down only because of them.
    turned_away: AtomicBool,
    /// The last look, over a session that was the share's.
    last: Mutex<Option<PlaceLook>>,
    /// One look at a time; whoever asks during one gets another after it.
    wanted: AtomicBool,
    looking: AtomicBool,
    /// The main session of this generation, for telling a place by an unbroken connection.
    connection: Mutex<Option<(SessionGeneration, OneConnection)>>,
}

/// What a rebuilt session leads to.
pub(super) enum LeadsTo {
    /// Nobody asked: no operation holds the share.
    Whatever,
    /// Provably the share it was, as it looks now.
    TheSame(PlaceLook),
    /// Another folder, or one nobody can tell.
    NotProven,
}

impl SameShare {
    pub(super) fn is_held(&self) -> bool {
        self.holders.load(Ordering::SeqCst) > 0
    }

    fn connection_of(&self, generation: SessionGeneration) -> OneConnection {
        let mut known = self.connection.lock_ignore_poison();
        match known.as_ref() {
            Some((of, connection)) if *of == generation => connection.clone(),
            _ => known.insert((generation, OneConnection::new())).1.clone(),
        }
    }

    /// Forgets what's known of `name`, whose number is another by now, and answers whether
    /// enough is left to tell the share by. A staged write's temp doesn't count: it's gone soon.
    fn knows_enough_without(&self, name: &str) -> bool {
        self.last.lock_ignore_poison().as_mut().is_some_and(|look| {
            // A server that numbers nothing proves nothing, however often it's looked at.
            if look.own.is_none() {
                return true;
            }
            look.entries.remove(name);
            let lasting = |name: &&String| !cmdr_fs::staging::is_staging_temp_name(name);
            look.entries.keys().filter(lasting).take(ENOUGH_NAMES).count() == ENOUGH_NAMES
        })
    }
}

/// One operation's hold on the share.
struct Held(Weak<SmbVolumeInner>);

impl Drop for Held {
    fn drop(&mut self) {
        if let Some(share) = self.0.upgrade()
            && share.same_share.holders.fetch_sub(1, Ordering::SeqCst) == 1
        {
            share.come_back_for_the_pane();
        }
    }
}

impl SmbVolume {
    /// Keeps a reconnect from coming back to another share for as long as the answer lives.
    pub(super) fn hold_same_share(&self) -> TransferHold {
        self.inner.same_share.holders.fetch_add(1, Ordering::SeqCst);
        let hold = TransferHold::new(Held(Arc::downgrade(&self.inner)));
        // The last look can be hours old, and people went on working in the share since.
        self.inner.look_at_the_share();
        hold
    }

    /// `Volume::place_now`: one open, one query, and one close.
    ///
    /// Over the connection `was` was taken over it's the same share, whatever people did to its top
    /// folder since. Else the host judges, as for an operation that held on through a reconnect.
    pub(super) async fn place_now_impl(&self, was: Option<&PlaceLook>) -> Result<PlaceNow, VolumeError> {
        let share = &self.inner;
        let SessionLease { tree, conn, generation } = share.clone_session().await?;
        let Some(mut now) = look(&tree, conn).await else {
            // A session that ended meanwhile shows in the next lease.
            share.clone_session().await?;
            return Ok(was.map_or(PlaceNow::NotTold, |_| PlaceNow::Another(None)));
        };
        let judge = share.host.same_place();
        let over = share.same_share.connection_of(generation);
        let is_same = match was {
            // One that couldn't be told from itself would never be the same again.
            None if !judge.is_the_same(&now, &now) => return Ok(PlaceNow::NotTold),
            None => true,
            Some(was) => was.over.as_ref() == Some(&over) || judge.is_the_same(was, &now),
        };
        now.over = Some(over);
        Ok(match is_same {
            true => PlaceNow::Same(now),
            false => PlaceNow::Another(Some(now)),
        })
    }

    /// An entry at `smb_path` was made or replaced. ❗ What an operation does to the top folder
    /// must never make the share look like another one, and an empty share can only be told by
    /// what the operation itself puts there.
    pub(super) fn changed_on_share(&self, smb_path: &str) {
        self.inner.changed_on_share(smb_path);
    }
}

impl SmbVolumeInner {
    fn changed_on_share(&self, smb_path: &str) {
        let same_share = &self.same_share;
        if same_share.is_held() && !smb_path.contains('/') && !same_share.knows_enough_without(smb_path) {
            self.look_at_the_share();
        }
    }

    /// The watcher heard that an entry came, went, or was renamed. Other people work in the
    /// share during a long operation, and what's known has to keep up: in a folder where every
    /// file is soon moved on, none of the first ones is left to tell it by.
    ///
    /// ❗ Not for an entry that was only modified: it keeps its number, and a folder reads as
    /// modified with every file that lands in it.
    pub(super) fn heard_of_a_change(&self, action: FileNotifyAction, smb_path: &str) {
        if action != FileNotifyAction::Modified && !cmdr_fs::staging::is_staging_temp_name(smb_path) {
            self.changed_on_share(smb_path);
        }
    }

    /// The last operation let go. A session turned away for its sake is welcome now, and the
    /// pane gave up trying long ago.
    fn come_back_for_the_pane(&self) {
        if !self.same_share.turned_away.swap(false, Ordering::SeqCst)
            || self.is_retired()
            || self.unmounted.load(Ordering::Relaxed)
        {
            return;
        }
        let Some(share) = self.me.upgrade() else {
            return;
        };
        self.host.runtime().spawn(async move {
            if let Err(e) = share.do_attempt_reconnect().await {
                debug!(
                    "share={:?} isn't back yet after the operation on it let go: {}",
                    LogPrivate::volume(&share.share_name),
                    LogError(&e)
                );
            }
        });
    }

    /// Looks at the share's top folder in the background, over the main session.
    pub(super) fn look_at_the_share(&self) {
        self.same_share.wanted.store(true, Ordering::Release);
        if self.same_share.looking.swap(true, Ordering::AcqRel) {
            return;
        }
        let Some(share) = self.me.upgrade() else {
            return;
        };
        let switched_off = self.switched_off.clone();
        // Boxed: a look can revive an idle session, and a reconnect asks for a look.
        let looks: Pin<Box<dyn Future<Output = ()> + Send>> = Box::pin(async move {
            loop {
                while share.same_share.wanted.swap(false, Ordering::AcqRel) {
                    share.look_once().await;
                }
                share.same_share.looking.store(false, Ordering::Release);
                // Somebody asked between the last check and the store, and left it to this task.
                if !share.same_share.wanted.load(Ordering::Acquire)
                    || share.same_share.looking.swap(true, Ordering::AcqRel)
                {
                    return;
                }
            }
        });
        self.host.runtime().spawn(switched_off.run_until_cancelled_owned(looks));
    }

    async fn look_once(&self) {
        let Ok(SessionLease { tree, conn, generation }) = self.clone_session().await else {
            return;
        };
        if let Some(look) = look(&tree, conn).await {
            let mut last = self.same_share.last.lock_ignore_poison();
            // A session replaced meanwhile may have led somewhere else.
            if self.state.generation() == generation {
                *last = Some(look);
            }
        }
    }

    /// Where a rebuilt session leads. One open, one query, and one close on it while an operation
    /// holds the share, and nothing otherwise.
    pub(super) async fn where_it_leads(&self, tree: &Arc<Tree>, conn: Connection) -> LeadsTo {
        if !self.same_share.is_held() {
            return LeadsTo::Whatever;
        }
        if let Some(now) = look(tree, conn).await {
            let last = self.same_share.last.lock_ignore_poison();
            if last
                .as_ref()
                .is_some_and(|was| self.host.same_place().is_the_same(was, &now))
            {
                return LeadsTo::TheSame(now);
            }
        }
        self.same_share.turned_away.store(true, Ordering::SeqCst);
        // ❗ In this order: an operation that let go during the look either sees the flag, or is
        // seen gone here.
        if !self.same_share.is_held() {
            return LeadsTo::Whatever;
        }
        info!(
            "What the share {:?} has on it now isn't provably what it had, so the operation on it goes on waiting",
            LogPrivate::volume(&self.share_name)
        );
        LeadsTo::NotProven
    }

    /// A rebuilt session that `led` here is installed.
    pub(super) fn installed_a_session_to(&self, led: LeadsTo) {
        self.same_share.turned_away.store(false, Ordering::SeqCst);
        *self.same_share.last.lock_ignore_poison() = match led {
            LeadsTo::TheSame(look) => Some(look),
            LeadsTo::Whatever | LeadsTo::NotProven => None,
        };
    }

    /// Looks, unless the reconnect already did. ❗ Only once the share reads `Direct`: before
    /// that a look gets no session, and nobody would ask for another.
    pub(super) fn look_if_unknown(&self) {
        if self.same_share.last.lock_ignore_poison().is_none() {
            self.look_at_the_share();
        }
    }

    /// The main session, for a transfer session to be opened beside while an operation holds the
    /// share. ❗ The transfer session itself isn't compared: a main session that answers before it
    /// was dialed AND after (`session_build::still_answers`) says the server never went away in between, for
    /// one round trip, and on servers that number nothing too.
    ///
    /// `Ok(None)` when nobody holds the share, `Err` when the main session is out.
    pub(super) fn main_session_beside_a_transfer(&self) -> Pin<Box<dyn Future<Output = Beside> + Send + '_>> {
        // Boxed: it can revive the main session, whose reconnect starts a transfer session's.
        Box::pin(async move {
            if !self.same_share.is_held() {
                return Ok(None);
            }
            let main = self.clone_session().await.map_err(|_| MainSessionIsOut)?;
            Ok(Some((main.tree, main.conn)))
        })
    }

    /// The names the last look found, for a suite that waits for one.
    #[cfg(test)]
    pub(super) fn known_names_for_test(&self) -> Option<Vec<String>> {
        let last = self.same_share.last.lock_ignore_poison();
        last.as_ref().map(|look| look.entries.keys().cloned().collect())
    }
}

/// A plain tree and connection, ❌ not a `SessionLease`: the transfer session would then import
/// `session.rs`, which imports it.
pub(super) type Beside = Result<Option<(Arc<Tree>, Connection)>, MainSessionIsOut>;

pub(super) struct MainSessionIsOut;

/// The start of the share's top folder. `None` when it won't list.
async fn look(tree: &Arc<Tree>, conn: Connection) -> Option<PlaceLook> {
    let server_guid = conn.params()?.server_guid.to_string();
    let rows = crate::connection::first_rows(tree, conn).await.ok()?;
    let mut look = PlaceLook {
        server_guid: server_guid.trim_matches(['{', '}']).to_string(),
        ..PlaceLook::default()
    };
    for row in rows {
        match (row.name.as_str(), row.index_number) {
            (".", number) => look.own = number,
            ("..", _) | (_, None) => {}
            (_, Some(number)) => {
                look.entries.insert(row.name, number);
            }
        }
    }
    Some(look)
}

#[cfg(test)]
#[path = "same_share_test.rs"]
mod same_share_test;
