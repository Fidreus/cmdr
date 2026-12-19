//! What an agent's move that RENAMES would carry along whole (#1993 M8b1).
//!
//! A copy, and a move that copies (across volumes or filesystems), leave a protected entry out
//! and count it (`host::ProtectedEntries`). A rename moves a folder in one call and can't leave a
//! child behind, so a folder holding `.env`, `.ssh`, a key, or a browser profile would arrive
//! whole in a synced or shared place, and one merging into a repo would land its hooks. So before
//! an agent's rename (the native same-filesystem engine, `transfer/move_op/same_fs.rs`, and the
//! same-volume engine, `transfer/volume/move_same.rs`) the engine walks every folder source with
//! the hook, both questions per entry (protected where it sits, protected or autostart where it
//! would land), and refuses `HoldsProtected` on the first hit, after admission and before
//! anything moved. Only a person's yes to a question that named that kind of ground lets it
//! through (`StartAnswers::carries_protected`, `StartAnswers::lands_protected`). The agent tools
//! ask the same walk at plan time ([`crate::Operations::protected_a_move_carries`]) so the
//! question can say so.
//!
//! A link inside the tree is a leaf, judged by its name and never entered: a rename carries it as
//! the link. A folder that can't be read fails closed (the walk's error), since a rename would
//! carry whatever it holds.

use std::path::{Path, PathBuf};

use cmdr_fs::app_path::{AppPath, AppPathBuf, PathArithmetic};
use cmdr_fs::volume::Volume;

use crate::host::ProtectedEntries;
use crate::transfer::volume::{ListedName, failed_path_text, listed_path};
use crate::types::{StartAnswers, WriteOperationError};

/// A protected entry a renaming move would carry, as the engine spells its path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CarriedProtected {
    /// An entry under a source that's protected where it sits (credentials, a profile, Cmdr's
    /// data): its source path.
    Holds(String),
    /// An entry that would land in protected or autostart ground (a repository's hooks): its
    /// landing path.
    LandsIn(String),
}

impl CarriedProtected {
    /// The path the refusal names.
    #[must_use]
    pub fn path(&self) -> &str {
        match self {
            Self::Holds(path) | Self::LandsIn(path) => path,
        }
    }

    /// The engine's refusal for it.
    pub(crate) fn refusal(self) -> WriteOperationError {
        match self {
            Self::Holds(path) | Self::LandsIn(path) => WriteOperationError::HoldsProtected { path },
        }
    }
}

/// Which of the two questions a walk asks: the ground a person already agreed to isn't asked.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Judge {
    /// Ask whether an entry is protected where it sits.
    pub(crate) sources: bool,
    /// Ask whether an entry would land in protected or autostart ground.
    pub(crate) landings: bool,
}

impl Judge {
    /// Both questions: what a plan asks, so the question can name each kind.
    pub(crate) const BOTH: Self = Self {
        sources: true,
        landings: true,
    };

    /// What an operation started with `answers` still has to ask before a rename: `None` when a
    /// person agreed to both kinds of ground (or it's a person's own operation).
    pub(crate) fn before_a_rename(answers: Option<StartAnswers>) -> Option<Self> {
        let answers = answers?;
        let judge = Self {
            sources: !answers.carries_protected,
            landings: !answers.lands_protected,
        };
        (judge.sources || judge.landings).then_some(judge)
    }
}

/// What a walk found: the first entry of each kind it was asked about.
// DEFAULT-OK: the zero value is a walk that hasn't met a protected entry yet, which is where
// every walk starts.
#[derive(Default)]
struct Found {
    holds: Option<String>,
    lands_in: Option<String>,
}

impl Found {
    fn done(&self, judge: Judge) -> bool {
        (!judge.sources || self.holds.is_some()) && (!judge.landings || self.lands_in.is_some())
    }

    fn into_vec(self) -> Vec<CarriedProtected> {
        let holds = self.holds.map(CarriedProtected::Holds);
        let lands = self.lands_in.map(CarriedProtected::LandsIn);
        holds.into_iter().chain(lands).collect()
    }
}

