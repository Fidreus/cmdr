//! The safety promises, over random sequences of saves, answers, actions, and crashes, against a small
//! model of the server, the disk, and the network:
//!
//! - an edit the server doesn't have is still on disk, or a person said that this very version may go to
//!   the Trash,
//! - an edit the person undid from the operation log, or whose upload they canceled, doesn't go up by itself,
//! - a file that wasn't empty only becomes empty on the server once a person was asked,
//! - someone else's version is only overwritten once a person was shown it and said so,
//! - nothing goes to another place that answers at the server's address, unless a person was shown it and said
//!   that it's theirs,
//! - nothing gets stuck: whatever is going on has an answer coming, and it all comes to rest,
//! - an upload that didn't land never reads as saved,
//! - a late answer changes nothing,
//! - saves that keep coming are read within ten seconds,
//! - a session ends by itself only once it lay dormant for three days.
//!
//! The model checks what really happened to the files, never what the session believes. To hunt longer:
//! `PROPTEST_CASES=200000 cargo test -p cmdr-remote-edit safety`.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use cmdr_fs::testing::test_volume_id;
use proptest::prelude::*;

use self::ops::{Luck, Op, ops};
use super::*;
use crate::ids::Ticket;

#[path = "safety_proptest/holds.rs"]
mod holds;
#[path = "safety_proptest/ops.rs"]
mod ops;

/// The server file's look: which version it is. The model's versions only count up.
type Look = u64;
type Content = u8;

const FIRST: Content = 0;

/// What an editor leaves that empties the file and finds no room to write it.
const EMPTY: Content = 4;

/// The place the file was opened on.
const HOME: u64 = 1;

const DAY: u64 = 24 * 3_600_000;

fn hash(content: Content) -> ContentHash {
    match content {
        EMPTY => ContentHash::of(b""),
        content => ContentHash::of(&[content]),
    }
}

/// Something going on that will answer.
#[derive(Debug, Clone, PartialEq)]
enum Going {
    /// The watcher is about to say the copy changed.
    Touch,
    Timer {
        timer: Ticket,
        due: u64,
    },
    Read {
        read: Ticket,
        keep: bool,
    },
    Upload {
        upload: Ticket,
        sends: Option<Content>,
        target: UploadTarget<Look>,
        canceled: bool,
        /// The place it's meant for, which the engine asks about.
        to: Option<u64>,
    },
    Check(Ticket),
    Reload {
        reload: Ticket,
        from: ReloadFrom,
        instead_of: ContentHash,
    },
    End {
        end: Ticket,
        saved: ContentHash,
        how: EndHow,
    },
    ServerBack,
}

fn place(own: u64) -> PlaceLook {
    PlaceLook {
        own: Some(own),
        ..PlaceLook::default()
    }
}

struct World {
    session: Session<Look>,
    settings: Settings,
    now: u64,
    /// The first change of the copy no read has covered.
    first_touch: Option<u64>,
    dormant_since: Option<u64>,
    stop_asked: bool,
    record: String,
    going: Vec<Going>,
    awaiting_server: bool,
    /// The upload that's going puts the original back, which a person asked for.
    sends_original: bool,
    network: bool,
    /// The place that answers at the server's address. ❗ Its file looks like ours, the worst case.
    there: u64,
    /// The other place the session last heard of.
    heard_of: Option<u64>,
    /// The places a save may go to: the one it was opened on, and those a person said are it.
    ours_by_word: BTreeSet<u64>,
    answered: Vec<Ticket>,
    // The server's file.
    is_there: bool,
    content: Content,
    look: Look,
    /// The version on the server is someone else's, and no person or session has taken it in.
    is_unseen: bool,
    /// The last content the session's own doing, or its reading, left on the server.
    ours: Content,
    ever_ours: BTreeSet<Content>,
    /// Everything the working copy ever held. Someone else's save of the very same bytes can't be told apart,
    /// and replacing it loses nothing of theirs.
    ever_held: BTreeSet<Content>,
    /// The versions a person said to replace.
    agreed: BTreeSet<Look>,
    /// The person took the edit off the server, and hasn't saved or asked for anything since.
    is_called_off: bool,
    /// The person was told that the file is empty, and said to go on.
    may_empty: bool,
    // The disk.
    copy: Option<Content>,
    snapshots: BTreeMap<Ticket, Content>,
    /// What the session last found in the copy: the edit a question speaks of.
    read: Content,
    newest_read: Ticket,
    /// What a person said may go to the Trash since the last launch: what the copy held then, and the edit
    /// they were asked about. A save after that is another edit, and moving it there unasked is as good as
    /// losing it.
    may_go: Vec<Content>,
    original: Option<(LogEntryId, Content)>,
    crash: Option<(usize, bool, Option<Content>)>,
}

