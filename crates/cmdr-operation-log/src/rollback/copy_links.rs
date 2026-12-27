//! Whether a link made since a copy leads one of its two ends to the other, so that a stat of
//! the original answers for the copy or the other way around (`DETAILS.md` § "A link made since
//! the copy").
//!
//! **Data-safety-critical.** Copy a big folder to another drive, delete it, and link its old
//! place to the copy: "the original" is then the copy itself, at the same size and date, and
//! the undo would delete the only bytes there are.
//!
//! ❗ A link's date only ever refuses. One moved into place keeps an old date, and a server's clock
//! isn't this computer's, so a link that looks older proves nothing: past one, the way has to lead
//! where it led when the copy ran ([`WaysThen`]), or the two ends have to be shown to be two files.
//! Else everything stays.

use std::collections::HashSet;
use std::time::Duration;

use cmdr_fs::app_path::{AppPath, AppPathBuf, PathArithmetic};
use cmdr_fs::entry::FileEntry;
use cmdr_fs::file_identity::{Follow, Sameness};
use cmdr_fs::staging::SYNC_SET_ASIDE_ROOT;
use cmdr_fs::volume::{BackendKind, EntryKind, Volume, VolumeError, VolumeId};

use super::super::store::RollbackUnit;
use super::super::types::SkipReason;
use super::runner::RollbackRunner;
use super::target::removal_target;
use super::ways::WaysThen;
use crate::rt::Instant;

/// How long a checked way holds. Short, since what was seen before a pause authorizes no delete,
/// and long enough that a big copy's undo asks a server once in a while, never per file.
const CHECKED_HOLDS: Duration = Duration::from_secs(5);

/// What one run remembers about the ways to a copy's two ends, and to where a move's items
/// came from.
pub(super) struct LinksSinceCopy {
    /// When the copy started, in Unix seconds.
    copied_at: i64,
    to_originals: Option<Checked>,
    to_copies: Option<Checked>,
    to_folders: Option<Checked>,
    to_homes: Option<Checked>,
    /// The folders the operation made, so far as the undo has read their rows.
    made: HashSet<AppPathBuf>,
    /// Where the folders the operation started with led then.
    ways: WaysThen,
}

/// The folder whose whole way was checked last. An operation's rows come folder by folder, so
/// most items ask nothing.
struct Checked {
    folder: AppPathBuf,
    at: Instant,
    /// How many folders from the top weren't asked about ([`Asking::unasked`]).
    unasked: usize,
    /// The newest link date that passed.
    passes: i64,
    /// The links met on the way below those, none of them newer by its date.
    links: Vec<AppPathBuf>,
}

/// What a way is checked by, beyond the links' own dates.
// DEFAULT-OK: every folder, by its date alone.
#[derive(Clone, Copy, Default)]
struct Asking<'a> {
    /// How many folders from the top need no question.
    unasked: usize,
    /// Who says when a link was last put where it is, on this computer's disks.
    placed: Option<&'a dyn RollbackRunner>,
}

impl LinksSinceCopy {
    pub(super) fn new(copied_at: i64, ways: WaysThen) -> Self {
        Self {
            ways,
            ..Self::since(copied_at)
        }
    }

    /// For the links alone, by `copied_at`.
    fn since(copied_at: i64) -> Self {
        Self {
            copied_at,
            to_originals: None,
            to_copies: None,
            to_folders: None,
            to_homes: None,
            made: HashSet::new(),
            ways: WaysThen::default(),
        }
    }

    /// These checks for what happened since `at` instead, where the ways led when the operation ran
    /// included.
    pub(super) fn lent_since(&mut self, at: i64) -> Self {
        Self::new(at, std::mem::take(&mut self.ways))
    }

    /// Gives back what [`Self::lent_since`] took.
    pub(super) fn take_back(&mut self, borrowed: Self) {
        self.ways = borrowed.ways;
    }

