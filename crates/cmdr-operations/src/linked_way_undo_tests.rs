//! An undo behind a link (#2596). Plenty of folders are reached through one (a home folder on another
//! drive, `current` on a server), and a transfer in or out of those undoes whole, for as long as the
//! link leads where it led then. Once it leads somewhere else, nothing goes on its word.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;

use cmdr_fs::app_path::{AppPath, AppPathBuf};
use cmdr_fs::entry::FileEntry;
use cmdr_fs::file_identity::FileId;
use cmdr_fs::testing::{TestDir, test_volume_id};
use cmdr_fs::volume::{BackendKind, NodeIdentity, RealPath, Volume, VolumeError};

use crate::rollback::UndoReport;
use crate::testing::app_path_of;
use crate::types::ConflictResolution;
use crate::undo_test_support::{Journaled, Route};

/// What a server answers of where a path leads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Says {
    /// The place itself, and no node (SFTP).
    Where,
    /// Which node is there, and no place (NFS).
    Node,
    /// Neither.
    Nothing,
}

const SAYS: [Says; 3] = [Says::Where, Says::Node, Says::Nothing];

/// A folder of this disk as a server shows it: it follows links, and dates one like any file.
struct Server {
    inner: Arc<dyn Volume>,
    says: Says,
}

type Answering<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

crate::forward_volume_methods!(impl Volume for Server, inner => every_other_method {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn backend_kind(&self) -> BackendKind {
        BackendKind::Sftp
    }
    fn local_path(&self) -> Option<AppPathBuf> {
        None
    }
    fn supports_local_fs_access(&self) -> bool {
        false
    }
    fn get_metadata<'a>(&'a self, path: &'a AppPath) -> Answering<'a, Result<FileEntry, VolumeError>> {
        Box::pin(async move {
            let RealPath::At(real) = self.inner.resolved_path(path).await else {
                return Err(VolumeError::NotFound(path.wire().into_owned()));
            };
            self.inner.get_metadata(&real).await
        })
    }
    fn node_identity<'a>(&'a self, _path: &'a AppPath) -> Answering<'a, Result<Option<NodeIdentity>, VolumeError>> {
        Box::pin(async { Ok(None) })
    }
    fn resolved_path<'a>(&'a self, path: &'a AppPath) -> Answering<'a, RealPath> {
        Box::pin(async move {
            match self.says {
                Says::Where => self.inner.resolved_path(path).await,
                Says::Node | Says::Nothing => RealPath::CantSay,
            }
        })
    }
    fn reached_node<'a>(&'a self, path: &'a AppPath) -> Answering<'a, Option<FileId>> {
        Box::pin(async move {
            match self.says {
                Says::Node => self.inner.reached_node(path).await,
                Says::Where | Says::Nothing => None,
            }
        })
    }
});

/// This disk, and a server that shares a folder of it.
struct Rig {
    journaled: Journaled,
    /// Resolved, so the only links on the way are the ones a cell makes.
    base: PathBuf,
    _dir: TestDir,
}

impl Rig {
    fn new(says: Says) -> Self {
        let journaled = Journaled::new();
        let dir = TestDir::new("linked-way-undo");
        let base = std::fs::canonicalize(&*dir).expect("the folder's own place");
        let served = cmdr_local::LocalVolume::local_folder("NAS", &base, crate::host::testing::pane_order_host());
        let server = Server {
            inner: Arc::new(served),
            says,
        };
        journaled
            .engine
            .volumes()
            .register(&test_volume_id("nas"), Arc::new(server));
        Self {
            journaled,
            base,
            _dir: dir,
        }
    }

    fn at(&self, name: &str) -> PathBuf {
        self.base.join(name)
    }