impl World {
    fn new(auto: bool) -> Self {
        let new = NewSession {
            file: RemoteFile {
                volume: test_volume_id("server"),
                path: "/etc/site.conf".to_string(),
            },
            server_name: "site.conf".to_string(),
            log_entry: LogEntryId::try_from("entry-1".to_string()).expect("an id"),
            listed: true,
        };
        let (session, _) = Session::open(new);
        let mut world = Self {
            session,
            settings: Settings {
                auto_upload: auto,
                quiet_period: Duration::from_secs(1),
                keep_originals_up_to: 100,
            },
            now: 1,
            first_touch: None,
            dormant_since: None,
            stop_asked: false,
            record: String::new(),
            going: Vec::new(),
            awaiting_server: false,
            sends_original: false,
            network: true,
            there: HOME,
            heard_of: None,
            ours_by_word: BTreeSet::from([HOME]),
            answered: Vec::new(),
            is_there: true,
            content: FIRST,
            look: 1,
            is_unseen: false,
            ours: FIRST,
            ever_ours: BTreeSet::from([FIRST]),
            ever_held: BTreeSet::from([FIRST]),
            agreed: BTreeSet::new(),
            is_called_off: false,
            may_empty: false,
            copy: Some(FIRST),
            snapshots: BTreeMap::new(),
            read: FIRST,
            newest_read: Ticket(0),
            may_go: Vec::new(),
            original: None,
            crash: None,
        };
        world.tell(Event::PlaceSeen(place(HOME)));
        world.tell(Event::Opened(OpenAnswer::Ready {
            look: 1,
            hash: hash(FIRST),
            bytes: 1,
        }));
        world
    }

    fn is_over(&self) -> bool {
        self.session.status() == Status::Ended
    }

    fn tell(&mut self, event: Event<Look>) {
        let session = std::mem::replace(&mut self.session, Session(Phase::Ended));
        let (session, effects) = session.step(event, Millis(self.now), &self.settings);
        self.session = session;
        let crash = self.crash.take();
        let run = crash.map_or(effects.len(), |(after, ..)| after.min(effects.len()));
        for effect in effects.into_iter().take(run) {
            self.run(effect);
        }
        if let Some((_, lands, saved_meanwhile)) = crash {
            self.die_and_relaunch(lands, saved_meanwhile);
        }
    }

