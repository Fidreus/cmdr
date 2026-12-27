//! What each event does to a session with a working copy.
//!
//! The shape of every handler: change the facts, leave the lane [`Lane::Idle`] when nothing should be
//! waited for, and let [`Run::decide`] start what the facts call for. It runs after every event, so no
//! handler can forget an unsent save.

mod ending;
mod reopening;
mod replacing;

use std::time::Duration;

use super::super::vocabulary::{
    Action, ConflictAnswer, CopyTrouble, Effect, EndHow, Event, Notice, OriginalState, QuitAnswer, ReadAnswer, Refusal,
    ReloadFrom, RemoteFile, ServerCheck, Settings, Status, UnsentReason, UploadAnswer, UploadSource, UploadTarget,
};
use super::{
    About, By, CancelWhy, Doomed, Editing, Goal, Hold, Job, Lane, Listing, Noticing, OtherPlace, ReloadFor, Settling,
    Synced, Then, Upload,
};
use crate::ids::{ContentHash, LogEntryId, Millis, Ticket};
use cmdr_fs::volume::host::same_place::PlaceLook;

/// How long saves that keep coming can put off the read: an app that saves twice a second still gets its
/// file uploaded.
const LONGEST_SETTLING: Duration = Duration::from_secs(10);

/// How many automatic uploads in a row a newer save may interrupt before the file turns manual.
const INTERRUPTIONS_BEFORE_MANUAL: u8 = 2;

/// How many contents the server may hold unknown to us are remembered. Past it the oldest is
/// forgotten, and at worst our own bytes read as a conflict.
const MAYBE_LANDED_KEPT: usize = 16;

type Stepped<L> = (Option<Editing<L>>, Vec<Effect<L>>);

impl<L: Clone + PartialEq> Editing<L> {
    pub(in crate::session) fn step(self, event: Event<L>, now: Millis, settings: &Settings) -> Stepped<L> {
        let mut run = Run {
            s: self,
            now,
            settings,
            effects: Vec::new(),
            over: false,
        };
        run.take(event);
        run.decide();
        run.s.sends_by_itself = run.sends_by_itself();
        ((!run.over).then_some(run.s), run.effects)
    }
}

/// One step in progress.
struct Run<'a, L> {
    s: Editing<L>,
    now: Millis,
    settings: &'a Settings,
    effects: Vec<Effect<L>>,
    over: bool,
}