    fn save(&self, name: &str) {
        let path = self.at(name);
        std::fs::create_dir_all(path.parent().expect("a parent")).expect("mk parents");
        std::fs::write(&path, "the bytes").expect("save");
        let file = std::fs::File::options().write(true).open(&path).expect("open to date");
        file.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_500_000_001))
            .expect("date");
    }

    /// Puts a link at `name` to `target`, one that looks years older than anything here.
    fn link(&self, name: &str, target: &str) {
        let made = self.at("the link");
        std::os::unix::fs::symlink(self.at(target), &made).expect("a link");
        let touched = std::process::Command::new("touch")
            .args(["-h", "-t", "202001010000"])
            .arg(&made)
            .status()
            .expect("touch runs");
        assert!(touched.success());
        std::fs::rename(&made, self.at(name)).expect("move the link into its place");
    }

    fn holds(&self, name: &str) -> bool {
        self.at(name).is_file()
    }

    async fn transfer_then(&self, route: Route, source: &str, into: &str, since: impl FnOnce(&Self)) -> UndoReport {
        let app = |path: &Path| app_path_of(path);
        let id = self
            .journaled
            .transfer(
                route,
                vec![app(&self.at(source))],
                &app(&self.at(into)),
                ConflictResolution::Skip,
                Arc::clone(&self.journaled.events) as _,
            )
            .await;
        let name = Path::new(source).file_name().expect("a name").to_str().expect("text");
        assert!(self.holds(&format!("{into}/{name}")), "{route:?}: it landed");
        since(self);
        self.journaled.undo(&id).await
    }
}

const fn route(is_move: bool, from: &'static str, to: &'static str) -> Route {
    Route { is_move, from, to }
}