    fn run(&mut self, effect: Effect<Look>) {
        match effect {
            Effect::SaveRecord => {
                if let Some(record) = self.session.to_record() {
                    self.record = serde_json::to_string(&record).expect("a record serializes");
                }
            }
            Effect::KeepOriginal { log_entry, holds } => {
                let copy = self.copy.filter(|copy| hash(*copy) == holds);
                self.original = copy.map(|copy| (log_entry, copy));
            }
            Effect::MoveOriginal { from, to } => {
                if let Some((entry, _)) = self.original.as_mut().filter(|(entry, _)| *entry == from) {
                    *entry = to;
                }
            }
            Effect::ReleaseOriginal { .. } => {} // it stays for hours: `DaysPass`
            Effect::ClearOriginal { .. } => self.original = None,
            Effect::ArmTimer { timer, after } => {
                let due = self.now + u64::try_from(after.as_millis()).expect("a short time");
                let first = *self.first_touch.get_or_insert(self.now);
                assert!(due <= self.now.max(first + 10_000), "a save waits {}ms", due - first);
                self.going.retain(|going| !matches!(going, Going::Timer { .. }));
                self.going.push(Going::Timer { timer, due });
            }
            Effect::ReadCopy { read, keep } => self.going.push(Going::Read { read, keep }),
            Effect::DropSnapshot { snapshot } => {
                self.snapshots.remove(&snapshot);
            }
            Effect::StartUpload { upload, source, target } => {
                assert!(
                    !self.going.iter().any(|going| matches!(going, Going::Upload { .. })),
                    "two uploads at once"
                );
                self.sends_original = matches!(source, UploadSource::Original(_));
                let sends = match source {
                    UploadSource::Snapshot(read) => self.snapshots.get(&read).copied(),
                    UploadSource::Original(entry) => self.original_of(&entry),
                };
                self.going.push(Going::Upload {
                    upload,
                    sends,
                    target,
                    canceled: false,
                    to: self.known_place(),
                });
            }
            Effect::CancelUpload { upload: asked } => {
                for going in &mut self.going {
                    if let Going::Upload { upload, canceled, .. } = going
                        && *upload == asked
                    {
                        *canceled = true;
                    }
                }
            }
            Effect::AwaitServer => {
                self.awaiting_server = true;
                self.look_for_server();
            }
            Effect::CheckServer { check } => self.going.push(Going::Check(check)),
            Effect::ReloadCopy {
                reload,
                from,
                instead_of,
            } => self.going.push(Going::Reload {
                reload,
                from,
                instead_of,
            }),
            Effect::EndSession { end, saved, how } => {
                let three_days = 3 * DAY;
                let is_stale = self.dormant_since.is_some_and(|since| self.now - since >= three_days);
                assert!(self.stop_asked || is_stale, "ended by itself: {:?}", self.session);
                self.going.push(Going::End { end, saved, how });
            }
            Effect::Download | Effect::DiscardFolder | Effect::OpenInApp | Effect::Notify(_) => {}
        }
    }

    fn original_of(&self, entry: &LogEntryId) -> Option<Content> {
        self.original
            .as_ref()
            .and_then(|(kept, content)| (kept == entry).then_some(*content))
    }

    fn known_place(&self) -> Option<u64> {
        self.session.place().and_then(|place| place.own)
    }

    /// Whether the session's own server answers.
    fn is_ours_there(&self) -> bool {
        self.network && self.known_place() == Some(self.there)
    }

    fn look_for_server(&mut self) {
        if !self.awaiting_server {
            return;
        }
        if self.is_ours_there() {
            self.awaiting_server = false;
            self.going.push(Going::ServerBack);
        } else {
            self.heard_of = self.network.then_some(self.there);
            self.tell(Event::AnotherPlace(self.heard_of.map(place)));
        }
    }

    fn die_and_relaunch(&mut self, lands: bool, saved_meanwhile: Option<Content>) {
        for going in std::mem::take(&mut self.going) {
            if let Going::Upload {
                sends: Some(sends),
                target,
                to,
                ..
            } = going
                && lands
                && to == Some(self.there)
            {
                self.land(sends, &target);
            }
        }
        self.awaiting_server = false;
        self.first_touch = None;
        self.stop_asked = false;
        self.snapshots.clear();
        if self.is_over() || self.copy.is_none() {
            return;
        }
        self.copy = saved_meanwhile.or(self.copy);
        self.ever_held.extend(self.copy);
        self.read = self.copy.unwrap_or(self.read);
        // Tickets start over with the app.
        self.answered.clear();
        self.newest_read = Ticket(0);
        self.may_go.clear();
        let record: Record<Look> = serde_json::from_str(&self.record).expect("a record reads back");
        let (session, effects) = Session::restore(record, self.copy.map(hash), Millis(self.now));
        assert!(
            !effects
                .iter()
                .any(|effect| matches!(effect, Effect::StartUpload { .. } | Effect::ReadCopy { .. })),
            "nothing uploads at launch"
        );
        self.session = session;
        assert_ne!(
            self.session.is_dormant(),
            self.session.is_listed(),
            "at launch it's one or the other"
        );
        assert_eq!(self.session.is_dormant(), !self.session.has_unsent());
        self.note_dormancy();
        for effect in effects {
            self.run(effect);
        }
    }

