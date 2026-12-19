//! `LinkFollow` on a real filesystem: the Full Disk Access gate (a protected target is never
//! looked at, whatever route reaches it), the bound (a stalled link costs one budget, the rest
//! of the listing still resolves, no thread is leaked), and the unchanged answers (a link to a
//! folder is a folder; a link to a file or a broken one is not).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use cmdr_fs::testing::{TestDir, can_create_symlinks, symlink};

use super::{
    DETACHED_LIVE, Decide, MAX_DETACHED, ParentCache, STUCK, gated_is_dir_with, locked, run, stat_is_dir, test_mounts,
};

/// The stall cells share the process-wide helper, so they take turns (nextest gives each its own
/// process; plain `cargo test` threads would not).
static TAKE_TURNS: Mutex<()> = Mutex::new(());

const BUDGET: Duration = Duration::from_millis(150);

fn scratch_with_links() -> Option<TestDir> {
    if !can_create_symlinks() {
        return None;
    }
    let dir = TestDir::new("link_follow");
    std::fs::create_dir(dir.join("folder")).unwrap();
    std::fs::write(dir.join("file.txt"), "x").unwrap();
    symlink(dir.join("folder"), dir.join("to-folder")).unwrap();
    symlink(dir.join("file.txt"), dir.join("to-file")).unwrap();
    symlink(dir.join("gone"), dir.join("broken")).unwrap();
    Some(dir)
}

fn kinds(fda_pending: bool, links: &[PathBuf]) -> Vec<bool> {
    run(links.to_vec(), Decide::Real(fda_pending), Duration::from_secs(5))
}

fn counting(follows: &Arc<AtomicUsize>) -> impl Fn(&Path) -> bool {
    let follows = Arc::clone(follows);
    move |path| {
        follows.fetch_add(1, Ordering::SeqCst);
        stat_is_dir(path)
    }
}

#[test]
fn a_link_to_a_folder_is_a_folder_and_a_file_or_broken_link_is_not() {
    let Some(dir) = scratch_with_links() else { return };
    let links = [dir.join("to-folder"), dir.join("to-file"), dir.join("broken")];
    for fda_pending in [false, true] {
        assert_eq!(
            kinds(fda_pending, &links),
            [true, false, false],
            "pending={fda_pending}"
        );
    }
}

#[test]
fn a_batch_is_answered_by_one_helper_thread() {
    let Some(dir) = scratch_with_links() else { return };
    let seen = Arc::new(Mutex::new(Vec::new()));
    let recorder = Arc::clone(&seen);
    let decide = Decide::Custom(Arc::new(move |path| {
        let me = std::thread::current();
        locked(&recorder).push((me.id(), me.name().map(str::to_owned)));
        stat_is_dir(path)
    }));
    let links = [dir.join("to-folder"), dir.join("to-file"), dir.join("broken")];
    assert_eq!(
        run(links.to_vec(), decide, Duration::from_secs(5)),
        [true, false, false]
    );
    let seen = locked(&seen);
    assert_eq!(seen.len(), 3);
    assert!(
        seen.iter()
            .all(|(id, name)| *id == seen[0].0 && name.as_deref() == Some("link-follow"))
    );
    assert_ne!(seen[0].0, std::thread::current().id(), "never the listing's own thread");
}

#[test]
fn a_chain_of_links_to_a_folder_still_resolves_while_the_question_is_open() {
    let Some(dir) = scratch_with_links() else { return };
    symlink(dir.join("to-folder"), dir.join("hop-two")).unwrap();
    symlink("hop-two", dir.join("hop-three")).unwrap();
    assert_eq!(kinds(true, &[dir.join("hop-three")]), [true]);
}

#[test]
fn a_link_loop_lists_as_not_a_folder() {
    let Some(dir) = scratch_with_links() else { return };
    symlink(dir.join("loop-b"), dir.join("loop-a")).unwrap();
    symlink(dir.join("loop-a"), dir.join("loop-b")).unwrap();
    assert_eq!(kinds(true, &[dir.join("loop-a")]), [false]);
}

/// The gate with a protected place of the test's own naming (`<root>/protected`), counting every
/// `stat` it lets through.
struct Gate {
    dir: TestDir,
    root: PathBuf,
    follows: Arc<AtomicUsize>,
}

