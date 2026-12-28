//! Files on a server or a phone over the clipboard, through the command bodies: a clipboard in
//! memory stands in for the OS one, and the app's own engine moves the files.

use super::*;
use crate::commands::file_system::volume_copy::move_between_volumes_on;
use crate::operations_host::app_engine;
use crate::volume_registry::get_volume_manager;
use cmdr_agent_tools::place::{IndexSources, VolumeFact, VolumeKind};
use cmdr_fs::app_path::AppPathBuf;
use cmdr_fs::ignore_poison::IgnorePoison;
use cmdr_fs::testing::test_volume_id;
use cmdr_fs::volume::{InMemoryVolume, Volume};
use cmdr_operation_log::types::{Initiator, OperationId};
use cmdr_operations::OperationEventSink;
use cmdr_operations::testing::CollectorEventSink;
use std::sync::Arc;
use std::time::Duration;

const SETTLE_BUDGET: Duration = Duration::from_secs(10);

/// The clipboard, its cut state, and the cut ledger are one per process: cells take turns.
static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// The clipboard: an entry and the text beside it, the newest write only.
mod store {
    use crate::clipboard::remote::EntryMark;
    use cmdr_fs::ignore_poison::IgnorePoison;
    use std::sync::Mutex;

    static HELD: Mutex<Option<(Vec<u8>, String)>> = Mutex::new(None);

    pub(super) fn write_remote(entry: &[u8], text: String) {
        *HELD.lock_ignore_poison() = Some((entry.to_vec(), text));
    }

    pub(super) fn read_remote() -> Option<Vec<u8>> {
        HELD.lock_ignore_poison().as_ref().map(|(entry, _)| entry.clone())
    }

    pub(super) fn read_text() -> Option<String> {
        HELD.lock_ignore_poison().as_ref().map(|(_, text)| text.clone())
    }

    pub(super) fn clear_remote(mark: &EntryMark) {
        let mut held = HELD.lock_ignore_poison();
        if held.as_ref().is_some_and(|(entry, _)| EntryMark::of(entry) == *mark) {
            *held = None;
        }
    }
}

const SFTP_ID: &str = "sftp-testnas-local-22-clip-0123456789abcdef";
const SFTP_ROOT: &str = "sftp://test_user_1@testnas.local:22/clip";

fn sftp(live: bool) -> VolumeFacts {
    VolumeFacts {
        volumes: vec![VolumeFact {
            id: test_volume_id(SFTP_ID),
            name: "photos".to_string(),
            kind: VolumeKind::Sftp,
            root: SFTP_ROOT.to_string(),
            live,
            connection_state: None,
            earlier_roots: Vec::new(),
            index: IndexSources::none(&test_volume_id(SFTP_ID)),
            share: None,
        }],
        mount_areas: Vec::new(),
    }
}

fn row(name: &str) -> String {
    format!("{SFTP_ROOT}/{name}")
}

fn key() -> EntryKey {
    EntryKey::for_test("this-installation")
}

/// ⌘C or ⌘X on `names` of the SFTP pane.
async fn press(intent: ClipboardIntent, names: &[&str]) -> usize {
    let rows = names.iter().map(|name| row(name)).collect();
    write_remote(key, sftp(true), test_volume_id(SFTP_ID), rows, intent, |files| {
        store::write_remote(&files.entry, files.names.join("\n"));
        Ok(())
    })
    .await
    .expect("on the clipboard")
}

/// ⌘V's read of the entry on the clipboard.
async fn paste_read(facts: VolumeFacts) -> Result<ClipboardReadResult, ClipboardFilesError> {
    let bytes = store::read_remote().expect("an entry on the clipboard");
    read_remote_for_paste(key, facts, bytes, |mark| store::clear_remote(&mark)).await
}

fn written_by_this_run(read: &ClipboardReadResult) -> bool {
    read.remote_source
        .as_ref()
        .expect("a remote source")
        .written_by_this_run
}

#[tokio::test]
async fn a_copy_reads_back_with_its_volume_and_replaces_an_earlier_local_cut() {
    let _turn = TURN.lock().await;
    let earlier = crate::test_support::AppTestDir::new("clipboard_remote_earlier");
    clipboard::set_cut_state(vec![earlier.app_path().to_native().expect("native").join("a")]);

    assert_eq!(press(ClipboardIntent::Copy, &["a.jpg", "b"]).await, 2);

    assert_eq!(clipboard::get_cut_state(), None, "the local cut is off the clipboard");
    assert_eq!(
        store::read_text().as_deref(),
        Some("a.jpg\nb"),
        "names only for other apps"
    );
    let read = paste_read(sftp(true)).await.expect("a read");
    assert_eq!(read.paths, [row("a.jpg"), row("b")]);
    assert!(!read.is_cut);
    assert_eq!(read.is_directory, [None, None]);
    assert_eq!(
        read.remote_source,
        Some(RemoteClipboardSource {
            volume_id: test_volume_id(SFTP_ID),
            written_by_this_run: true,
        })
    );
}