    fn note_dormancy(&mut self) {
        if self.session.is_dormant() {
            self.dormant_since.get_or_insert(self.now);
        } else {
            self.dormant_since = None;
        }
    }

    /// The engine's half of the promise: an upload over a version only lands while that's the version.
    fn land(&mut self, sends: Content, target: &UploadTarget<Look>) -> bool {
        assert!(
            self.ours_by_word.contains(&self.there),
            "a save went to place {}, and nobody said that it's the server",
            self.there
        );
        match target {
            UploadTarget::Over(guard) if !self.is_there || *guard != self.look => return false,
            UploadTarget::Over(_) => {
                // Ours: no version nobody took in is lost, unless a person said so.
                assert!(
                    !self.is_unseen || self.agreed.contains(&self.look),
                    "overwrote someone else's version {} without asking",
                    self.look
                );
                assert!(
                    !self.is_called_off || self.sends_original,
                    "sent an edit that was called off"
                );
                assert!(
                    sends != EMPTY
                        || self.content == EMPTY
                        || self.may_empty
                        || self.sends_original
                        || self.agreed.contains(&self.look),
                    "emptied the server's file without asking"
                );
                self.set_server(sends);
                self.took_in(sends);
            }
            UploadTarget::NewFile => {}
        }
        true
    }

    fn set_server(&mut self, content: Content) {
        self.content = content;
        self.look += 1;
    }

    fn took_in(&mut self, content: Content) {
        self.ours = content;
        self.ever_ours.insert(content);
        self.is_unseen = false;
    }

    /// The working copy is about to be replaced or removed.
    fn let_go_of_copy(&mut self, may_trash: bool) {
        let Some(held) = self.copy.take() else { return };
        if may_trash {
            assert!(
                held == self.ours || self.may_go.contains(&held),
                "moved an edit to the Trash unasked: {held}, when {:?} was asked about",
                self.may_go
            );
        } else {
            assert!(self.ever_ours.contains(&held), "lost an edit: {held}");
        }
    }

    /// No save is still on its way to the session, which would be a new one to it.
    fn knows_the_copy(&self) -> bool {
        let is_look = |going: &Going| matches!(going, Going::Touch | Going::Timer { .. } | Going::Read { .. });
        self.copy == Some(self.read) && !self.going.iter().any(is_look)
    }

    fn this_may_go(&mut self) {
        self.may_go.extend(self.copy.into_iter().chain([self.read]));
    }