impl Gate {
    fn new() -> Option<Self> {
        let dir = scratch_with_links()?;
        let root = std::fs::canonicalize(&*dir).unwrap();
        std::fs::create_dir_all(root.join("protected/deep")).unwrap();
        std::fs::create_dir_all(root.join("protected/secret_dir/inner")).unwrap();
        // The same name OUTSIDE the protected place: where a lexical `..` would wrongly land.
        std::fs::create_dir_all(root.join("secret_dir")).unwrap();
        Some(Self {
            dir,
            root,
            follows: Arc::new(AtomicUsize::new(0)),
        })
    }

    /// Whether the gate follows `link`, a link inside the folder it's spelled in.
    fn follows(&self, link: &Path) -> bool {
        let protected = self.root.join("protected/secret_dir");
        let stat = counting(&self.follows);
        gated_is_dir_with(
            link,
            &mut ParentCache::None,
            &|place| place.starts_with(&protected),
            &stat,
        )
    }

    fn stats(&self) -> usize {
        self.follows.load(Ordering::SeqCst)
    }
}

#[test]
fn a_target_in_a_protected_place_is_never_looked_at_however_it_is_reached() {
    let Some(gate) = Gate::new() else { return };
    let (dir, root) = (&gate.dir, &gate.root);
    let protected = root.join("protected/secret_dir");
    symlink(protected.join("inner"), dir.join("direct")).unwrap();
    symlink(dir.join("direct"), dir.join("via-link")).unwrap();
    symlink(&protected, dir.join("folder-link")).unwrap();
    symlink("folder-link/inner", dir.join("via-folder-link")).unwrap();
    symlink(
        format!(
            "../{}/protected/secret_dir/inner",
            root.file_name().unwrap().to_string_lossy()
        ),
        dir.join("relative"),
    )
    .unwrap();
    for name in ["direct", "via-link", "via-folder-link", "relative"] {
        assert!(!gate.follows(&dir.join(name)), "{name}");
    }
    assert_eq!(gate.stats(), 0, "nothing was followed");
    // And the same walk still follows a link to an allowed folder.
    assert!(gate.follows(&dir.join("to-folder")));
    assert_eq!(gate.stats(), 1);
}

/// A folder spelled through a symlinked ancestor: `..` must pop the PHYSICAL parent. `alias`
/// is the real folder `protected/deep`, so a link's `../secret_dir` is the protected
/// `protected/secret_dir` to the OS, while read lexically it's the harmless `secret_dir` beside
/// the alias (which exists, so a lexical walk would follow it).
#[test]
fn a_dot_dot_after_a_symlinked_ancestor_lands_where_the_os_lands() {
    let Some(gate) = Gate::new() else { return };
    let alias = gate.root.join("alias");
    symlink(gate.root.join("protected/deep"), &alias).unwrap();
    symlink("../secret_dir", alias.join("x")).unwrap();
    assert!(!gate.follows(&alias.join("x")), "the protected place the OS opens");
    assert_eq!(gate.stats(), 0);
    // And a `..` that lands somewhere allowed is followed: `../deep` is `protected/deep` itself.
    symlink("../deep", alias.join("y")).unwrap();
    assert!(gate.follows(&alias.join("y")));
    assert_eq!(gate.stats(), 1);
}

/// The kernel reads these as the same places as the protected ones, so a link naming one of them
/// is refused too (`tcc_paths` folds case, Unicode form, and the Data volume's prefix).
#[cfg(target_os = "macos")]
#[test]
fn another_spelling_of_a_protected_place_is_still_refused() {
    use cmdr_fs::tcc_paths::is_potentially_tcc_restricted;
    let home = dirs::home_dir().expect("a home folder");
    let messages = home.join("Library/Messages/chat.db");
    let shouty = PathBuf::from(messages.to_string_lossy().to_uppercase());
    let data_volume = Path::new("/System/Volumes/Data").join(messages.strip_prefix("/").unwrap());
    for place in [messages, shouty, data_volume] {
        assert!(is_potentially_tcc_restricted(&place), "{}", place.display());
    }
}

/// The real rule, through a whole listing and the single-entry reads, on the places it names
/// (they need not exist: the gate refuses by name).
#[cfg(target_os = "macos")]
mod protected {
    use std::future::Future;
    use std::path::PathBuf;
    use std::pin::Pin;
    use std::sync::Arc;