impl<L: Clone + PartialEq> Run<'_, L> {
    fn take(&mut self, event: Event<L>) {
        match event {
            Event::Opened(_) => {}
            Event::CopyTouched => self.wait_for_quiet(),
            Event::QuietPeriodOver { timer } => self.quiet_period_over(timer),
            Event::CopyRead { read, answer } => self.copy_read(read, answer),
            Event::UploadProgressed { upload, done, total } => {
                if let Lane::Uploading(going) = &mut self.s.lane
                    && going.ticket == upload
                {
                    (going.done, going.total) = (done, total);
                }
            }
            Event::TimeWentBy => self.end_if_stale(),
            Event::LookNow if self.s.has_unsent() => {}
            Event::LookNow => {
                self.look();
            }
            Event::EndIfSaved => self.end_if_saved(),
            Event::UploadEnded { upload, answer } => self.upload_ended(upload, answer),
            Event::ServerChecked { check, answer } => self.server_checked(check, answer),
            Event::CopyReloaded { reload, answer } => self.copy_reloaded(reload, answer),
            Event::EndAnswered { end, answer } => self.end_answered(end, answer),
            Event::ServerBack => {
                if let Some(job) = self.take_waiting() {
                    self.start(job);
                }
            }
            Event::AnotherPlace(there) => self.another_place(there),
            Event::OriginalGone => {
                if self.s.kept.original == OriginalState::Kept {
                    self.s.kept.original = OriginalState::Gone;
                }
            }
            Event::Reopened {
                listed,
                bytes,
                server,
                log_entry,
            } => self.reopened(listed, bytes, server, log_entry),
            Event::UndoneElsewhere {
                look,
                holds,
                next_entry,
            } if holds == self.s.kept.first => self.undone_elsewhere(look, next_entry),
            Event::UndoneElsewhere { .. } => {}
            Event::PutBackOver(shown) => {
                self.s.kept.listing = Listing::Listed;
                self.put_back_asked(Some(shown));
            }
            Event::PlaceSeen(place) => self.s.kept.place = Some(place),
            Event::SettingsChanged => self.auto_may_be_off(),
            Event::Acted(action) => self.act(action),
            Event::Quitting(QuitAnswer::UploadAndQuit) => {
                if self.s.may_have_unsent() {
                    self.upload_now();
                }
            }
            Event::Quitting(QuitAnswer::KeepForLater) => self.keep_for_later(),
        }
    }

    fn sends_by_itself(&self) -> bool {
        self.s.goal == Goal::KeepEditing && self.s.hold.is_none() && self.s.auto(self.settings)
    }

    /// Starts what the facts call for, when nothing is going on. After every event.
    fn decide(&mut self) {
        if self.over || self.s.lane != Lane::Idle {
            return;
        }
        let s = &self.s;
        match s.goal {
            Goal::StopAndTrash(Doomed::Asked(_)) => {}
            Goal::StopAndTrash(Doomed::This(edit)) => self.end(EndHow::TrashEdit { edit: Some(edit) }),
            Goal::StopAndTrash(Doomed::Unreadable) => self.end(EndHow::TrashEdit { edit: None }),
            Goal::StopOnceSaved if s.is_dirty() => self.start(Job::BY_PERSON),
            // ❗ Waits for the quiet period's own read. One started here is answered before the timer's message is
            // read, and with nothing new in the copy it would start the next one, for good.
            Goal::StopOnceSaved if s.settling.is_some() || s.noticing.is_some() => {}
            Goal::StopOnceSaved => self.end(EndHow::OnlyIfSaved),
            // A running quiet period comes first: its end decides again, with the newer save.
            Goal::KeepEditing if s.is_dirty() && s.hold.is_none() && s.settling.is_none() && s.auto(self.settings) => {
                self.start(Job::Edit {
                    by: By::Auto,
                    agreed: None,
                });
            }
            Goal::KeepEditing => {}
        }
    }

    // ── The working copy ────────────────────────────────────────────────────────────────────────

    fn wait_for_quiet(&mut self) {
        let timer = self.s.ticket();
        let since = self.s.settling.map_or(self.now, |settling| settling.since);
        self.s.settling = Some(Settling { timer, since });
        let waited = Duration::from_millis(self.now.0.saturating_sub(since.0));
        self.effects.push(Effect::ArmTimer {
            timer,
            after: self.settings.quiet_period.min(LONGEST_SETTLING.saturating_sub(waited)),
        });
    }

    fn quiet_period_over(&mut self, timer: Ticket) {
        if self.s.settling.is_none_or(|settling| settling.timer != timer) {
            return;
        }
        self.s.settling = None;
        if self.s.lane == Lane::Idle && self.sends_by_itself() {
            // One read for both: is it a save, and the snapshot to send if it is.
            self.start(Job::Edit {
                by: By::Auto,
                agreed: None,
            });
        } else {
            self.look();
        }
    }

    /// Reads the working copy, to know what it holds.
    pub(super) fn look(&mut self) -> Ticket {
        let read = self.s.ticket();
        self.s.noticing = Some(Noticing { read, keeps: false });
        self.effects.push(Effect::ReadCopy { read, keep: false });
        read
    }

    fn copy_read(&mut self, read: Ticket, answer: ReadAnswer) {
        if let Lane::Preparing { read: wanted, .. } = &self.s.lane
            && *wanted == read
        {
            let Lane::Preparing { job, .. } = std::mem::replace(&mut self.s.lane, Lane::Idle) else {
                return;
            };
            match answer {
                ReadAnswer::Holds { hash, bytes } => self.prepared(read, job, hash, bytes),
                ReadAnswer::Trouble(trouble) => self.cant_read(trouble),
            }
            return;
        }
        let noticing = self.s.noticing.take_if(|noticing| noticing.read == read);
        if noticing.is_none_or(|noticing| noticing.keeps) && matches!(answer, ReadAnswer::Holds { .. }) {
            // Nobody waits for this read's snapshot any more, if it made one.
            self.effects.push(Effect::DropSnapshot { snapshot: read });
        }
        if self.s.goal == Goal::StopAndTrash(Doomed::Asked(read)) {
            let ReadAnswer::Holds { hash, .. } = answer else {
                self.s.goal = Goal::StopAndTrash(Doomed::Unreadable);
                return;
            };
            self.s.goal = Goal::StopAndTrash(Doomed::This(hash));
        }
        match answer {
            ReadAnswer::Holds { hash, .. } => {
                if read > self.s.seen {
                    self.s.seen = read;
                    self.notice(hash);
                }
            }
            ReadAnswer::Trouble(trouble) => {
                if self.s.lane == Lane::Idle && read > self.s.seen {
                    self.cant_read(trouble);
                }
            }
        }
    }

    fn cant_read(&mut self, trouble: CopyTrouble) {
        let is_known = self.s.kept.listing == Listing::Listed;
        if trouble == CopyTrouble::Missing && !is_known && !self.s.is_dirty() {
            // Deleted before it ever held a save, and the person never saw the session: nothing to say.
            return;
        }
        self.refuse(Refusal::Copy(trouble));
    }

    /// The working copy holds `hash`. Returns whether that's news, which makes it a save.
    fn see(&mut self, hash: ContentHash) -> bool {
        let is_save = hash != self.s.copy;
        if is_save {
            self.s.copy = hash;
            self.s.kept.saves = self.s.kept.saves.saturating_add(1);
            self.s.kept.listing = Listing::Listed;
            self.s.hold = None;
            self.s.is_empty_meant = false;
        }
        if !self.s.is_dirty() {
            self.s.kept.saves = 0;
        }
        is_save
    }

    /// [`Self::see`], and what a save does to the thing that's going on.
    fn notice(&mut self, hash: ContentHash) {
        let is_save = self.see(hash);
        let is_dirty = self.s.is_dirty();
        match &mut self.s.lane {
            // ❗ Not for an emptied file: what's on its way is the last good save.
            Lane::Uploading(upload)
                if upload.job.is_auto() && upload.cancel.is_none() && upload.hash != hash && !hash.is_of_nothing() =>
            {
                upload.cancel = Some(CancelWhy::NewerSave);
                self.effects.push(Effect::CancelUpload { upload: upload.ticket });
            }
            // Readable again, whatever it holds.
            Lane::Refused(Refusal::Copy(_)) => self.s.lane = Lane::Idle,
            Lane::Refused(_) if is_save => self.s.lane = Lane::Idle,
            Lane::Waiting {
                job: Job::Edit { agreed: None, .. },
                ..
            } if !is_dirty => self.s.lane = Lane::Idle,
            _ => {}
        }
    }

    // ── Getting something onto the server ───────────────────────────────────────────────────────

    fn start(&mut self, job: Job<L>) {
        if matches!(job, Job::PutBack { .. }) {
            let upload = self.s.ticket();
            self.upload(upload, job, self.s.kept.first, 0);
            return;
        }
        if !job.is_auto() {
            self.s.hold = None;
        }
        let read = self.s.ticket();
        self.s.lane = Lane::Preparing { read, job };
        self.effects.push(Effect::ReadCopy { read, keep: true });
    }

    /// The snapshot for `job` is there, holding `hash`.
    fn prepared(&mut self, snapshot: Ticket, job: Job<L>, hash: ContentHash, bytes: u64) {
        // A newer read may have answered first; then this one is what we send, not what the copy holds.
        if snapshot > self.s.seen {
            self.s.seen = snapshot;
            self.see(hash);
        }
        let is_known = hash == self.s.kept.synced.hash && self.s.kept.is_sure();
        if is_known && matches!(job, Job::Edit { agreed: None, .. }) {
            // A touch that changed nothing.
            self.effects.push(Effect::DropSnapshot { snapshot });
            return;
        }
        let empties = hash.is_of_nothing() && !self.s.kept.synced.hash.is_of_nothing();
        if empties && !self.s.is_empty_meant && matches!(job, Job::Edit { .. }) {
            self.effects.push(Effect::DropSnapshot { snapshot });
            self.effects.push(Effect::Notify(Notice::Emptied));
            self.keep_unsent();
            self.s.hold = Some(Hold::Emptied);
            return;
        }
        self.upload(snapshot, job, hash, bytes);
    }

    /// The person says to send it, and if it's an emptied file, they were told.
    pub(super) fn sends_what_they_saw(&mut self) {
        let reason = UnsentReason::Emptied;
        self.s.is_empty_meant |= matches!(self.s.status(), Status::Unsent { reason: shown, .. } if shown == reason);
        self.s.hold = None;
    }

    fn upload(&mut self, ticket: Ticket, job: Job<L>, hash: ContentHash, bytes: u64) {
        let kept = &mut self.s.kept;
        kept.listing = Listing::Listed; // an upload can end in a question
        let look = |agreed: &Option<L>| agreed.clone().unwrap_or_else(|| kept.synced.look.clone());
        let (source, target) = match &job {
            Job::Edit { agreed, .. } => (UploadSource::Snapshot(ticket), UploadTarget::Over(look(agreed))),
            Job::EditAsNewFile => (UploadSource::Snapshot(ticket), UploadTarget::NewFile),
            Job::PutBack { agreed, .. } => (
                UploadSource::Original(kept.log_entry.clone()),
                UploadTarget::Over(look(agreed)),
            ),
        };
        let tried_before = kept.maybe_landed.contains(&hash);
        // A new file can't be mistaken for a change of this one.
        if !tried_before && !matches!(job, Job::EditAsNewFile) {
            if kept.maybe_landed.len() == MAYBE_LANDED_KEPT {
                kept.maybe_landed.remove(0);
            }
            kept.maybe_landed.push(hash);
        }
        self.s.lane = Lane::Uploading(Upload {
            ticket,
            job,
            hash,
            saves: self.s.kept.saves,
            done: 0,
            total: bytes,
            tried_before,
            cancel: None,
            then: None,
        });
        self.effects.push(Effect::StartUpload {
            upload: ticket,
            source,
            target,
        });
    }

    fn upload_ended(&mut self, ticket: Ticket, answer: UploadAnswer<L>) {
        if !matches!(&self.s.lane, Lane::Uploading(upload) if upload.ticket == ticket) {
            return;
        }
        let Lane::Uploading(upload) = std::mem::replace(&mut self.s.lane, Lane::Idle) else {
            return;
        };
        let landed = matches!(answer, UploadAnswer::Landed { .. } | UploadAnswer::LandedBeside { .. });
        // The copy lost it since, so the snapshot stays until the session ends, or a launch finds it.
        let is_last_good = !landed && self.s.copy.is_of_nothing() && !upload.hash.is_of_nothing();
        if !matches!(upload.job, Job::PutBack { .. }) && !is_last_good {
            self.effects.push(Effect::DropSnapshot { snapshot: ticket });
        }
        if !landed && !matches!(answer, UploadAnswer::ServerAway) {
            self.did_not_land(&upload);
        }
        // Someone waiting on the answer goes first; a conflict or a dropped connection shows up again
        // in whatever they start.
        let was_called_off = matches!(answer, UploadAnswer::Canceled) && upload.cancel.is_none();
        // "Upload what's newer after it" went with it. Anything else they asked for still goes.
        let then = upload.then.filter(|then| !was_called_off || *then != Then::UploadNow);
        let is_moved_on = then.is_some() || self.s.is_trashing();
        match answer {
            UploadAnswer::Landed {
                look,
                owner_changed,
                attributes_unsure,
                next_entry,
            } => {
                if let Some(next) = next_entry {
                    self.move_to_entry(next);
                }
                self.s.kept.attributes_unsure |= attributes_unsure;
                self.landed(upload, look, owner_changed);
            }
            UploadAnswer::LandedBeside {
                file,
                log_entry,
                look,
                owner_changed,
                attributes_unsure,
            } => {
                self.follow_new_file(file, log_entry, upload.hash);
                self.s.kept.attributes_unsure = attributes_unsure;
                self.landed(upload, look, owner_changed);
            }
            UploadAnswer::Canceled if upload.cancel == Some(CancelWhy::NewerSave) => self.interrupted(),
            // Not by us, so the person did, in the queue window. Sending it again by itself would undo that.
            UploadAnswer::Canceled if was_called_off => self.keep_unsent(),
            UploadAnswer::Canceled => {}
            _ if is_moved_on => {}
            UploadAnswer::OriginalChanged { server } => self.original_changed(upload, server),
            UploadAnswer::ServerAway => self.wait_for_server(upload.job),
            UploadAnswer::Refused(why) => self.refuse(why),
            UploadAnswer::SourceGone if matches!(upload.job, Job::PutBack { .. }) => {
                self.s.kept.original = OriginalState::Gone;
            }
            UploadAnswer::SourceGone => self.refuse(Refusal::Copy(CopyTrouble::Unreadable)),
        }
        if let Some(then) = then
            && self.s.lane == Lane::Idle
        {
            self.go_on(then);
        }
    }

    fn go_on(&mut self, then: Then) {
        match then {
            Then::UploadNow if self.s.may_have_unsent() => self.start(Job::BY_PERSON),
            Then::UploadNow => {}
            Then::PutBack { copy } => self.put_back(None, copy),
            Then::KeepForLater => {
                self.s.hold = Some(Hold::Later);
                if self.s.goal == Goal::StopOnceSaved && self.s.is_dirty() {
                    // Asked before the edit was undone, and "upload first" would bring it back.
                    self.s.goal = Goal::KeepEditing;
                }
            }
        }
    }

    /// The server certainly doesn't have it from this upload.
    fn did_not_land(&mut self, upload: &Upload<L>) {
        if !upload.tried_before {
            self.s.kept.maybe_landed.retain(|hash| *hash != upload.hash);
        }
    }

    fn landed(&mut self, upload: Upload<L>, look: L, owner_changed: bool) {
        self.in_sync(look, upload.hash);
        self.s.interruptions = 0;
        self.s.kept.owner_changed |= owner_changed;
        self.s.kept.saved_at = Some(self.now);
        if self.s.is_dirty() {
            self.s.kept.saves = self.s.kept.saves.saturating_sub(upload.saves).max(1);
        }
        if let Job::PutBack { copy, .. } = upload.job
            && !self.s.is_trashing()
        {
            self.bring_back_original(copy);
        }
    }

    /// The server holds `hash` for certain, and looks like `look`.
    fn in_sync(&mut self, look: L, hash: ContentHash) {
        self.s.kept.synced = Synced { look, hash };
        self.s.kept.maybe_landed.clear();
        self.s.kept.taking_servers = false;
        if !self.s.is_dirty() {
            self.s.kept.saves = 0;
        }
    }

    /// The edit landed as a new file: the session edits that one from here on.
    fn follow_new_file(&mut self, file: RemoteFile, log_entry: LogEntryId, hash: ContentHash) {
        self.let_go_of_original();
        let kept = &mut self.s.kept;
        kept.file = file;
        kept.log_entry = log_entry;
        kept.first = hash;
        kept.original = OriginalState::Gone;
        kept.owner_changed = false;
        kept.attributes_unsure = false;
    }

    fn interrupted(&mut self) {
        self.s.interruptions += 1;
        if self.s.interruptions >= INTERRUPTIONS_BEFORE_MANUAL {
            self.s.interruptions = 0;
            self.s.kept.auto_upload = Some(false);
            self.s.kept.turned_manual = true;
            self.effects.push(Effect::Notify(Notice::SwitchedToManual));
        }
    }

    fn original_changed(&mut self, upload: Upload<L>, server: L) {
        if self.s.kept.is_sure() {
            self.conflict(upload.ticket, server, upload.job.about());
            return;
        }
        let check = self.s.ticket();
        self.s.lane = Lane::Checking {
            check,
            job: upload.job,
            met: upload.ticket,
            server,
        };
        self.effects.push(Effect::CheckServer { check });
    }

    fn server_checked(&mut self, ticket: Ticket, answer: ServerCheck<L>) {
        if !matches!(&self.s.lane, Lane::Checking { check, .. } if *check == ticket) {
            return;
        }
        let Lane::Checking { job, met, server, .. } = std::mem::replace(&mut self.s.lane, Lane::Idle) else {
            return;
        };
        if self.s.is_trashing() {
            return;
        }
        let (look, hash) = match answer {
            ServerCheck::Holds { look, hash } => (look, hash),
            ServerCheck::ServerAway => return self.wait_for_server(job),
            // Can't tell, so it's the person's call.
            ServerCheck::Unreadable => return self.conflict(met, server, job.about()),
        };
        let kept = &self.s.kept;
        let is_ours = kept.maybe_landed.contains(&hash) || hash == kept.synced.hash || hash == self.s.copy;
        if !is_ours {
            // What we sent may still have landed and been replaced since, so it stays unsaved in our books.
            return self.conflict(met, look, job.about());
        }
        if hash != kept.synced.hash {
            self.s.kept.saved_at = Some(self.now);
        }
        self.in_sync(look, hash);
        match job {
            Job::PutBack { copy, .. } if hash == self.s.kept.first => self.bring_back_original(copy),
            Job::PutBack { copy, .. } => self.start(Job::PutBack { agreed: None, copy }),
            Job::Edit { by, .. } if self.s.is_dirty() => self.start(Job::Edit { by, agreed: None }),
            Job::Edit { .. } | Job::EditAsNewFile => {}
        }
    }

    fn conflict(&mut self, met: Ticket, server: L, about: About) {
        self.s.goal = Goal::KeepEditing;
        self.s.lane = Lane::Conflict { met, server, about };
        self.effects.push(Effect::Notify(Notice::Conflict));
    }

    fn refuse(&mut self, why: Refusal) {
        self.s.goal = Goal::KeepEditing;
        self.s.kept.listing = Listing::Listed; // what the notification is about
        self.s.lane = Lane::Refused(why);
        self.effects.push(Effect::Notify(Notice::Refused(why)));
    }

    fn wait_for_server(&mut self, job: Job<L>) {
        self.s.lane = Lane::Waiting { job, other: None };
        self.effects.push(Effect::AwaitServer);
        self.auto_may_be_off();
    }

    /// Something else answers where the server was, or nobody does any more.
    fn another_place(&mut self, there: Option<PlaceLook>) {
        let Lane::Waiting { other, .. } = &self.s.lane else {
            return;
        };
        if other.as_ref().map(|other| &other.look) == there.as_ref() {
            return;
        }
        let there = there.map(|look| OtherPlace {
            seen: self.s.ticket(),
            look,
        });
        if let Lane::Waiting { other, .. } = &mut self.s.lane {
            let is_news = other.is_none() && there.is_some();
            *other = there;
            if is_news {
                self.effects.push(Effect::Notify(Notice::Unrecognized));
            }
        }
    }

    /// A person says that what they were shown is their server. ❗ That very look, ❌ never whatever answers
    /// by now; the file there still has to be the one last read or written.
    fn accept_place(&mut self, shown: Ticket) {
        let Lane::Waiting { other: Some(other), .. } = &self.s.lane else {
            return;
        };
        if other.seen != shown {
            return;
        }
        self.s.kept.place = Some(other.look.clone());
        self.upload_now();
    }

    /// Gives up what's going on for something that comes first. ❌ Never an upload: that one answers.
    fn clear_lane(&mut self) {
        if let Lane::Preparing { read, .. } = self.s.lane
            && self.s.noticing.is_none_or(|noticing| noticing.read < read)
        {
            // Its answer still says whether there's a save. A newer read's says it better.
            self.s.noticing = Some(Noticing { read, keeps: true });
        }
        self.s.lane = Lane::Idle;
    }

    fn take_waiting(&mut self) -> Option<Job<L>> {
        if !matches!(self.s.lane, Lane::Waiting { .. }) {
            return None;
        }
        match std::mem::replace(&mut self.s.lane, Lane::Idle) {
            Lane::Waiting { job, .. } => Some(job),
            _ => None,
        }
    }

    /// An automatic upload that waits for the server has nothing to wait for once the file is manual.
    fn auto_may_be_off(&mut self) {
        let waits = matches!(&self.s.lane, Lane::Waiting { job, .. } if job.is_auto());
        if waits && !self.s.auto(self.settings) {
            self.s.lane = Lane::Idle;
        }
    }

    // ── The person ──────────────────────────────────────────────────────────────────────────────

    fn act(&mut self, action: Action) {
        if !matches!(action, Action::Stop(_)) {
            // Whatever comes of it has to show.
            self.s.kept.listing = Listing::Listed;
        }
        match action {
            Action::UploadNow => {
                self.sends_what_they_saw();
                self.upload_now();
            }
            Action::SetAutoUpload(on) => {
                self.s.kept.auto_upload = Some(on);
                self.s.kept.turned_manual = false;
                if on {
                    self.s.interruptions = 0;
                    self.s.hold = None;
                }
                self.auto_may_be_off();
            }
            Action::ResolveConflict { conflict, answer } => self.resolve(conflict, answer),
            Action::AcceptPlace { place } => self.accept_place(place),
            Action::SaveAsNewFile => {
                if let Lane::Refused(Refusal::Gone | Refusal::AccessWouldChange) = self.s.lane {
                    self.start(Job::EditAsNewFile);
                }
            }
            Action::PutBackOriginal => self.put_back_asked(None),
            Action::Stop(how) => self.stop(how),
        }
    }

    fn upload_now(&mut self) {
        self.s.hold = None;
        if let Some(mut job) = self.take_waiting() {
            job.promote();
            return self.start(job);
        }
        let has_newer = self.s.settling.is_some() || self.s.noticing.is_some();
        let copy = self.s.copy;
        match &mut self.s.lane {
            Lane::Preparing { job, .. } | Lane::Checking { job, .. } => job.promote(),
            Lane::Uploading(upload) if matches!(upload.job, Job::Edit { .. }) => {
                if upload.cancel.is_none() {
                    upload.job.promote();
                }
                if upload.cancel.is_some() || has_newer || upload.hash != copy {
                    upload.then = Some(Then::UploadNow);
                }
            }
            Lane::Uploading(_) | Lane::Reloading { .. } | Lane::Ending { .. } => {}
            Lane::Idle | Lane::Waiting { .. } | Lane::Conflict { .. } | Lane::Refused(_) => {
                self.start(Job::BY_PERSON);
            }
        }
    }

    fn resolve(&mut self, conflict: Ticket, answer: ConflictAnswer) {
        let Lane::Conflict { met, server, about } = &self.s.lane else {
            return;
        };
        if *met != conflict {
            return;
        }
        let (server, about) = (server.clone(), *about);
        match (answer, about) {
            (ConflictAnswer::SaveMineAsCopy, About::Edit) => self.start(Job::EditAsNewFile),
            (ConflictAnswer::ReplaceServers, About::Edit) => self.start(Job::Edit {
                by: By::Person,
                agreed: Some(server),
            }),
            // Whatever was saved since they asked for the original, this answer says nothing of it.
            (ConflictAnswer::ReplaceServers, About::PutBack { copy }) => self.put_back(Some(server), copy),
            (ConflictAnswer::UseServers, _) => {
                let met = conflict;
                let instead_of = self.s.copy;
                self.reload(ReloadFrom::Server, instead_of, ReloadFor::Answer { met, server, about });
            }
            (ConflictAnswer::DropPutBack, About::PutBack { .. }) => self.s.lane = Lane::Idle,
            (ConflictAnswer::SaveMineAsCopy, About::PutBack { .. }) | (ConflictAnswer::DropPutBack, About::Edit) => {}
        }
    }

    fn put_back_asked(&mut self, agreed: Option<L>) {
        let copy = self.s.copy;
        match &mut self.s.lane {
            Lane::Reloading { .. } | Lane::Ending { .. } => {}
            Lane::Uploading(upload) => {
                if let Job::PutBack { copy: asked, .. } = &mut upload.job {
                    *asked = copy; // asked again, about what's there now
                    return;
                }
                if self.s.kept.original != OriginalState::Kept {
                    return;
                }
                upload.then = Some(Then::PutBack { copy });
                if upload.job.is_auto() && upload.cancel.is_none() {
                    upload.cancel = Some(CancelWhy::Asked);
                    self.effects.push(Effect::CancelUpload { upload: upload.ticket });
                }
            }
            _ if self.s.kept.original == OriginalState::Kept => {
                self.clear_lane();
                self.put_back(agreed, copy);
            }
            _ => {}
        }
    }

    fn put_back(&mut self, agreed: Option<L>, copy: ContentHash) {
        let kept = &self.s.kept;
        if kept.original != OriginalState::Kept {
            return;
        }
        if agreed.is_none() && kept.is_undone() {
            // The server never had anything else from us, so only the working copy goes back.
            self.bring_back_original(copy);
        } else {
            self.start(Job::PutBack { agreed, copy });
        }
    }

    fn keep_for_later(&mut self) {
        self.s.goal = Goal::KeepEditing;
        match &mut self.s.lane {
            Lane::Uploading(upload) => {
                upload.then = Some(Then::KeepForLater);
                if upload.cancel.is_none() {
                    upload.cancel = Some(CancelWhy::Asked);
                    self.effects.push(Effect::CancelUpload { upload: upload.ticket });
                }
            }
            Lane::Preparing { .. } | Lane::Checking { .. } | Lane::Idle => {
                self.clear_lane();
                self.s.hold = Some(Hold::Later);
            }
            _ => {}
        }
    }
}