    fn finish(&mut self, n: usize, luck: Luck) {
        let going = self.going.remove(n);
        let event = match going {
            Going::Touch => Event::CopyTouched,
            Going::ServerBack => Event::ServerBack,
            Going::Timer { timer, due } => {
                self.answered.push(timer);
                self.now = self.now.max(due);
                self.first_touch = None;
                Event::QuietPeriodOver { timer }
            }
            Going::Read { read, keep } => {
                let Some(copy) = self.copy else { return };
                if read > self.newest_read {
                    (self.newest_read, self.read) = (read, copy);
                }
                if keep {
                    self.snapshots.insert(read, copy);
                }
                Event::CopyRead {
                    read,
                    answer: ReadAnswer::Holds {
                        hash: hash(copy),
                        bytes: 1,
                    },
                }
            }
            Going::Upload {
                upload,
                sends,
                target,
                canceled,
                to,
            } => {
                self.answered.push(upload);
                let old_file = (self.is_there, self.content, self.look, self.is_unseen, self.ours);
                let answer = self.finish_upload(sends, &target, canceled, to, luck);
                let new_file = match &answer {
                    UploadAnswer::LandedBeside { file, .. } => Some(file.clone()),
                    _ => None,
                };
                self.tell(Event::UploadEnded { upload, answer });
                if new_file.is_some() && !self.is_over() && self.session.file() != new_file.as_ref() {
                    // It died before it knew, so it still edits the old file.
                    (self.is_there, self.content, self.look, self.is_unseen, self.ours) = old_file;
                }
                return;
            }
            Going::Check(check) => {
                self.answered.push(check);
                let answer = if self.is_ours_there() && !self.is_there {
                    ServerCheck::Unreadable
                } else if self.is_ours_there() {
                    ServerCheck::Holds {
                        look: self.look,
                        hash: hash(self.content),
                    }
                } else {
                    ServerCheck::ServerAway
                };
                let is_ours = self.ever_held.contains(&self.content) && matches!(answer, ServerCheck::Holds { .. });
                let event = Event::ServerChecked { check, answer };
                let (after, _) = self
                    .session
                    .clone()
                    .step(event.clone(), Millis(self.now), &self.settings);
                // What the session does about a version that holds what it sent itself: take it. Unless it
                // has moved on, and the answer is a late one.
                if is_ours && after != self.session {
                    self.took_in(self.content);
                }
                event
            }
            Going::Reload {
                reload,
                from,
                instead_of,
            } => {
                self.answered.push(reload);
                let answer = self.finish_reload(&from, instead_of, luck);
                if !matches!(answer, ReloadAnswer::NotReplaced(_)) {
                    self.read = self.copy.unwrap_or(self.read);
                }
                Event::CopyReloaded { reload, answer }
            }
            Going::End { end, saved, how } => {
                self.answered.push(end);
                let is_saved = self.copy.map(hash) == Some(saved);
                let answer = match (is_saved, how, self.copy) {
                    (true, ..) => {
                        self.let_go_of_copy(false);
                        EndAnswer::Ended
                    }
                    (false, EndHow::OnlyIfSaved, Some(copy)) => EndAnswer::CopyDiffers { hash: hash(copy) },
                    (false, EndHow::TrashEdit { edit: Some(edit) }, Some(copy)) if edit != hash(copy) => {
                        EndAnswer::CopyDiffers { hash: hash(copy) }
                    }
                    (false, EndHow::TrashEdit { .. }, _) if luck == Luck::Refused => {
                        EndAnswer::NotEnded(Refusal::Trash)
                    }
                    (false, ..) => {
                        self.let_go_of_copy(true);
                        EndAnswer::Ended
                    }
                };
                if matches!(answer, EndAnswer::CopyDiffers { .. }) {
                    self.read = self.copy.unwrap_or(self.read);
                }
                Event::EndAnswered { end, answer }
            }
        };
        self.tell(event);
    }

    fn finish_upload(
        &mut self,
        sends: Option<Content>,
        target: &UploadTarget<Look>,
        canceled: bool,
        to: Option<u64>,
        luck: Luck,
    ) -> UploadAnswer<Look> {
        let Some(sends) = sends else {
            return UploadAnswer::SourceGone;
        };
        if to != Some(self.there) {
            return UploadAnswer::ServerAway;
        }
        if !self.network {
            if luck == Luck::LandsAnyway {
                self.land(sends, target);
            }
            return UploadAnswer::ServerAway;
        }
        if canceled && luck != Luck::LandsAnyway {
            return UploadAnswer::Canceled;
        }
        if luck == Luck::Refused {
            return UploadAnswer::Refused(Refusal::NoRoom);
        }
        if !self.is_there && matches!(target, UploadTarget::Over(_)) {
            return UploadAnswer::Refused(Refusal::Gone);
        }
        if !self.land(sends, target) {
            return UploadAnswer::OriginalChanged { server: self.look };
        }
        if matches!(target, UploadTarget::NewFile) {
            self.is_there = true;
            // The session moves to the new file, and so does the model.
            self.set_server(sends);
            self.took_in(sends);
            return UploadAnswer::LandedBeside {
                file: RemoteFile {
                    volume: test_volume_id("server"),
                    path: format!("/etc/site (my edit {}).conf", self.look),
                },
                log_entry: LogEntryId::try_from("entry-2".to_string()).expect("an id"),
                look: self.look,
                owner_changed: false,
                attributes_unsure: false,
            };
        }
        UploadAnswer::Landed {
            look: self.look,
            owner_changed: false,
            attributes_unsure: false,
            next_entry: None,
        }
    }