    use cmdr_fs::app_path::{AppPath, AppPathBuf};
    use cmdr_fs::entry::FileEntry;
    use cmdr_fs::testing::symlink;
    use cmdr_fs::volume::DirectoryChange;
    use cmdr_fs::volume::host::VolumeHost;
    use cmdr_fs::volume::host::listings::ListingHost;

    use super::scratch_with_links;
    use crate::reading::{Lister, get_single_entries, get_single_entry, list_directory_core, list_directory_with};

    /// A host whose Full Disk Access question is on screen.
    struct PendingListings;

    impl ListingHost for PendingListings {
        fn directory_changed(&self, _volume_id: &str, _parent_path: &AppPath, _change: DirectoryChange) {}
        fn authoritative_listing(&self, _volume_id: &str, _path: &AppPath) -> Option<Vec<FileEntry>> {
            None
        }
        fn volumes_with_open_listings(&self, _volume_id_prefix: &str) -> Vec<String> {
            Vec::new()
        }
        fn open_listing_paths(&self, _volume_id: &str) -> Vec<AppPathBuf> {
            Vec::new()
        }
        fn refresh_archive_listings<'a>(
            &'a self,
            _volume_id: &'a str,
            _archive_path: &'a AppPath,
        ) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>> {
            Box::pin(async {})
        }
        fn full_disk_access_pending(&self) -> bool {
            true
        }
    }

    const REFUSED: [&str; 3] = ["to-messages", "via-link", "via-folder-link"];

    fn pending_host() -> VolumeHost {
        VolumeHost::builder().listings(Arc::new(PendingListings)).build()
    }

    fn fixture() -> Option<cmdr_fs::testing::TestDir> {
        let dir = scratch_with_links()?;
        let home = dirs::home_dir().expect("a home folder");
        symlink(home.join("Library/Messages"), dir.join("to-messages")).unwrap();
        symlink(dir.join("to-messages"), dir.join("via-link")).unwrap();
        symlink(home.join("Documents"), dir.join("docs-dir")).unwrap();
        symlink("docs-dir/inner", dir.join("via-folder-link")).unwrap();
        Some(dir)
    }

    fn assert_kinds(entries: &[FileEntry], what: &str) {
        for name in REFUSED {
            let entry = entries.iter().find(|e| &*e.name.wire() == name).expect(name);
            assert!(
                entry.is_symlink && !entry.is_directory,
                "{what}: {name} is a link of unknown kind"
            );
        }
        let to_folder = entries.iter().find(|e| &*e.name.wire() == "to-folder").unwrap();
        assert!(
            to_folder.is_directory,
            "{what}: a link to an allowed folder is still a folder"
        );
        let broken = entries.iter().find(|e| &*e.name.wire() == "broken").unwrap();
        assert!(
            broken.is_symlink && !broken.is_directory,
            "{what}: a broken link is still not a folder"
        );
    }

    #[test]
    fn a_listing_lists_a_link_into_a_protected_place_as_a_link_of_unknown_kind() {
        let Some(dir) = fixture() else { return };
        let host = pending_host();
        assert_kinds(&list_directory_core(&dir, host.listings()).unwrap(), "listing");
    }

    #[test]
    fn both_listers_agree_with_the_question_open() {
        let Some(dir) = fixture() else { return };
        let host = pending_host();
        let bulk = list_directory_with(&dir, false, host.listings(), Lister::Bulk).unwrap();
        let read_dir = list_directory_with(&dir, false, host.listings(), Lister::ReadDir).unwrap();
        assert_kinds(&bulk, "bulk");
        assert_kinds(&read_dir, "read_dir");
        let by_name = |mut v: Vec<FileEntry>| {
            v.sort_by(|a, b| a.name.wire().cmp(&b.name.wire()));
            format!("{v:#?}")
        };
        assert_eq!(by_name(bulk), by_name(read_dir));
    }

    /// What a mutation's patch and both volumes' `metadata()` read through.
    #[test]
    fn the_mutation_patch_and_metadata_read_follow_the_same_rule() {
        use crate::reading::{LinkFollow, Row, single_entry_following};
        let Some(dir) = fixture() else { return };
        let follow = LinkFollow::of(pending_host().listings());
        for name in REFUSED {
            let os = dir.join(name);
            let row = Row::of(&os, None).unwrap();
            let entry = single_entry_following(&os, row, follow).unwrap();
            assert!(entry.is_symlink && !entry.is_directory, "{name}");
        }
        let os = dir.join("to-folder");
        let entry = single_entry_following(&os, Row::of(&os, None).unwrap(), follow).unwrap();
        assert!(entry.is_directory);
    }

    #[test]
    fn the_single_entry_reads_follow_the_same_rule() {
        let Some(dir) = fixture() else { return };
        let host = pending_host();
        let paths: Vec<PathBuf> = REFUSED.iter().chain(&["to-folder"]).map(|n| dir.join(n)).collect();
        for path in &paths[..3] {
            let entry = get_single_entry(path, host.listings()).unwrap();
            assert!(entry.is_symlink && !entry.is_directory);
        }
        let batch = get_single_entries(&paths, host.listings());
        assert!(
            batch[..3]
                .iter()
                .all(|e| e.as_ref().is_some_and(|e| e.is_symlink && !e.is_directory))
        );
        assert!(batch[3].as_ref().unwrap().is_directory);
    }
}