    /// `Ok` when `path` on `volume` is no link, and there's none on the way to it, however old, but
    /// for ones that lead where they led.
    ///
    /// For a file whose volume can't say which node it is: only the links tell then that the
    /// path doesn't lead to another file by now, and a link's date is a weak word for that. One
    /// moved into place keeps its old date, and a server's clock isn't this computer's.
    pub(super) async fn none_leads_elsewhere(
        &mut self,
        (volume_id, volume): (&VolumeId, &dyn Volume),
        path: &AppPath,
    ) -> Result<(), SkipReason> {
        let asking = self.past_those_that_lead((volume_id, volume), path).await;
        let any = Self::since(i64::MAX);
        let at_path = any.look_at(volume, path, SkipReason::Drift, asking).await?;
        let way = any
            .way_made_before(volume, path, None, SkipReason::Drift, asking)
            .await?;
        match at_path == Met::OlderLink || has_links(way.as_ref()) {
            true => Err(SkipReason::Drift),
            false => Ok(()),
        }
    }

    /// Asks about the folders on the way to `path`, but for those that lead where they led.
    async fn past_those_that_lead(&mut self, volume: (&VolumeId, &dyn Volume), path: &AppPath) -> Asking<'static> {
        Asking {
            unasked: self.ways.folders_that_lead(volume, path, CHECKED_HOLDS).await,
            placed: None,
        }
    }

    /// Notes a folder the operation made: a link there now is newer than the operation, whatever
    /// its date says (one moved into place keeps its own).
    pub(super) fn note_made(&mut self, folder: &AppPath) {
        self.made.insert(folder.to_owned());
    }

    /// When the copy started, in Unix seconds.
    pub(super) fn copied_at(&self) -> i64 {
        self.copied_at
    }

    /// Drops what's known, so the next item's ways are checked whole again. ❗ Before every
    /// retry: a way seen clear before a wait says nothing about what was linked during it.
    pub(super) fn forget(&mut self) {
        self.to_originals = None;
        self.to_copies = None;
        self.to_folders = None;
        self.to_homes = None;
        self.ways.forget();
    }

    /// `Ok` when `unit`'s two ends are the two files the copy left, so that the copy may go because
    /// the original is there.
    ///
    /// **The original's side** (`source`): a link made since the copy, on the way or at the
    /// original's place, is [`SkipReason::OriginalGone`]. An older one is how plenty of originals are
    /// reached (a home folder on another drive, a cloud folder), but it can have been moved there
    /// since, so the two ends then have to be two files ([`RollbackRunner::one_file`]). On this
    /// computer's disks they're held against each other without any link too: the copy can be back in
    /// the original's folder, with its own a link there.
    ///
    /// **The copy's side** (`dest`): `copy_is_known` when a node already told the copy from any other
    /// file. Without one, any link on the way may lead to a file that isn't the copy: a newer one is
    /// [`SkipReason::Drift`], and an older one can't be told. A link AT the copy's own place is fine:
    /// a removal takes the link, never what it leads to.
    ///
    /// On either side the folders that lead where they led ([`WaysThen`]) are no question.
    /// What can't be told is [`SkipReason::UnverifiablePrecondition`].
    pub(super) async fn keep_the_ends_apart(
        &mut self,
        runner: &dyn RollbackRunner,
        source: &dyn Volume,
        dest: &dyn Volume,
        unit: &RollbackUnit,
        copy_is_known: bool,
    ) -> Result<(), SkipReason> {
        let (copy_volume_id, copy) = removal_target(unit);
        let copy: &AppPath = copy;
        if !copy_is_known && can_lead_to(dest, dest) {
            let asking = self.past_those_that_lead((copy_volume_id, dest), copy).await;
            self.to_copies = self
                .way_made_before(dest, copy, self.to_copies.as_ref(), SkipReason::Drift, asking)
                .await?;
            if has_links(self.to_copies.as_ref()) {
                return Err(SkipReason::UnverifiablePrecondition);
            }
        }
        if !can_lead_to(source, source) {
            return Ok(());
        }
        let original: &AppPath = &unit.source_path;
        let gone = SkipReason::OriginalGone;
        // A server's link reaches this computer's disk only where the server shares it. The folders on
        // the way are asked about all the same, ❌ not each original, which would cost a request per file.
        let at_original = match can_lead_to(source, dest) {
            true => self.look_at(source, original, gone, Asking::default()).await?,
            false => Met::NoLink,
        };
        let asking = self
            .past_those_that_lead((&unit.source_volume_id, source), original)
            .await;
        self.to_originals = self
            .way_made_before(source, original, self.to_originals.as_ref(), gone, asking)
            .await?;
        let on_the_way = has_links(self.to_originals.as_ref());
        if at_original == Met::NoLink && !on_the_way {
            let on_the_disks = source.local_path().is_some() && dest.local_path().is_some();
            return match on_the_disks
                && runner.one_file((source, original), (dest, copy), Follow::Links).await == Sameness::Same
            {
                true => Err(gone),
                false => Ok(()),
            };
        }
        // A copied link is the link itself at both ends: the two may well lead to one place.
        let follow =
            match at_original == Met::OlderLink && matches!(dest.entry_kind(copy).await, Ok(EntryKind::Symlink)) {
                true if !on_the_way => return Ok(()),
                true => Follow::NotLinks,
                false => Follow::Links,
            };
        match runner.one_file((source, original), (dest, copy), follow).await {
            Sameness::Different => Ok(()),
            Sameness::Same => Err(gone),
            Sameness::Unknown => Err(SkipReason::UnverifiablePrecondition),
        }
    }

    /// `Ok` when the path at `folder` still leads to the folder the operation made there: a
    /// folder, with no link made since on the way to it. An empty folder says nothing else
    /// about itself, so without this one of the same name somewhere else would pass for it.
    ///
    /// The folders that lead where they led ([`WaysThen`]) are no question. Of any other link this
    /// computer's disks say when it was put there, which a move into place sets too. A server's says
    /// only its date, so there it keeps the folder.
    pub(super) async fn reach_the_folder_made(
        &mut self,
        runner: &dyn RollbackRunner,
        (volume_id, volume): (&VolumeId, &dyn Volume),
        folder: &AppPath,
    ) -> Result<(), SkipReason> {
        if !can_lead_to(volume, volume) {
            return Ok(());
        }
        match volume.entry_kind(folder).await {
            // The operation made a folder, so a link here is newer whatever its date says.
            Ok(EntryKind::Symlink) => return Err(SkipReason::Drift),
            Ok(_) | Err(VolumeError::NotFound(_)) => {}
            Err(_) => return Err(SkipReason::UnverifiablePrecondition),
        }
        let asking = Asking {
            placed: Some(runner),
            ..self.past_those_that_lead((volume_id, volume), folder).await
        };
        // As in `lead_home`, the very second of the start counts as after it.
        let mut since_the_start = Self::since(self.copied_at.saturating_sub(1));
        std::mem::swap(&mut since_the_start.made, &mut self.made);
        let way = since_the_start
            .way_made_before(volume, folder, self.to_folders.as_ref(), SkipReason::Drift, asking)
            .await;
        std::mem::swap(&mut since_the_start.made, &mut self.made);
        self.to_folders = way?;
        only_links_that_say_when(volume, self.to_folders.as_ref())
    }

    /// `Ok` when an item put back at `home` lands in the folder it left: no link made since the
    /// operation started stands on the way. One is [`SkipReason::RestoreTargetOccupied`], since it
    /// has the name of a folder the item needs. `from` is where the item is now, where that's on
    /// the same volume.
    ///
    /// The folders tell before any date does:
    /// - **One that leads where it led** ([`WaysThen`]) is no question.
    /// - **One that `from` lies in too** is no question. The item was found through it, so going
    ///   home through it stays where the item is.
    /// - **One a synchronize kept above the item it set aside** (`photos/one.jpg`, under its dated
    ///   folder) was a folder when the item left, since a walk goes through no link. So a link
    ///   there is newer, whatever its date or a server's clock says. ❌ Not for a person's own move,
    ///   which can go through a link: `Dropbox/x` moved to `backup/Dropbox/x` comes home.
    ///
    /// On this computer's disks any other link goes by its date and by when it was put there
    /// (`RollbackRunner::link_placed_at`): one moved into place keeps an older date. A server says
    /// only the date, so there any other link is [`SkipReason::UnverifiablePrecondition`]. ❗ The very
    /// second the operation started counts as newer: a synchronize's parts share one start, and the
    /// link that replaced a folder can land within it.
    pub(super) async fn lead_home(
        &mut self,
        runner: &dyn RollbackRunner,
        (volume_id, volume): (&VolumeId, &dyn Volume),
        home: &AppPath,
        from: Option<&AppPath>,
    ) -> Result<(), SkipReason> {
        if !can_lead_to(volume, volume) {
            return Ok(());
        }
        let shared = from.map_or(0, |from| shared_folders(from, home));
        let passes = if from.is_some_and(|from| set_aside_whole(from, home, shared)) {
            i64::MIN
        } else {
            self.copied_at.saturating_sub(1)
        };
        let led = self.past_those_that_lead((volume_id, volume), home).await;
        let asking = Asking {
            unasked: shared.max(led.unasked),
            placed: Some(runner),
        };
        self.to_homes = Self::since(passes)
            .way_made_before(
                volume,
                home,
                self.to_homes.as_ref(),
                SkipReason::RestoreTargetOccupied,
                asking,
            )
            .await?;
        only_links_that_say_when(volume, self.to_homes.as_ref())
    }

    /// Checks every folder above `path`, up to the volume's root, to the first one `asking` leaves
    /// out, or to one under `known`, and answers what's known now.
    async fn way_made_before(
        &self,
        volume: &dyn Volume,
        path: &AppPath,
        known: Option<&Checked>,
        newer: SkipReason,
        asking: Asking<'_>,
    ) -> Result<Option<Checked>, SkipReason> {
        let Some(folder) = path.parent() else {
            return Ok(None);
        };
        let mut seen_at = crate::rt::now();
        let known = known.filter(|known| {
            seen_at.duration_since(known.at) < CHECKED_HOLDS
                && known.unasked <= asking.unasked
                && known.passes <= self.copied_at
        });
        let mut links = Vec::new();
        let mut next = Some(folder);
        while let Some(above) = next.filter(|above| *above != volume.root() && above.names().count() > asking.unasked) {
            if let Some(known) = known.filter(|known| known.folder.starts_with(above)) {
                // As old as its oldest part.
                seen_at = known.at;
                links.extend(
                    known
                        .links
                        .iter()
                        .filter(|link| above.starts_with(link) && link.names().count() > asking.unasked)
                        .cloned(),
                );
                break;
            }
            if self.look_at(volume, above, newer, asking).await? == Met::OlderLink {
                links.push(above.to_owned());
            }
            next = above.parent();
        }
        Ok(Some(Checked {
            folder: folder.to_owned(),
            at: seen_at,
            unasked: asking.unasked,
            passes: self.copied_at,
            links,
        }))
    }

    /// What's at `path`, unless it's a link made since the copy (`newer`), or one that can't be told.
    async fn look_at(
        &self,
        volume: &dyn Volume,
        path: &AppPath,
        newer: SkipReason,
        asking: Asking<'_>,
    ) -> Result<Met, SkipReason> {
        match volume.entry_kind(path).await {
            Ok(EntryKind::Symlink) if self.made.contains(path) => return Err(newer),
            Ok(EntryKind::Symlink) => {}
            // What's below it answered, so a folder the volume has no row for is no link.
            Ok(_) | Err(VolumeError::NotFound(_)) => return Ok(Met::NoLink),
            Err(_) => return Err(SkipReason::UnverifiablePrecondition),
        }
        if let Some(runner) = asking.placed
            && volume.backend_kind() == BackendKind::Local
            && runner
                .link_placed_at(volume, path)
                .await
                .is_some_and(|placed| placed > self.copied_at)
        {
            return Err(newer);
        }
        match link_modified(volume, path).await {
            Ok(Some(made)) if made as i64 <= self.copied_at => Ok(Met::OlderLink),
            Ok(Some(_)) => Err(newer),
            Ok(None) | Err(_) => Err(SkipReason::UnverifiablePrecondition),
        }
    }
}