    fn finish_reload(&mut self, from: &ReloadFrom, instead_of: ContentHash, luck: Luck) -> ReloadAnswer<Look> {
        if luck == Luck::Refused {
            return ReloadAnswer::NotReplaced(Refusal::Trash);
        }
        let original = match from {
            ReloadFrom::Original(entry) => self.original_of(entry),
            ReloadFrom::Server => None,
        };
        match (from, original) {
            (ReloadFrom::Server, _) if !self.is_ours_there() || !self.is_there => {
                ReloadAnswer::NotReplaced(Refusal::Other)
            }
            (ReloadFrom::Original(_), None) => ReloadAnswer::NotReplaced(Refusal::Other),
            _ if self.copy.is_some_and(|copy| hash(copy) != instead_of) => ReloadAnswer::CopyDiffers {
                hash: hash(self.copy.unwrap_or_default()),
            },
            (ReloadFrom::Server, _) => {
                self.let_go_of_copy(true);
                self.copy = Some(self.content);
                self.ever_held.insert(self.content);
                self.took_in(self.content);
                ReloadAnswer::FromServer {
                    look: self.look,
                    hash: hash(self.content),
                }
            }
            (ReloadFrom::Original(_), Some(original)) => {
                self.let_go_of_copy(true);
                self.copy = Some(original);
                ReloadAnswer::FromOriginal { hash: hash(original) }
            }
        }
    }