/// A `decide` that parks on `release` for links named `stuck*`, sleeps `lag` on every other one,
/// and remembers what it was asked.
struct Parks {
    follows: Arc<Mutex<Vec<PathBuf>>>,
    release: Arc<Mutex<Receiver<()>>>,
    lag: Duration,
}

impl Parks {
    fn decide(&self) -> Decide {
        let follows = Arc::clone(&self.follows);
        let release = Arc::clone(&self.release);
        let lag = self.lag;
        Decide::Custom(Arc::new(move |path| {
            locked(&follows).push(path.to_path_buf());
            if path
                .file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with("stuck"))
            {
                let _ = locked(&release).recv_timeout(Duration::from_secs(30));
                return true;
            }
            // allowed-test-sleep: a slow but alive disk, the subject of the cell that sets a lag
            std::thread::sleep(lag);
            stat_is_dir(path)
        }))
    }

    fn asked(&self, name: &str) -> usize {
        locked(&self.follows).iter().filter(|p| p.ends_with(name)).count()
    }
}

fn parks(lag: Duration) -> (Parks, mpsc::Sender<()>) {
    let (release, gate) = mpsc::channel();
    let parks = Parks {
        follows: Arc::new(Mutex::new(Vec::new())),
        release: Arc::new(Mutex::new(gate)),
        lag,
    };
    (parks, release)
}

fn until(what: &str, condition: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !condition() {
        assert!(Instant::now() < deadline, "never: {what}");
        std::thread::yield_now();
    }
}

fn nothing_detached() {
    until("the detached helpers exit", || {
        DETACHED_LIVE.load(Ordering::SeqCst) == 0 && locked(&STUCK).is_empty()
    });
}

/// A stalled link costs the listing one budget, stays unfollowed, and the links AFTER it still
/// resolve (a slow target doesn't poison the listing).
#[test]
fn a_stalled_link_stays_unfollowed_and_the_rest_still_resolve() {
    let _turn = locked(&TAKE_TURNS);
    let Some(dir) = scratch_with_links() else { return };
    symlink(dir.join("folder"), dir.join("stuck-nas")).unwrap();
    let (parks, release) = parks(Duration::ZERO);
    let links = vec![dir.join("to-file"), dir.join("stuck-nas"), dir.join("to-folder")];
    let started = Instant::now();
    assert_eq!(run(links.clone(), parks.decide(), BUDGET), [false, false, true]);
    assert!(started.elapsed() < BUDGET * 4, "bounded: {:?}", started.elapsed());
    assert_eq!(DETACHED_LIVE.load(Ordering::SeqCst), 1);
    // The next listing doesn't ask about the link the helper is still stuck on, or wait.
    let again = Instant::now();
    assert_eq!(run(links.clone(), parks.decide(), BUDGET), [false, false, true]);
    assert!(again.elapsed() < BUDGET, "no wait: {:?}", again.elapsed());
    assert_eq!(parks.asked("stuck-nas"), 1, "the stuck link was asked about once, ever");
    // When the mount answers, the helper exits and the link is followed again.
    release.send(()).unwrap();
    nothing_detached();
    assert_eq!(run(vec![links[1].clone()], Decide::Real(false), BUDGET), [true]);
}

