//! The physical spelling of a walked entry: where its folder REALLY is, so the leave-out judges the
//! anchored rules there too.
//!
//! The rules are multi-part anchors (`.var/app/org.mozilla.firefox`), and the engine's walk spells
//! an entry's path as the caller named its source. A link above an anchor (`~/va` to `~/.var/app`)
//! hides a profile from every anchored rule on that spelling, so packing or copying it through the
//! link would carry the cookies out. The spelling here follows every link in the entry's FOLDER
//! (through `cmdr_fs::physical_walk`, the resolver every link-following gate shares) and keeps the
//! entry's own name: an entry is judged as the link it is, never followed.
//!
//! A folder's answer is cached for a moment, since a walk meets its entries one after another: one
//! resolve per folder, not per file. The window is short, so a link swapped between two operations
//! is seen by the next.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use cmdr_fs::ignore_poison::IgnorePoison as _;
use cmdr_fs::physical_walk::{resolve_physical, root_of, steps_of};

/// How long a folder's resolved place is trusted.
const FRESH_FOR: Duration = Duration::from_secs(2);
/// How many folders are remembered before the table starts over.
const MAX_FOLDERS: usize = 4_096;

/// A folder's resolved place and when it was resolved (`None`: nothing proved where it goes).
type Resolved = (Instant, Option<String>);

static FOLDERS: LazyLock<Mutex<HashMap<String, Resolved>>> = LazyLock::new(Mutex::default);

/// `path` (app text) with every link in its folder followed, or `None` when that is the spelling it
/// already has, or nothing proves where it goes (a scheme path, a vanished folder: the lexical
/// judgment stands).
pub(super) fn of_entry(path: &str) -> Option<String> {
    let super::Reach::Native(native) = super::reach(path) else {
        return None;
    };
    let (folder, name) = (native.parent()?, native.file_name()?);
    let real_folder = folder_place(folder)?;
    let real = Path::new(&real_folder).join(name);
    (real != native).then(|| crate::app_text::of_native(&real)).flatten()
}

fn folder_place(folder: &Path) -> Option<String> {
    let key = folder.to_string_lossy().into_owned();
    let now = Instant::now();
    if let Some((at, place)) = FOLDERS.lock_ignore_poison().get(&key)
        && now.duration_since(*at) < FRESH_FOR
    {
        return place.clone();
    }
    let place = resolve_physical(root_of(folder), steps_of(folder).collect(), &mut |_| Ok::<(), ()>(()))
        .ok()
        .map(|real| real.to_string_lossy().into_owned());
    let mut table = FOLDERS.lock_ignore_poison();
    if table.len() >= MAX_FOLDERS {
        table.clear();
    }
    table.insert(key, (now, place.clone()));
    place
}