    fn apply(&mut self, op: Op) {
        let asks_or_saves = matches!(
            op,
            Op::Save(_)
                | Op::UploadNow
                | Op::SaveAsNewFile
                | Op::SetAuto(true)
                | Op::Resolve(_)
                | Op::PutBack
                | Op::PutBackOver
                | Op::Stop(_)
                | Op::Quit(QuitAnswer::UploadAndQuit)
                | Op::ItsMyServer
        );
        self.is_called_off &= !asks_or_saves;
        if matches!(op, Op::UploadNow | Op::Stop(StopHow::UploadFirst)) {
            let reason = UnsentReason::Emptied;
            self.may_empty |= matches!(self.session.status(), Status::Unsent { reason: why, .. } if why == reason);
        }
        match op {
            Op::Save(content) => {
                if self.copy.is_some() {
                    self.copy = Some(content);
                    self.ever_held.insert(content);
                    self.going.push(Going::Touch);
                }
            }
            Op::SaveAndNotice(content) => {
                self.apply(Op::Save(content));
                for is_next in [
                    (|going| matches!(going, Going::Touch)) as fn(&Going) -> bool,
                    |going| matches!(going, Going::Timer { .. }),
                    |going| matches!(going, Going::Read { .. }),
                ] {
                    if let Some(n) = self.going.iter().rposition(is_next) {
                        self.finish(n, Luck::Good);
                    }
                }
            }
            Op::SomeoneElseSaves(content) => {
                self.is_there = true;
                self.set_server(content);
                self.is_unseen = !self.ever_ours.contains(&content);
            }
            Op::SomeoneElseTouches => self.look += 1,
            Op::Finish { n, luck } => {
                if !self.going.is_empty() {
                    self.finish(n.index(self.going.len()), luck);
                }
            }
            Op::SomeoneElseDeletes => self.is_there = false,
            Op::Wait(ms) => self.now += ms,
            Op::DaysPass(days) => {
                self.now += days * DAY;
                if self.session.is_dormant() {
                    self.original = None;
                    self.tell(Event::OriginalGone);
                }
                self.tell(Event::TimeWentBy);
            }
            Op::SaveAsNewFile => self.tell(Event::Acted(Action::SaveAsNewFile)),
            Op::CancelInTheQueue => {
                let runs = |going: &Going| {
                    matches!(
                        going,
                        Going::Upload {
                            canceled: false,
                            sends: Some(_),
                            ..
                        }
                    )
                };
                if let Some(n) = self.going.iter().position(runs)
                    && self.is_ours_there()
                {
                    if let Going::Upload { canceled, .. } = &mut self.going[n] {
                        *canceled = true;
                    }
                    let is_known = self.knows_the_copy();
                    self.finish(n, Luck::Good);
                    self.is_called_off = is_known;
                }
            }
            Op::NetworkDown => self.network = false,
            Op::NetworkUp => {
                self.network = true;
                self.look_for_server();
            }
            Op::SomethingElseAnswers(there) => {
                self.there = there;
                self.look_for_server();
            }
            Op::ItsMyServer => {
                if let Status::Unrecognized { place } = self.session.status() {
                    self.ours_by_word.extend(self.heard_of);
                    self.awaiting_server = false;
                    self.tell(Event::Acted(Action::AcceptPlace { place }));
                }
            }
            Op::UploadNow => self.tell(Event::Acted(Action::UploadNow)),
            Op::SetAuto(on) => self.tell(Event::Acted(Action::SetAutoUpload(on))),
            Op::Resolve(answer) => {
                if let Status::Conflict { conflict, server, .. } = self.session.status() {
                    if answer == ConflictAnswer::ReplaceServers {
                        self.agreed.insert(server);
                    }
                    if answer == ConflictAnswer::UseServers {
                        self.this_may_go();
                    }
                    self.tell(Event::Acted(Action::ResolveConflict { conflict, answer }));
                }
            }
            Op::PutBack => {
                self.this_may_go();
                self.tell(Event::Acted(Action::PutBackOriginal));
            }
            Op::PutBackOver => {
                self.agreed.insert(self.look);
                self.this_may_go();
                self.tell(Event::PutBackOver(self.look));
            }
            Op::RollBackFromTheLog => {
                // A session that died before it heard of it meets a changed file: `SomeoneElseSaves`.
                let is_free = self.is_ours_there() && self.is_there && !self.is_unseen && self.crash.is_none();
                let is_kept = self.session.original() == Some(OriginalState::Kept);
                if let (true, Some(original)) = (
                    is_free && is_kept,
                    self.session.log_entry().and_then(|entry| self.original_of(entry)),
                ) {
                    // What the file held goes, with a copy of the same. An unsent edit stays.
                    self.may_go.push(self.ours);
                    // The host answers an ending before the session hears of anything else.
                    let is_ending = self.going.iter().any(|going| matches!(going, Going::End { .. }));
                    self.is_called_off = self.knows_the_copy() && !is_ending;
                    self.set_server(original);
                    self.took_in(original);
                    self.tell(Event::UndoneElsewhere {
                        look: self.look,
                        holds: hash(original),
                        next_entry: LogEntryId::try_from(format!("entry-{}", self.look)).expect("an id"),
                    });
                }
            }
            Op::Reopen { listed } => {
                let can_ask = self.is_ours_there() && self.is_there;
                self.tell(Event::Reopened {
                    listed,
                    bytes: 1,
                    server: can_ask.then_some((self.look, 1)),
                    log_entry: LogEntryId::try_from(format!("reopened-{}", self.now)).expect("an id"),
                });
            }
            Op::Stop(how) => {
                self.stop_asked = true;
                if how == StopHow::TrashEdit {
                    self.this_may_go();
                    self.first_touch = None; // read at once
                }
                self.tell(Event::Acted(Action::Stop(how)));
                // The host answers a read before anything else can happen.
                let is_read = |going: &Going| matches!(going, Going::Read { .. });
                while let Some(n) = self.going.iter().position(is_read) {
                    self.finish(n, Luck::Good);
                }
            }
            Op::Quit(answer) => self.tell(Event::Quitting(answer)),
            Op::OriginalGone => {
                self.original = None;
                self.tell(Event::OriginalGone);
            }
            Op::LookNow => self.tell(Event::LookNow),
            Op::EndIfSaved => {
                self.stop_asked = true;
                self.tell(Event::EndIfSaved);
            }
            Op::LateAnswer(n) => self.late_answer(n),
            Op::Crash {
                after_effects,
                lands,
                saved_meanwhile,
            } => self.crash = Some((after_effects, lands, saved_meanwhile)),
        }
    }
}

proptest! {
    #[test]
    fn no_edit_is_lost_and_nothing_is_overwritten_unasked(auto in any::<bool>(), reads_first in any::<bool>(), ops in ops()) {
        let mut world = World::new(auto);
        for op in ops {
            world.apply(op);
            world.check();
        }
        world.come_to_rest(reads_first);
    }
}