/// A slow but alive disk is not a stall: the clock is silence, not the whole batch.
#[test]
fn a_batch_slower_than_the_budget_that_keeps_answering_is_not_a_stall() {
    let _turn = locked(&TAKE_TURNS);
    let Some(dir) = scratch_with_links() else { return };
    let (parks, _release) = parks(BUDGET / 3);
    let links = vec![dir.join("to-folder"); 8];
    let started = Instant::now();
    assert_eq!(run(links, parks.decide(), BUDGET), [true; 8]);
    assert!(started.elapsed() > BUDGET, "the batch outlasted a budget");
    assert_eq!(DETACHED_LIVE.load(Ordering::SeqCst), 0, "and nobody was detached");
}

/// Two listings share the helper. The first hangs; the second, queued behind it, must still
/// get its kinds: re-queued on a fresh helper, never dropped to unfollowed.
#[test]
fn a_listing_queued_behind_a_stall_still_gets_its_kinds() {
    let _turn = locked(&TAKE_TURNS);
    let Some(dir) = scratch_with_links() else { return };
    symlink(dir.join("folder"), dir.join("stuck-first")).unwrap();
    let (parks, release) = parks(Duration::ZERO);
    let first = {
        let (decide, link) = (parks.decide(), vec![dir.join("stuck-first")]);
        std::thread::spawn(move || run(link, decide, BUDGET))
    };
    until("the helper is on the first listing's link", || {
        parks.asked("stuck-first") == 1
    });
    let second = run(vec![dir.join("to-folder"), dir.join("to-file")], parks.decide(), BUDGET);
    assert_eq!(second, [true, false], "the queued listing was served");
    assert_eq!(first.join().unwrap(), [false]);
    release.send(()).unwrap();
    nothing_detached();
}

/// One dead mount costs one detached thread, however many links point into it, and links into
/// healthy places keep resolving.
#[test]
fn one_dead_mount_costs_one_thread_and_leaves_healthy_links_alone() {
    let _turn = locked(&TAKE_TURNS);
    let Some(dir) = scratch_with_links() else { return };
    locked(test_mounts()).push(PathBuf::from("/fake_dead_mount"));
    for name in ["stuck-a", "stuck-b", "stuck-c", "stuck-d", "stuck-e"] {
        symlink(format!("/fake_dead_mount/{name}"), dir.join(name)).unwrap();
    }
    let (parks, release) = parks(Duration::ZERO);
    let dead: Vec<PathBuf> = ["stuck-a", "stuck-b", "stuck-c", "stuck-d", "stuck-e"]
        .map(|n| dir.join(n))
        .to_vec();
    assert_eq!(run(dead.clone(), parks.decide(), BUDGET), [false; 5]);
    assert_eq!(DETACHED_LIVE.load(Ordering::SeqCst), 1, "one thread for the mount");
    assert_eq!(locked(&STUCK).len(), 1);
    assert_eq!(parks.asked("stuck-a"), 1);
    assert_eq!(
        parks.asked("stuck-b") + parks.asked("stuck-c") + parks.asked("stuck-d") + parks.asked("stuck-e"),
        0
    );
    // A second refresh still asks nothing of the dead mount, and healthy links resolve.
    let mixed = vec![dead[1].clone(), dir.join("to-folder")];
    assert_eq!(run(mixed, parks.decide(), BUDGET), [false, true]);
    assert_eq!(DETACHED_LIVE.load(Ordering::SeqCst), 1);
    release.send(()).unwrap();
    nothing_detached();
    locked(test_mounts()).clear();
}

/// However often distinct hard-hung places are listed, detached helpers never pass the cap, and
/// past it nothing is spawned or waited on.
#[test]
fn hard_hung_places_cannot_leak_more_than_the_cap_of_threads() {
    let _turn = locked(&TAKE_TURNS);
    let Some(dir) = scratch_with_links() else { return };
    let (parks, release) = parks(Duration::ZERO);
    for i in 0..MAX_DETACHED + 2 {
        let link = dir.join(format!("stuck-{i}"));
        symlink(dir.join("folder"), &link).unwrap();
        run(vec![link], parks.decide(), Duration::from_millis(60));
        assert!(DETACHED_LIVE.load(Ordering::SeqCst) <= MAX_DETACHED, "round {i}");
    }
    let before = locked(&parks.follows).len();
    let started = Instant::now();
    assert_eq!(run(vec![dir.join("to-folder")], parks.decide(), BUDGET), [false]);
    assert!(started.elapsed() < BUDGET, "at the cap nothing waits");
    assert_eq!(locked(&parks.follows).len(), before, "and nothing was asked");
    for _ in 0..MAX_DETACHED + 2 {
        let _ = release.send(());
    }
    nothing_detached();
}