/// After a restart, Cmdr's own cut reads as an earlier run's.
#[tokio::test]
async fn a_cut_this_run_did_not_write_says_so() {
    let _turn = TURN.lock().await;
    press(ClipboardIntent::Cut, &["a.jpg"]).await;
    assert!(written_by_this_run(&paste_read(sftp(true)).await.expect("a read")));

    // A restart starts with no memory of its last write.
    clipboard::clear_cut_state();
    let read = paste_read(sftp(true)).await.expect("a read");
    assert!(read.is_cut && !written_by_this_run(&read));
}

/// The same cut's bytes turning up after something else was copied are a replay, and another
/// entry than the last one written never counts as it.
#[tokio::test]
async fn only_the_last_entry_written_counts_as_this_runs() {
    let _turn = TURN.lock().await;
    press(ClipboardIntent::Cut, &["a.jpg"]).await;
    let first = store::read_remote().expect("an entry");
    press(ClipboardIntent::Cut, &["a.jpg"]).await;
    store::write_remote(&first, String::new());
    assert!(!written_by_this_run(&paste_read(sftp(true)).await.expect("a read")));

    press(ClipboardIntent::Cut, &["a.jpg"]).await;
    // What `read_clipboard_files` does when the clipboard holds no entry.
    clipboard::still_holds_entry(None);
    assert!(!written_by_this_run(&paste_read(sftp(true)).await.expect("a read")));
}

/// Another entry on the clipboard at a paste, readable or not, ends this run's: its bytes put back
/// later are a replay too.
#[tokio::test]
async fn another_entry_on_the_clipboard_ends_this_runs() {
    let _turn = TURN.lock().await;
    press(ClipboardIntent::Cut, &["a.jpg"]).await;
    let earlier_run = store::read_remote().expect("an entry");
    for other in [earlier_run, b"made up".to_vec()] {
        press(ClipboardIntent::Cut, &["a.jpg"]).await;
        let ours = store::read_remote().expect("an entry");

        store::write_remote(&other, String::new());
        let _ = paste_read(sftp(true)).await;

        store::write_remote(&ours, String::new());
        assert!(!written_by_this_run(&paste_read(sftp(true)).await.expect("a read")));
    }
}

#[tokio::test]
async fn a_paste_while_the_server_is_away_is_refused_and_works_once_it_is_back() {
    let _turn = TURN.lock().await;
    press(ClipboardIntent::Cut, &["a.jpg"]).await;
    assert_eq!(
        paste_read(sftp(false)).await.err(),
        Some(ClipboardFilesError::SourceNotConnected {
            name: Some("photos".to_string())
        })
    );
    let read = paste_read(sftp(true)).await.expect("a read");
    assert!(read.is_cut && written_by_this_run(&read), "the cut waited");
}

/// A cut that couldn't be made leaves none before it armed either, as for local files.
#[tokio::test]
async fn a_refused_cut_disarms_the_earlier_one() {
    let _turn = TURN.lock().await;
    press(ClipboardIntent::Cut, &["a.jpg"]).await;
    let refused = write_remote(
        key,
        sftp(true),
        test_volume_id(SFTP_ID),
        vec![row("b")],
        ClipboardIntent::Cut,
        |_| Err(ClipboardFilesError::Busy),
    )
    .await;
    assert_eq!(refused, Err(ClipboardFilesError::Busy));
    assert!(!written_by_this_run(&paste_read(sftp(true)).await.expect("a read")));
}