/// The first entry of each kind `judge` asks about under any of `sources` (native paths, each
/// landing at `destination/<its name>`), walking folders only and never entering a link. `Err` is
/// a folder that couldn't be listed, or a cancel.
pub(crate) fn carried_local(
    protected: &dyn ProtectedEntries,
    judge: Judge,
    sources: &[PathBuf],
    destination: &Path,
    is_cancelled: &dyn Fn() -> bool,
) -> Result<Vec<CarriedProtected>, WriteOperationError> {
    let mut stack: Vec<(PathBuf, PathBuf)> = sources
        .iter()
        .filter(|source| std::fs::symlink_metadata(source).is_ok_and(|meta| meta.is_dir()))
        .filter_map(|source| {
            let name = source.file_name()?;
            // allowed-std-join: the local move's native destination and a source's own name
            Some((source.clone(), destination.join(name)))
        })
        .collect();
    let mut found = Found::default();
    while let Some((dir, lands)) = stack.pop() {
        if is_cancelled() {
            return Err(WriteOperationError::Cancelled {
                message: "Operation cancelled by user".into(),
            });
        }
        let unreadable = |e: std::io::Error| WriteOperationError::IoError {
            path: crate::wire_paths::engine_text(&dir),
            message: cmdr_fs::error_detail::ErrorDetail::from_io(&e),
        };
        for entry in cmdr_fs::dir_read::read_dir(&dir).map_err(unreadable)? {
            let entry = entry.map_err(unreadable)?;
            let is_folder = entry.file_type().map_err(unreadable)?.is_dir();
            // allowed-std-join: the walk's native folders and a name their listing gave
            let (child, landing) = (dir.join(entry.file_name()), lands.join(entry.file_name()));
            // A path with no app spelling can't be judged: it counts as protected (fail closed).
            let judged = |path: &Path, ask: &dyn Fn(&AppPath) -> bool| {
                crate::wire_paths::engine_app(path).map_or(true, |app| ask(&app))
            };
            let mut held = false;
            if judge.sources && found.holds.is_none() && judged(&child, &|app| protected.is_protected(app, is_folder)) {
                found.holds = Some(crate::wire_paths::engine_text(&child));
                held = true;
            }
            if judge.landings
                && found.lands_in.is_none()
                && judged(&landing, &|app| protected.lands_protected(app, is_folder))
            {
                found.lands_in = Some(crate::wire_paths::engine_text(&landing));
                held = true;
            }
            if found.done(judge) {
                return Ok(found.into_vec());
            }
            if is_folder && !held {
                stack.push((child, landing));
            }
        }
    }
    Ok(found.into_vec())
}

/// [`carried_local`] on a volume: `sources` and `destination` in its own spelling. A folder the
/// listing may hide a link as (a Samba share) is asked by its own stat
/// (`hidden_links::list_marking_hidden_links`), so the walk never enters one.
pub(crate) async fn carried_on(
    volume: &dyn Volume,
    protected: &dyn ProtectedEntries,
    judge: Judge,
    sources: &[AppPathBuf],
    destination: &AppPath,
) -> Result<Vec<CarriedProtected>, (AppPathBuf, cmdr_fs::volume::VolumeError)> {
    let under = |dir: &AppPath, name: &str| {
        ListedName::new(name)
            .map_err(cmdr_fs::volume::VolumeError::from)
            .and_then(|name| name.under(dir))
    };
    let mut stack: Vec<(AppPathBuf, AppPathBuf)> = Vec::new();
    for source in sources {
        let kind = volume.entry_kind(source).await.map_err(|e| (source.clone(), e))?;
        if kind != cmdr_fs::volume::EntryKind::Directory {
            continue;
        }
        let Some(name) = source.file_name() else { continue };
        let lands = under(destination, &name.wire()).map_err(|e| (source.clone(), e))?;
        stack.push((source.clone(), lands));
    }
    let mut found = Found::default();
    while let Some((dir, lands)) = stack.pop() {
        let entries = crate::hidden_links::list_marking_hidden_links(volume, &dir)
            .await
            .map_err(|e| (dir.clone(), e))?;
        for entry in &entries {
            let is_folder = entry.is_directory && !entry.is_symlink;
            let child = listed_path(entry).map_err(|e| (dir.clone(), e))?.into_owned();
            // A name the destination can't hold under the landing folder can't be judged there: it
            // counts as landing in protected ground (fail closed).
            let landing = under(&lands, &entry.name.wire()).ok();
            let mut held = false;
            if judge.sources && found.holds.is_none() && protected.is_protected(&child, is_folder) {
                found.holds = Some(failed_path_text(&child));
                held = true;
            }
            let lands_protected = landing
                .as_deref()
                .is_none_or(|landing| protected.lands_protected(landing, is_folder));
            if judge.landings && found.lands_in.is_none() && lands_protected {
                found.lands_in = Some(
                    landing
                        .as_deref()
                        .map_or_else(|| failed_path_text(&child), failed_path_text),
                );
                held = true;
            }
            if found.done(judge) {
                return Ok(found.into_vec());
            }
            if is_folder
                && !held
                && let Some(landing) = landing
            {
                stack.push((child, landing));
            }
        }
    }
    Ok(found.into_vec())
}