/// What a look at one place met, short of a link made since.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Met {
    NoLink,
    /// A link that by its date was there before. ❗ That alone proves nothing.
    OlderLink,
}

fn has_links(way: Option<&Checked>) -> bool {
    way.is_some_and(|way| !way.links.is_empty())
}

/// `Ok` when no link was met on `way`, or `volume` says of each when it was put there.
fn only_links_that_say_when(volume: &dyn Volume, way: Option<&Checked>) -> Result<(), SkipReason> {
    if has_links(way) && volume.backend_kind() != BackendKind::Local {
        return Err(SkipReason::UnverifiablePrecondition);
    }
    Ok(())
}

/// The date of the link at `path` itself. A disk's stat says it; a server's may answer for what
/// the link leads to (SFTP, SMB, NFS), so there the folder's listing does.
async fn link_modified(volume: &dyn Volume, path: &AppPath) -> Result<Option<u64>, VolumeError> {
    if volume.backend_kind() == BackendKind::Local {
        let link: FileEntry = volume.get_metadata(path).await?;
        return Ok(link.modified_at.filter(|_| link.is_symlink));
    }
    let Some(folder) = path.parent() else {
        return Ok(None);
    };
    let listed = volume.list_directory(folder, None).await?;
    let link = listed
        .iter()
        .find(|entry| entry.is_symlink && entry.path.as_app_path() == path);
    Ok(link.and_then(|link| link.modified_at))
}