/// Every way a copy or a move goes in or out of a folder behind a link, undone with the link as it was.
/// A server that says nothing of where a path leads leaves the undo nothing to go by.
async fn each_transfer_through_a_link_undoes(says: Says, to: &'static str) {
    for is_move in [false, true] {
        for from in ["root", "nas"] {
            for (source, into) in [("src/a.txt", "linked"), ("linked/a.txt", "dst")] {
                let what = format!("{says:?}, move: {is_move}, {from} to {to}, {source} into {into}");
                let rig = Rig::new(says);
                rig.save("src/a.txt");
                rig.save("real/keep.txt");
                std::fs::create_dir_all(rig.at("dst")).expect("mk dst");
                rig.link("linked", "real");
                if source.starts_with("linked") {
                    std::fs::rename(rig.at("src/a.txt"), rig.at("real/a.txt")).expect("an original there");
                }

                let undo = rig.transfer_then(route(is_move, from, to), source, into, |_| {}).await;

                let behind_the_link = if into == "linked" { to } else { from };
                let told = says != Says::Nothing || behind_the_link == "root";
                if told {
                    assert_eq!(undo.skipped, 0, "{what}: {undo:?}");
                    assert!(!rig.holds(&format!("{into}/a.txt")), "{what}: {undo:?}");
                    assert!(rig.holds(source), "{what}: {undo:?}");
                }
                assert!(
                    rig.holds(source) || (is_move && rig.holds(&format!("{into}/a.txt"))),
                    "{what}: {undo:?}"
                );
                assert!(rig.holds("real/keep.txt"), "{what}");
            }
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_transfer_through_a_link_undoes_whole_where_the_server_says_the_place() {
    each_transfer_through_a_link_undoes(Says::Where, "nas").await;
    each_transfer_through_a_link_undoes(Says::Where, "root").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_transfer_through_a_link_undoes_whole_where_the_server_says_the_node() {
    each_transfer_through_a_link_undoes(Says::Node, "nas").await;
    each_transfer_through_a_link_undoes(Says::Node, "root").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_transfer_through_a_link_loses_nothing_where_the_server_says_neither() {
    each_transfer_through_a_link_undoes(Says::Nothing, "nas").await;
    each_transfer_through_a_link_undoes(Says::Nothing, "root").await;
}

/// The folder copied into is another one by now (`current`, pointed at the next release), with a file of
/// the same name, size, and date.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_copy_behind_a_link_that_leads_elsewhere_now_stays() {
    for says in SAYS {
        for from in ["root", "nas"] {
            let rig = Rig::new(says);
            rig.save("src/a.txt");
            rig.save("next/a.txt");
            std::fs::create_dir_all(rig.at("real")).expect("mk real");
            rig.link("linked", "real");

            let undo = rig
                .transfer_then(route(false, from, "nas"), "src/a.txt", "linked", |rig| {
                    rig.link("linked", "next");
                })
                .await;

            assert!(rig.holds("next/a.txt"), "{says:?}, from {from}: {undo:?}");
            assert!(rig.holds("real/a.txt"), "{says:?}, from {from}: {undo:?}");
            assert_eq!(undo.skipped, 1, "{says:?}, from {from}: {undo:?}");
        }
    }
}

/// ❗ The server shares this very disk (this computer's own share, a virtual machine's). The original was
/// deleted and its old link pointed at the folder the copies went to, so both paths lead to the only
/// copy left, one of them past the server, where no id says so.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_only_copy_stays_on_a_server_that_shares_this_very_disk() {
    for says in SAYS {
        for (from, to) in [("root", "nas"), ("nas", "root"), ("nas", "nas")] {
            let what = format!("{says:?}, {from} to {to}");
            let rig = Rig::new(says);
            rig.save("real/a.txt");
            std::fs::create_dir_all(rig.at("dst")).expect("mk dst");
            rig.link("linked", "real");

            let undo = rig
                .transfer_then(route(false, from, to), "linked/a.txt", "dst", |rig| {
                    std::fs::remove_dir_all(rig.at("real")).expect("delete the originals");
                    rig.link("linked", "dst");
                })
                .await;

            // A server's link never leads to this computer's disk, as far as Cmdr knows.
            if (from, to) != ("nas", "root") {
                assert!(rig.holds("dst/a.txt"), "{what}: the only one is gone: {undo:?}");
                assert_eq!(undo.skipped, 1, "{what}: {undo:?}");
            }
        }
    }
}

/// ❗ The copies went back into the originals' folder, and their own folder became a link to it. The copy's
/// node is the copy's, the original's folder is no link, and both paths lead to the one file.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_copy_moved_into_the_originals_place_stays() {
    let rig = Rig::new(Says::Nothing);
    rig.save("src/a.txt");
    std::fs::create_dir_all(rig.at("dst")).expect("mk dst");

    let undo = rig
        .transfer_then(route(false, "root", "root"), "src/a.txt", "dst", |rig| {
            std::fs::rename(rig.at("dst/a.txt"), rig.at("src/a.txt")).expect("move it back");
            std::fs::remove_dir(rig.at("dst")).expect("its folder goes");
            rig.link("dst", "src");
        })
        .await;

    assert!(rig.holds("src/a.txt"), "the only one is gone: {undo:?}");
    assert_eq!(undo.skipped, 1, "{undo:?}");
}

/// Two names of one file (a tool that swaps equal files for hard links): each is there on its own, so the
/// copy's name goes and the original's stays.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_copy_that_shares_its_bytes_with_the_original_still_goes() {
    let rig = Rig::new(Says::Nothing);
    rig.save("src/a.txt");
    std::fs::create_dir_all(rig.at("dst")).expect("mk dst");

    let undo = rig
        .transfer_then(route(false, "root", "root"), "src/a.txt", "dst", |rig| {
            std::fs::remove_file(rig.at("src/a.txt")).expect("one of the two goes");
            std::fs::hard_link(rig.at("dst/a.txt"), rig.at("src/a.txt")).expect("a second name");
        })
        .await;

    assert_eq!(undo.skipped, 0, "{undo:?}");
    assert!(rig.holds("src/a.txt") && !rig.holds("dst/a.txt"), "{undo:?}");
}