/// Moves what the paste read to `dest` through the window's move door, and settles the clipboard's
/// cut as the app's terminal effects do. Whether everything moved.
async fn move_read(read: &ClipboardReadResult, dest: &VolumeId) -> bool {
    let events = Arc::new(CollectorEventSink::new());
    let source = &read.remote_source.as_ref().expect("a remote source").volume_id;
    let started = move_between_volumes_on(
        Ok(app_engine()),
        Arc::clone(&events) as Arc<dyn OperationEventSink>,
        source.clone(),
        read.paths.clone(),
        dest.clone(),
        "/".to_string(),
        None,
        Initiator::User,
    )
    .await
    .expect("the move starts");
    crate::test_support::wait_until_async(SETTLE_BUDGET, "the move settles", || {
        !events.settled.lock_ignore_poison().is_empty()
    })
    .await;
    let moved_all = events
        .complete
        .lock_ignore_poison()
        .iter()
        .any(|complete| complete.files_skipped == 0);
    clipboard::cut_paste::settle_for_operation(&OperationId::from_wire(started.operation_id.as_str()), moved_all);
    moved_all
}

/// A volume's own path, POSIX-shaped on every host.
fn at(path: &str) -> AppPathBuf {
    AppPathBuf::parse(path, cmdr_fs::app_path::PathFlavor::Posix).expect("an app path")
}

async fn exists(volume: &InMemoryVolume, path: &str) -> bool {
    volume.exists(&at(path)).await
}

/// The server's volume holding `a.jpg` and `b.jpg`, and an empty destination, both registered.
async fn volumes(dest: InMemoryVolume, dest_id: &str) -> (Arc<InMemoryVolume>, Arc<InMemoryVolume>, VolumeId) {
    let source = Arc::new(InMemoryVolume::new("photos").with_root(SFTP_ROOT));
    for name in ["a.jpg", "b.jpg"] {
        source.create_file(&at(&row(name)), b"photo").await.expect("a source");
    }
    let (dest, dest_id) = (Arc::new(dest), test_volume_id(dest_id));
    get_volume_manager().force_register(&test_volume_id(SFTP_ID), Arc::clone(&source) as Arc<dyn Volume>);
    get_volume_manager().force_register(&dest_id, Arc::clone(&dest) as Arc<dyn Volume>);
    (source, dest, dest_id)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_cut_that_moved_everything_leaves_the_clipboard() {
    let _turn = TURN.lock().await;
    let (source, dest, dest_id) = volumes(InMemoryVolume::new("inbox"), "clip-dest-all").await;
    press(ClipboardIntent::Cut, &["a.jpg", "b.jpg"]).await;

    let read = paste_read(sftp(true)).await.expect("a read");
    let cut = store::read_remote().expect("reading it uses nothing up");
    assert!(move_read(&read, &dest_id).await);

    assert!(exists(&dest, "/a.jpg").await && exists(&dest, "/b.jpg").await);
    assert!(!exists(&source, &row("a.jpg")).await && !exists(&source, &row("b.jpg")).await);
    assert_eq!(store::read_remote(), None, "the cut is used up");

    store::write_remote(&cut, String::new());
    let replay = paste_read(sftp(true)).await.expect("a read");
    assert!(
        !written_by_this_run(&replay),
        "put back, it asks before it moves whatever has those names now"
    );
}

/// The person copied something else while the move ran: that copy is theirs.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_cut_that_moved_everything_leaves_a_newer_clipboard_alone() {
    let _turn = TURN.lock().await;
    let (_source, _dest, dest_id) = volumes(InMemoryVolume::new("inbox"), "clip-dest-newer").await;
    press(ClipboardIntent::Cut, &["a.jpg", "b.jpg"]).await;
    let read = paste_read(sftp(true)).await.expect("a read");
    press(ClipboardIntent::Copy, &["a.jpg", "b.jpg"]).await;
    let newer = store::read_remote();

    assert!(move_read(&read, &dest_id).await);
    assert_eq!(store::read_remote(), newer);
}

/// The destination takes the first file and refuses the second. Whatever didn't land is still on
/// the server, and the cut stays on the clipboard for another go.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_move_that_fails_halfway_keeps_the_originals_and_the_cut() {
    let _turn = TURN.lock().await;
    let dest = InMemoryVolume::new("inbox");
    dest.set_rename_to_failing(&at("/b.jpg"));
    let (source, dest, dest_id) = volumes(dest, "clip-dest-halfway").await;
    press(ClipboardIntent::Cut, &["a.jpg", "b.jpg"]).await;

    let read = paste_read(sftp(true)).await.expect("a read");
    assert!(!move_read(&read, &dest_id).await, "the move didn't finish");

    assert!(!exists(&dest, "/b.jpg").await, "the second file didn't land");
    assert!(exists(&source, &row("b.jpg")).await, "so its original stays");
    assert!(
        exists(&source, &row("a.jpg")).await || exists(&dest, "/a.jpg").await,
        "the first is somewhere whole"
    );
    assert!(store::read_remote().is_some(), "the cut stays");
}