/// How many folders above `home`, from the top, `from` lies in too.
fn shared_folders(from: &AppPath, home: &AppPath) -> usize {
    let (Some(from), Some(home)) = (from.parent(), home.parent()) else {
        return 0;
    };
    if !from.same_root(home) {
        return 0;
    }
    from.names().zip(home.names()).take_while(|(a, b)| a == b).count()
}

/// Whether a synchronize set `home` aside at `from`, below the `shared` folders of both, with every
/// folder above it kept.
fn set_aside_whole(from: &AppPath, home: &AppPath, shared: usize) -> bool {
    let mut below = from.names().skip(shared);
    if !below
        .next()
        .is_some_and(|name| name.eq_ignore_ascii_case(SYNC_SET_ASIDE_ROOT))
    {
        return false;
    }
    let (left, kept) = (below.count(), home.names().count() - shared);
    left > kept
        && from
            .names()
            .skip(shared + 1 + left - kept)
            .eq(home.names().skip(shared))
}

/// Whether a link on `from` could lead to something on `to` at all, so that an undo asks only
/// where it matters: a disk's link reaches anything mounted, a server's or a phone's only what's
/// on it, ❌ never this computer's disk, and the rest keep no links.
pub(super) fn can_lead_to(from: &dyn Volume, to: &dyn Volume) -> bool {
    match from.backend_kind() {
        BackendKind::Local => true,
        BackendKind::Smb | BackendKind::Sftp | BackendKind::Nfs | BackendKind::Adb => to.local_path().is_none(),
        BackendKind::Webdav
        | BackendKind::S3
        | BackendKind::Mtp
        | BackendKind::Archive
        | BackendKind::GitPortal
        | BackendKind::Restic
        | BackendKind::ShareList => false,
    }
}
