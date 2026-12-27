//! Whether the server a session's file is on is there, and still the one it was.

use std::sync::Arc;
use std::time::{Duration, Instant};

use cmdr_fs::volume::host::same_place::PlaceLook;
use cmdr_remote_edit::Event;
use tauri::async_runtime::spawn;

use super::super::server::{self, Answers};
use super::super::sessions::{Msg, PlaceMoved};
use super::Actor;

/// How long a wait for a server that seems to be there lasts before the next try: an upload that says
/// the server is away, and a server that says it isn't, mustn't chase each other.
const TRY_AGAIN_AFTER: Duration = Duration::from_secs(3);

/// How often a server that nothing will say is back is asked: another place answers where it was, or its
/// volume has no connection to lose.
const ASK_AGAIN_EVERY: Duration = Duration::from_secs(30);

impl Actor {
    /// Knows the place by this look from now on. ❗ Before what it goes with is told.
    pub(super) async fn seen_at(&mut self, place: Option<PlaceLook>) {
        if let Some(place) = place {
            self.knows_from(place, Instant::now()).await;
        }
    }

    /// The same, for a look taken at `seen_at`.
    async fn knows_from(&mut self, place: PlaceLook, seen_at: Instant) {
        if self.place_seen_at.is_some_and(|last| last > seen_at) {
            return;
        }
        self.place_seen_at = Some(seen_at);
        self.tell(Event::PlaceSeen(place)).await;
    }

    /// An upload of this session landed. Everybody else on the volume hears what the place is known by now:
    /// the upload itself made what they know it by a little less true.
    pub(super) async fn landed_in(&mut self, now: PlaceLook, seen_at: Instant) {
        if let Some(file) = self.session.file() {
            let was = self.session.place().cloned();
            let now = now.clone();
            let moved = PlaceMoved { was, now, seen_at };
            self.host.place_moved(&file.volume, &moved, Some(self.key));
        }
        self.knows_from(now, seen_at).await;
    }

    /// Somebody else's upload landed on the volume.
    pub(super) async fn somebody_landed(&mut self, moved: PlaceMoved) {
        if self.session.place().is_some_and(|known| moved.is_of(known)) {
            self.knows_from(moved.now, moved.seen_at).await;
        }
    }

    /// The volume's own arrival tells every session (`Host::server_arrived`). This is for the one that
    /// came back before the session waited, and for the two that nothing announces: a volume that never
    /// said it was gone (a phone, a disk, a server that timed out), and ours behind another place that
    /// answers under its id (a NAS whose disks aren't up yet).
    pub(super) fn await_server(&mut self) {
        if let Some(earlier) = self.awaiting.take() {
            earlier.abort();
        }
        let Some(mut place) = self.server_file() else {
            return;
        };
        let (tx, outside) = (self.tx.clone(), Arc::clone(&self.host.outside));
        self.awaiting = Some(spawn(async move {
            outside.after(TRY_AGAIN_AFTER).await;
            loop {
                let there = match server::who_answers(&place).await {
                    Answers::Ours => {
                        let _ = tx.send(Msg::Event(Event::ServerBack)); // the session may be over
                        return;
                    }
                    Answers::Nobody => None,
                    Answers::AnotherPlace(there) => there,
                };
                let is_nobody = there.is_none();
                let _ = tx.send(Msg::Event(Event::AnotherPlace(there))); // the session may be over
                if is_nobody && place.says_when_its_back() {
                    return;
                }
                outside.after(ASK_AGAIN_EVERY).await;
                // ❗ Asked for afresh: a phone that was unplugged is no volume any more, and its return is
                // an arrival.
                match outside.volume(&place.volume_id) {
                    Some(drive) => place.drive = drive,
                    None => return,
                }
            }
        }));
    }
}
