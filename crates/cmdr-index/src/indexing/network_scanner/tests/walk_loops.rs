//! A folder link back up its own path, on a share that names its nodes (#1544).
//!
//! Samba lists `loop -> ..` as a plain folder, so every listing below it shows
//! `loop` again, one level deeper each lap. Its row names the node it reaches,
//! the folder the walk is already inside, so the walk stops on the first lap,
//! ❌ never at the depth backstop.

use super::*;
use cmdr_fs::entry::ListedNode;
use cmdr_fs::file_identity::FileId;

/// The share's root node: device 7, node 1.
const ROOT_NODE: u64 = 1;
const DEVICE: u64 = 7;

/// A share whose every folder holds `a.txt` and a `loop` link back to the root,
/// listed as a plain folder naming the root's node the way `shape` says.
struct LoopingShare {
    inner: InMemoryVolume,
    shape: fn() -> ListedNode,
    listings: Arc<AtomicU64>,
}

fn whole() -> ListedNode {
    ListedNode::Whole(FileId::from_stored(DEVICE, u128::from(ROOT_NODE)))
}

fn in_folder() -> ListedNode {
    ListedNode::InFolder(ROOT_NODE)
}

impl LoopingShare {
    fn new(shape: fn() -> ListedNode) -> Self {
        Self {
            inner: InMemoryVolume::with_entries("Test", vec![]),
            shape,
            listings: Arc::new(AtomicU64::new(0)),
        }
    }
}

impl Volume for LoopingShare {
    cmdr_fs::plain_volume_answers!(plain =>
        delete_directory, resolved_path, backend_kind, links_land_last, listings_end_early, node_identity,
        supports_local_fs_access, tells_links_apart, undecided_folder, unlisted_files,
        create_directory_errors_on_existing_dir, flush_writes, unknown_length_files,
    );
    fn name(&self) -> &str {
        self.inner.name()
    }
    fn root(&self) -> &AppPath {
        self.inner.root()
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn list_directory<'a>(
        &'a self,
        path: &'a AppPath,
        _on_progress: Option<&'a (dyn Fn(ListingProgress) + Sync)>,
    ) -> ListFut<'a, Vec<FileEntry>> {
        self.listings.fetch_add(1, Ordering::Relaxed);
        let base = path.wire().trim_end_matches('/').to_string();
        let shape = self.shape;
        Box::pin(async move {
            let mut link = entry("loop", &format!("{base}/loop"), true, None);
            link.node_id = Some(shape());
            Ok(vec![link, entry("a.txt", &format!("{base}/a.txt"), false, Some(3))])
        })
    }
    fn reached_node<'a>(&'a self, path: &'a AppPath) -> Pin<Box<dyn Future<Output = Option<FileId>> + Send + 'a>> {
        // Every path here reaches the root, through as many `loop`s as it takes.
        let _ = path;
        Box::pin(async { Some(FileId::from_stored(DEVICE, u128::from(ROOT_NODE))) })
    }
    fn get_metadata<'a>(&'a self, path: &'a AppPath) -> ListFut<'a, FileEntry> {
        self.inner.get_metadata(path)
    }
    fn exists<'a>(&'a self, path: &'a AppPath) -> Pin<Box<dyn Future<Output = bool> + Send + 'a>> {
        self.inner.exists(path)
    }
    fn is_directory<'a>(&'a self, path: &'a AppPath) -> ListFut<'a, bool> {
        self.inner.is_directory(path)
    }
}

async fn scan_looping_share(shape: fn() -> ListedNode) -> (ScanSummary, u64) {
    let share = Arc::new(LoopingShare::new(shape));
    let listings = Arc::clone(&share.listings);
    let dir = tempfile::tempdir().expect("temp dir");
    let db_path = dir.path().join("looping-share.db");
    let _store = IndexStore::open(&db_path).expect("open store");
    let writer = IndexWriter::spawn(&db_path, crate::NoopEventSink::shared()).expect("spawn writer");
    let summary = scan_volume_via_trait(
        share,
        cmdr_fs::app_path!("/").to_owned(),
        writer.clone(),
        progress(),
        CancellationToken::new(),
        ScanPacer::unpaced(),
    )
    .await
    .expect("the scan completes");
    writer.flush().await.expect("flush");
    writer.shutdown();
    (summary, listings.load(Ordering::Relaxed))
}

#[tokio::test]
async fn a_walk_stops_a_loop_on_the_first_lap_where_rows_name_whole_nodes() {
    let (summary, listings) = scan_looping_share(whole).await;
    assert_eq!(listings, 1, "only the root is listed: `loop` is the root again");
    assert_eq!(summary.total_entries, 2, "the root's `loop` row and `a.txt`");
}

#[tokio::test]
async fn a_walk_stops_a_loop_on_the_first_lap_where_rows_name_bare_index_numbers() {
    let (summary, listings) = scan_looping_share(in_folder).await;
    assert_eq!(listings, 1, "the root's own node gives the bare number its device");
    assert_eq!(summary.total_entries, 2, "the root's `loop` row and `a.txt`");
}

#[tokio::test]
async fn a_reconcile_stops_a_loop_on_the_first_lap() {
    let share = Arc::new(LoopingShare::new(in_folder));
    let listings = Arc::clone(&share.listings);
    let (writer, db_path, _dir) = fresh_scan(Arc::clone(&share) as Arc<dyn Volume>).await;
    let conn = IndexStore::open_read_connection(&db_path).expect("read conn");
    let rows_before = entry_count(&conn);
    listings.store(0, Ordering::Relaxed);

    reconcile_volume_via_trait(
        share,
        cmdr_fs::app_path!("/").to_owned(),
        writer.clone(),
        progress(),
        CancellationToken::new(),
        ScanPacer::unpaced(),
    )
    .await
    .expect("the reconcile completes");
    writer.flush().await.expect("flush");
    writer.shutdown();

    assert_eq!(listings.load(Ordering::Relaxed), 1, "only the root is listed again");
    assert_eq!(entry_count(&conn), rows_before, "nothing added below the loop");
}