/// Why [`crate::Operations::protected_a_move_carries`] couldn't answer: nothing places an end,
/// or a folder couldn't be listed (`path`, as the engine spells it). Either way, the caller fails
/// closed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CarryUnchecked {
    /// The folder or source that couldn't be read, or the destination that couldn't be placed.
    pub path: String,
}

impl crate::Operations {
    /// The protected entries a move of `sources` into `dest_path` would carry along whole: the
    /// first one protected where it sits and the first one that would land in protected or
    /// autostart ground, at most one of each. Empty when it doesn't rename (it copies, and leaves
    /// such entries out), when nothing is protected under it, or when the host protects nothing.
    /// Asked by an agent's plan, so the question can name them; the engine walks again after
    /// admission and refuses what the person's yes didn't cover.
    pub async fn protected_a_move_carries(
        &self,
        source_volume_id: &str,
        sources: &[AppPathBuf],
        dest_volume_id: &str,
        dest_path: &str,
    ) -> Result<Vec<CarriedProtected>, CarryUnchecked> {
        let Some(protected) = self.host().protected_entries().cloned() else {
            return Ok(Vec::new());
        };
        let unplaced = |path: &str| CarryUnchecked { path: path.to_string() };
        let (source_volume, _) = self.one_source_volume(source_volume_id, sources).await.map_err(|_| {
            unplaced(
                &sources
                    .first()
                    .map_or_else(|| dest_path.to_string(), |source| failed_path_text(source)),
            )
        })?;
        let destination = self
            .resolve_destination(dest_volume_id, dest_path.to_string())
            .await
            .map_err(|_| unplaced(dest_path))?;
        let shape = self
            .move_shape(&source_volume, &destination.volume, sources, &destination.path)
            .await;
        if shape != crate::reversibility::TransferShape::MoveRenaming {
            return Ok(Vec::new());
        }
        #[cfg(not(target_family = "wasm"))]
        if let Some((src_root, _)) =
            crate::transfer::volume::native_roots(source_volume.as_ref(), destination.volume.as_ref())
        {
            let (natives, dest) = (
                crate::wire_paths::start_natives(sources).map_err(|_| unplaced(dest_path))?,
                crate::wire_paths::start_native_on(destination.volume.as_ref(), &destination.path)
                    .map_err(|_| unplaced(dest_path))?,
            );
            let natives: Vec<PathBuf> = natives
                .iter()
                .map(|path| crate::transfer::volume::on_local_root(&src_root, path))
                .collect();
            return self
                .host()
                .runtime()
                .spawn_blocking(move || carried_local(&*protected, Judge::BOTH, &natives, &dest, &|| false))
                .await
                .map_err(|_| unplaced(dest_path))?
                .map_err(|error| match error {
                    WriteOperationError::IoError { path, .. } => CarryUnchecked { path },
                    _ => unplaced(dest_path),
                });
        }
        let keys: Vec<AppPathBuf> = sources.iter().map(|path| crate::wire_paths::start_key(path)).collect();
        carried_on(
            source_volume.as_ref(),
            &*protected,
            Judge::BOTH,
            &keys,
            &crate::wire_paths::start_key(&destination.path),
        )
        .await
        .map_err(|(path, _)| unplaced(&failed_path_text(&path)))
    }
}
