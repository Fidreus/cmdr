//! Enrichment-core tests (TDD targets): the fake-backend pass over a synthetic
//! index, path-keyed staleness in action, deletion-driven GC (and why it must NOT
//! fire mid-rescan), the edge-triggered `Completed` consumption, and the
//! throttle/cancel decision. No FFI, no registry, no async driver.

use std::collections::{HashMap, HashSet};

use cmdr_fs::testing::test_volume_id;
use cmdr_fs::volume::VolumeId;

use super::enrich::{
    ImageEntry, PassHooks, enrich_and_gc, enrichable_totals, gc_targets, load_statuses, prioritized, walk_image_entries,
};
use crate::indexing::store::{IndexStore, ROOT_ID};
use crate::media_index::backend::fake::FakeVisionBackend;
use crate::media_index::coverage::{build_counts, count_qualifying_images};
use crate::media_index::paths::parent_dir;
use crate::media_index::predicate::MediaKind;
use crate::media_index::progress::{EnrichProgress, EnrichProgressSink, NoopProgressSink};
use crate::media_index::read::MediaIndex;
use crate::media_index::store::{EnrichmentState, MediaStatusRow, MediaStore, media_db_path};
use crate::media_index::writer::MediaWriter;

/// Build a tiny synthetic index DB at `path` with the given `(parent_dir, file,
/// mtime, size)` files, creating each missing directory. Returns nothing; open the
/// store's read connection to walk it.
pub(super) fn build_index(path: &std::path::Path, files: &[(&str, &str, u64, u64)]) {
    let store = IndexStore::open(path).expect("open index");
    let conn = store.read_conn();
    let mut path_to_id: HashMap<String, i64> = HashMap::new();
    let mut next_id: i64 = ROOT_ID + 1;

    fn ensure_dir(
        conn: &rusqlite::Connection,
        dir: &str,
        path_to_id: &mut HashMap<String, i64>,
        next_id: &mut i64,
    ) -> i64 {
        if dir.is_empty() || dir == "/" {
            return ROOT_ID;
        }
        if let Some(&id) = path_to_id.get(dir) {
            return id;
        }
        let (parent, name) = crate::indexing::paths::app_text::parent_and_name(dir);
        let parent_id = ensure_dir(conn, &parent.unwrap_or_default(), path_to_id, next_id);
        let id = *next_id;
        *next_id += 1;
        IndexStore::insert_entry_v2_with_id(conn, id, parent_id, &name, true, false, None, None, None, None, &[])
            .expect("insert dir");
        path_to_id.insert(dir.to_string(), id);
        id
    }

    for (dir, name, mtime, size) in files {
        let parent_id = ensure_dir(conn, dir, &mut path_to_id, &mut next_id);
        let id = next_id;
        next_id += 1;
        IndexStore::insert_entry_v2_with_id(
            conn,
            id,
            parent_id,
            name,
            false,
            false,
            Some(*size),
            Some(*size),
            Some(*mtime),
            None,
            &[],
        )
        .expect("insert file");
    }
}

/// Open a fresh media store + writer for a scratch volume.
pub(super) fn media_writer(dir: &std::path::Path, volume_id: &VolumeId) -> MediaWriter {
    let db_path = media_db_path(dir, volume_id);
    MediaStore::open(&db_path).expect("open media store");
    MediaWriter::spawn(&db_path, volume_id).expect("media writer")
}

/// A pass-hooks bundle that never cancels and drops progress on the floor — the default
/// for tests that don't assert cancellation or progress.
fn never_cancels() -> bool {
    false
}
pub(super) fn no_op_hooks() -> PassHooks<'static> {
    PassHooks {
        cancel: &never_cancels,
        progress: &NoopProgressSink,
    }
}

#[test]
fn walk_qualifies_images_only() {
    let dir = tempfile::tempdir().expect("temp");
    let index_path = dir.path().join("index-root.db");
    build_index(
        &index_path,
        &[
            ("/photos", "beach.jpg", 10, 100),
            ("/photos", "notes.txt", 11, 50),
            ("/docs", "report.pdf", 12, 200),
            ("/photos", "raw.cr2", 13, 300),
            ("/photos", "raw.jpg", 14, 120),
        ],
    );
    let store = IndexStore::open(&index_path).expect("reopen");
    let mut images = walk_image_entries(store.read_conn()).expect("walk");
    images.sort_by(|a, b| a.path.cmp(&b.path));
    let paths: Vec<&str> = images.iter().map(|i| i.path.as_str()).collect();
    // beach.jpg + raw.jpg (the RAW defers to its JPEG sibling; txt/pdf skip).
    assert_eq!(paths, vec!["/photos/beach.jpg", "/photos/raw.jpg"]);
    // Staleness key rode along.
    let beach = images.iter().find(|i| i.path == "/photos/beach.jpg").unwrap();
    assert_eq!(beach.mtime, Some(10));
    assert_eq!(beach.size, Some(100));
}

#[test]
fn walk_streams_multiple_dirs_grouped_by_parent() {
    // The streaming walk qualifies each dir's COMPLETE file group independently even though
    // rows arrive ordered by parent_id: RAW+JPEG pairs in two separate dirs each defer the
    // RAW to its sibling JPEG, and a lone RAW in a third dir qualifies. Proves the group
    // boundary is per-dir (sibling-aware), never smeared across the streamed parent groups.
    let dir = tempfile::tempdir().expect("temp");
    let index_path = dir.path().join("index-root.db");
    build_index(
        &index_path,
        &[
            ("/a", "one.cr2", 1, 10),
            ("/a", "one.jpg", 2, 20),
            ("/b", "two.cr2", 3, 30),
            ("/b", "two.jpg", 4, 40),
            ("/c", "lone.cr2", 5, 50),
            ("/c", "note.txt", 6, 60),
        ],
    );
    let store = IndexStore::open(&index_path).expect("reopen");
    let mut images = walk_image_entries(store.read_conn()).expect("walk");
    images.sort_by(|a, b| a.path.cmp(&b.path));
    let paths: Vec<&str> = images.iter().map(|i| i.path.as_str()).collect();
    // /a + /b each keep only the JPEG (RAW defers to its sibling); /c's lone RAW qualifies;
    // the txt is skipped.
    assert_eq!(paths, vec!["/a/one.jpg", "/b/two.jpg", "/c/lone.cr2"]);
    // The staleness key rode along per file across the streamed groups.
    let lone = images.iter().find(|i| i.path == "/c/lone.cr2").expect("lone");
    assert_eq!((lone.mtime, lone.size), (Some(5), Some(50)));
}

// ── Counting the walk without materializing it (`coverage::count_qualifying_images`) ──
//
// These live here, beside the walk they characterize, because the synthetic-index fixture
// does. They pin the streaming counting sink to the materializing walk BYTE-FOR-BYTE: the
// counts side must never drift from what a pass would actually enrich.

#[test]
fn counting_the_walk_matches_materializing_then_reducing_it() {
    // The characterization: for a corpus exercising every sibling-aware rule, counting
    // straight off the walk must equal `build_counts(&walk_image_entries(..))` exactly.
    let dir = tempfile::tempdir().expect("temp");
    let index_path = dir.path().join("index-root.db");
    build_index(
        &index_path,
        &[
            ("/photos", "beach.jpg", 1, 10),
            ("/photos", "beach.mov", 2, 20), // pairs beach.jpg ⇒ Live Photo still + skipped motion
            ("/photos", "raw.cr2", 3, 30),   // defers to its JPEG sibling
            ("/photos", "raw.jpg", 4, 40),
            ("/photos", "edit.aae", 5, 50), // sidecar, no pixels
            ("/photos/2024", "trip.heic", 6, 60),
            ("/raws", "lone.dng", 7, 70), // lone RAW qualifies
            ("/docs", "report.pdf", 8, 80),
            ("/", "root.png", 9, 90),
        ],
    );
    let store = IndexStore::open(&index_path).expect("reopen");

    let materialized = build_counts(&walk_image_entries(store.read_conn()).expect("walk"));
    let streamed = count_qualifying_images(store.read_conn()).expect("count");

    assert_eq!(streamed.total, materialized.total, "volume total matches");
    assert_eq!(streamed.per_folder, materialized.per_folder, "per-folder counts match");
}

#[test]
fn counting_stays_sibling_aware_per_directory() {
    // The same corpus, pinned against the EXPECTED counts rather than the old walk, so a
    // regression in both paths at once can't slip through. `/docs` holds no qualifying
    // image, so it's absent (the map only carries folders with ≥ 1).
    let dir = tempfile::tempdir().expect("temp");
    let index_path = dir.path().join("index-root.db");
    build_index(
        &index_path,
        &[
            ("/photos", "beach.jpg", 1, 10),
            ("/photos", "beach.mov", 2, 20),
            ("/photos", "raw.cr2", 3, 30),
            ("/photos", "raw.jpg", 4, 40),
            ("/photos", "edit.aae", 5, 50),
            ("/photos/2024", "trip.heic", 6, 60),
            ("/raws", "lone.dng", 7, 70),
            ("/docs", "report.pdf", 8, 80),
            ("/", "root.png", 9, 90),
        ],
    );
    let store = IndexStore::open(&index_path).expect("reopen");
    let counts = count_qualifying_images(store.read_conn()).expect("count");

    let expected: HashMap<String, u64> = [
        ("/photos".to_string(), 2u64), // the Live Photo still + the JPEG of the RAW pair
        ("/photos/2024".to_string(), 1),
        ("/raws".to_string(), 1),
        ("/".to_string(), 1),
    ]
    .into_iter()
    .collect();
    assert_eq!(counts.per_folder, expected);
    assert_eq!(counts.total, 5);
}

#[test]
fn counting_an_empty_index_is_zero_not_an_error() {
    let dir = tempfile::tempdir().expect("temp");
    let index_path = dir.path().join("index-root.db");
    build_index(&index_path, &[]);
    let store = IndexStore::open(&index_path).expect("reopen");
    let counts = count_qualifying_images(store.read_conn()).expect("count");
    assert_eq!(counts.total, 0);
    assert!(counts.per_folder.is_empty());
}

#[test]
fn enrich_over_fake_backend_populates_ocr_for_images_only() {
    let volume_id = test_volume_id("root");
    let dir = tempfile::tempdir().expect("temp");
    let index_path = dir.path().join("index-root.db");
    build_index(
        &index_path,
        &[("/photos", "beach.jpg", 10, 100), ("/photos", "notes.txt", 11, 50)],
    );
    let store = IndexStore::open(&index_path).expect("reopen");
    let images = walk_image_entries(store.read_conn()).expect("walk");

    let backend = FakeVisionBackend::new().with_text("/photos/beach.jpg", "a sunny beach with waves");
    let writer = media_writer(dir.path(), &volume_id);
    let summary = enrich_and_gc(
        &images,
        &HashMap::new(),
        &backend,
        &writer,
        &|_| true,
        &|_| false,
        &PassHooks {
            cancel: &|| false,
            progress: &NoopProgressSink,
        },
    )
    .expect("pass");
    assert_eq!(summary.enriched, 1);

    let index = MediaIndex::open(dir.path(), &volume_id);
    let hits = index.search_ocr("beach", 10).expect("search");
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].path, "/photos/beach.jpg");
    // A second pass over the loaded statuses re-enriches nothing (path-keyed
    // staleness: same mtime/size/engine ⇒ fresh).
    let statuses = load_statuses(dir.path(), &volume_id);
    let again = enrich_and_gc(
        &images,
        &statuses,
        &backend,
        &writer,
        &|_| true,
        &|_| false,
        &no_op_hooks(),
    )
    .expect("second pass");
    assert_eq!(again.enriched, 0, "unchanged images aren't re-enriched");
    writer.shutdown();
}

// ── Importance-prioritized enrichment ──────────────────────────────────

pub(super) fn image(path: &str) -> ImageEntry {
    ImageEntry {
        path: path.to_string(),
        mtime: Some(1),
        size: Some(2),
        kind: MediaKind::Image,
    }
}

#[test]
fn prioritized_orders_high_importance_folders_first() {
    let images = [image("/low/a.jpg"), image("/high/b.jpg"), image("/mid/c.jpg")];
    let score = |dir: &str| match dir {
        "/high" => 0.9,
        "/mid" => 0.5,
        "/low" => 0.1,
        _ => 0.0,
    };
    let ordered = prioritized(&images, &score);
    let paths: Vec<&str> = ordered.iter().map(|i| i.path.as_str()).collect();
    assert_eq!(paths, vec!["/high/b.jpg", "/mid/c.jpg", "/low/a.jpg"]);
}

#[test]
fn enrich_defers_below_threshold_folder_but_keeps_it_for_gc() {
    let dir = tempfile::tempdir().expect("temp");
    let writer = media_writer(dir.path(), &test_volume_id("root"));
    let backend = FakeVisionBackend::new();

    // Two folders: /keep qualifies (should_enrich true), /skip is below threshold
    // (should_enrich false). Neither is stored yet, so /keep enriches, /skip defers.
    let images = [image("/keep/a.jpg"), image("/skip/b.jpg")];
    let should_enrich = |path: &str| parent_dir(path) == "/keep";
    let summary = enrich_and_gc(
        &images,
        &HashMap::new(),
        &backend,
        &writer,
        &should_enrich,
        &|_| false,
        &PassHooks {
            cancel: &|| false,
            progress: &NoopProgressSink,
        },
    )
    .expect("pass");
    assert_eq!(summary.enriched, 1, "only the qualifying folder enriches");
    assert_eq!(summary.gc_count, 0, "the deferred image is present, so it is NOT GC'd");

    let store = MediaStore::open(&media_db_path(dir.path(), &test_volume_id("root"))).expect("reopen");
    assert!(
        store.status_for("/keep/a.jpg").expect("read").is_some(),
        "qualifying enriched"
    );
    assert!(
        store.status_for("/skip/b.jpg").expect("read").is_none(),
        "below-threshold deferred, not enriched"
    );
    writer.shutdown();
}

#[test]
fn override_enriches_a_folder_the_threshold_would_defer() {
    let dir = tempfile::tempdir().expect("temp");
    let writer = media_writer(dir.path(), &test_volume_id("root"));
    let backend = FakeVisionBackend::new();

    // The whole tree is below threshold, but /archive is override-covered ⇒ it
    // enriches while the rest defers (the escape hatch for a rarely-browsed archive).
    let images = [image("/archive/a.jpg"), image("/misc/b.jpg")];
    let overridden = |path: &str| parent_dir(path) == "/archive";
    let summary = enrich_and_gc(
        &images,
        &HashMap::new(),
        &backend,
        &writer,
        &overridden,
        &|_| false,
        &PassHooks {
            cancel: &|| false,
            progress: &NoopProgressSink,
        },
    )
    .expect("pass");
    assert_eq!(summary.enriched, 1);

    let store = MediaStore::open(&media_db_path(dir.path(), &test_volume_id("root"))).expect("reopen");
    assert!(
        store.status_for("/archive/a.jpg").expect("read").is_some(),
        "override enriches"
    );
    assert!(
        store.status_for("/misc/b.jpg").expect("read").is_none(),
        "the rest defers"
    );
    writer.shutdown();
}

// ── Privacy veto: exclusion beats coverage, live, and closes the TOCTOU ─────

#[test]
fn exclusion_vetoes_even_an_override_covered_image() {
    // The hard privacy veto beats coverage: even an override-covered folder
    // (`should_enrich` true) is skipped when `is_excluded` says so, and no row lands.
    let dir = tempfile::tempdir().expect("temp");
    let writer = media_writer(dir.path(), &test_volume_id("root"));
    let backend = FakeVisionBackend::new();

    let images = [image("/secret/a.jpg")];
    let covered = |_: &str| true; // coverage would enrich it
    let excluded = |_: &str| true; // …but the privacy veto forbids it
    let summary = enrich_and_gc(
        &images,
        &HashMap::new(),
        &backend,
        &writer,
        &covered,
        &excluded,
        &PassHooks {
            cancel: &|| false,
            progress: &NoopProgressSink,
        },
    )
    .expect("pass");
    assert_eq!(
        summary.enriched, 0,
        "an excluded image never enriches, even when covered"
    );

    let store = MediaStore::open(&media_db_path(dir.path(), &test_volume_id("root"))).expect("reopen");
    assert!(
        store.status_for("/secret/a.jpg").expect("read").is_none(),
        "no row is written for an excluded image"
    );
    writer.shutdown();
}

#[test]
fn exclusion_landing_during_analyze_writes_no_row() {
    // The in-flight-analyze TOCTOU: the image passes the filter `is_excluded` (false),
    // then the exclusion lands DURING the slow `analyze`, so the pre-upsert re-check
    // (the SECOND `is_excluded` call) must return true and skip the upsert. Modeled by
    // a stateful veto that flips false → true across its two calls for the image.
    let dir = tempfile::tempdir().expect("temp");
    let writer = media_writer(dir.path(), &test_volume_id("root"));
    let backend = FakeVisionBackend::new();

    let images = [image("/mid/a.jpg")];
    // `AtomicU32` (not `Cell`) since `is_excluded` is now `+ Sync`; this test runs serial.
    let calls = std::sync::atomic::AtomicU32::new(0);
    // 1st call (filter): not excluded ⇒ proceed into analyze. 2nd call (pre-upsert
    // recheck): the exclude landed ⇒ veto, so the just-analyzed row is dropped.
    let excluded = |_: &str| {
        let n = calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        n >= 1
    };
    let summary = enrich_and_gc(
        &images,
        &HashMap::new(),
        &backend,
        &writer,
        &|_| true,
        &excluded,
        &PassHooks {
            cancel: &|| false,
            progress: &NoopProgressSink,
        },
    )
    .expect("pass");
    assert_eq!(summary.enriched, 0, "an exclude landing mid-analyze drops the row");
    assert!(
        calls.load(std::sync::atomic::Ordering::SeqCst) >= 2,
        "the veto is re-checked before the upsert, not only up front"
    );

    let store = MediaStore::open(&media_db_path(dir.path(), &test_volume_id("root"))).expect("reopen");
    assert!(
        store.status_for("/mid/a.jpg").expect("read").is_none(),
        "nothing is persisted for the mid-analyze exclusion"
    );
    writer.shutdown();
}

// ── GC: deletion-driven, and why it must not fire mid-rescan ────────────────

#[test]
fn gc_targets_is_a_pure_set_difference() {
    let stored = ["/a.jpg".to_string(), "/b.jpg".to_string(), "/gone.jpg".to_string()];
    let current: HashSet<String> = ["/a.jpg".to_string(), "/b.jpg".to_string()].into_iter().collect();
    assert_eq!(gc_targets(stored.iter(), &current), vec!["/gone.jpg".to_string()]);
}

#[test]
fn gc_over_an_empty_index_would_delete_everything_which_is_why_it_gates_on_completed() {
    // A rescan's truncate window transiently empties the tree. If GC ran THEN, this
    // is what it would wrongly target — the whole coverage. The safety comes from
    // running GC only on a `Completed` edge (post-flush, tree whole), never
    // mid-`Scanning`. This test pins the hazard the edge-gate defends against.
    let stored = ["/a.jpg".to_string(), "/b.jpg".to_string()];
    let empty: HashSet<String> = HashSet::new();
    assert_eq!(
        gc_targets(stored.iter(), &empty).len(),
        2,
        "an empty walk would target every row"
    );
}

#[test]
fn a_completed_pass_gcs_a_vanished_known_entry() {
    let volume_id = test_volume_id("root");
    let dir = tempfile::tempdir().expect("temp");
    let writer = media_writer(dir.path(), &volume_id);

    // Pre-seed two enriched images.
    for path in ["/photos/keep.jpg", "/photos/gone.jpg"] {
        writer
            .upsert(
                MediaStatusRow {
                    path: path.to_string(),
                    mtime: Some(1),
                    size: Some(2),
                    media_kind: MediaKind::Image,
                    state: EnrichmentState::Done,
                    engine_version: "fake-vision-1".to_string(),
                    clip_stamp: String::new(),
                },
                Some(crate::media_index::writer::UpsertAnalysis::ocr_only("some text")),
            )
            .expect("seed");
    }
    writer.flush_blocking().expect("flush");

    // A completed pass where the index now holds only keep.jpg ⇒ gone.jpg is GC'd.
    let images = vec![ImageEntry {
        path: "/photos/keep.jpg".to_string(),
        mtime: Some(1),
        size: Some(2),
        kind: MediaKind::Image,
    }];
    let statuses = load_statuses(dir.path(), &volume_id);
    let backend = FakeVisionBackend::new();
    let summary = enrich_and_gc(
        &images,
        &statuses,
        &backend,
        &writer,
        &|_| true,
        &|_| false,
        &no_op_hooks(),
    )
    .expect("pass");
    assert_eq!(summary.gc_count, 1);

    let store = MediaStore::open(&media_db_path(dir.path(), &volume_id)).expect("reopen");
    assert!(store.status_for("/photos/keep.jpg").expect("read").is_some(), "kept");
    assert!(store.status_for("/photos/gone.jpg").expect("read").is_none(), "GC'd");
    writer.shutdown();
}

#[test]
fn gc_fires_on_a_completed_edge_never_a_retained_poll() {
    // The wiring consumes a `Completed` TRANSITION (`borrow_and_update`), so the
    // `watch`'s retained `Completed` across a new scan's truncate window can't
    // re-trigger a pass (and its GC). Assert exactly ONE edge is observed.
    use crate::indexing::lifecycle::lifecycle_bus::{ScanState, publish_scan_completed, subscribe};
    let vid = test_volume_id("media-edge-test");
    let mut rx = subscribe(&vid);
    publish_scan_completed(&vid);

    // First consumption sees the edge.
    assert!(rx.has_changed().expect("sender alive"), "a new completion is a change");
    assert!(matches!(*rx.borrow_and_update(), ScanState::Completed { .. }));

    // A poll of the RETAINED value without a new publish reports NO change — so a
    // poll-based consumer would keep seeing `Completed`, but the edge-based one does
    // not re-fire. This is the data-safety property.
    assert!(
        !rx.has_changed().expect("sender alive"),
        "no new publish ⇒ no edge ⇒ the retained Completed does not re-trigger a pass/GC"
    );
}

// ── Throttle / cancel decision ──────────────────────────────────────────────

#[test]
fn a_cancelled_pass_enriches_nothing_and_skips_gc() {
    let volume_id = test_volume_id("root");
    let dir = tempfile::tempdir().expect("temp");
    let writer = media_writer(dir.path(), &volume_id);
    // Seed a row that a naive GC (empty current set) would delete.
    writer
        .upsert(
            MediaStatusRow {
                path: "/survivor.jpg".to_string(),
                mtime: Some(1),
                size: Some(2),
                media_kind: MediaKind::Image,
                state: EnrichmentState::Done,
                engine_version: "fake-vision-1".to_string(),
                clip_stamp: String::new(),
            },
            Some(crate::media_index::writer::UpsertAnalysis::ocr_only("keep me")),
        )
        .expect("seed");
    writer.flush_blocking().expect("flush");

    let images = vec![ImageEntry {
        path: "/photos/new.jpg".to_string(),
        mtime: Some(5),
        size: Some(6),
        kind: MediaKind::Image,
    }];
    let statuses = load_statuses(dir.path(), &volume_id);
    let backend = FakeVisionBackend::new();
    // Cancel returns true immediately ⇒ no enrichment, and GC is skipped (yield
    // fully), so the pre-existing row survives even though it's absent from `images`.
    let summary = enrich_and_gc(
        &images,
        &statuses,
        &backend,
        &writer,
        &|_| true,
        &|_| false,
        &PassHooks {
            cancel: &|| true,
            progress: &NoopProgressSink,
        },
    )
    .expect("pass");
    assert_eq!(summary.enriched, 0);
    assert_eq!(summary.gc_count, 0, "a cancelled pass skips GC");
    assert!(summary.cancelled, "the pass reports it was cancelled");

    let store = MediaStore::open(&media_db_path(dir.path(), &volume_id)).expect("reopen");
    assert!(
        store.status_for("/survivor.jpg").expect("read").is_some(),
        "a cancelled pass never GCs"
    );
    writer.shutdown();
}

#[test]
fn disabling_the_master_toggle_stops_a_running_pass_and_keeps_rows() {
    use crate::media_index::gate;

    let volume_id = test_volume_id("root");
    // Turning "Index image contents" OFF must stop an IN-FLIGHT pass promptly, not only
    // prevent future passes. Every pass's cancel hook is `gate::should_stop`, which yields
    // when the master toggle flips off (as well as on the watchdog's emergency stop). A
    // stopped pass keeps every already-enriched row — disabling is "stop processing", not
    // "erase": no GC, no prune.
    //
    // The gate is process-global, so serialize with the other gate-touching tests via the
    // shared read-pool lock (the guard `kick_tests` / `reclaim_tests` also hold).
    let _guard = crate::test_read_pool_lock();
    gate::set_enabled(true); // is_enabled = true, and clears any prior emergency-stop

    let dir = tempfile::tempdir().expect("temp");
    let writer = media_writer(dir.path(), &volume_id);
    // A pre-existing enriched row ABSENT from this pass's walk: a full-pass GC would
    // delete it. A stopped pass must keep it (GC skipped), proving disable never deletes.
    writer
        .upsert(
            MediaStatusRow {
                path: "/survivor.jpg".to_string(),
                mtime: Some(1),
                size: Some(2),
                media_kind: MediaKind::Image,
                state: EnrichmentState::Done,
                engine_version: "fake-vision-1".to_string(),
                clip_stamp: String::new(),
            },
            Some(crate::media_index::writer::UpsertAnalysis::ocr_only("keep me")),
        )
        .expect("seed survivor");
    writer.flush_blocking().expect("flush");

    // Two stale images: with the toggle ON both would enrich. The user flips it OFF right
    // before the second, so only the first is processed.
    let images = vec![
        ImageEntry {
            path: "/photos/a.jpg".to_string(),
            mtime: Some(5),
            size: Some(6),
            kind: MediaKind::Image,
        },
        ImageEntry {
            path: "/photos/b.jpg".to_string(),
            mtime: Some(7),
            size: Some(8),
            kind: MediaKind::Image,
        },
    ];
    let statuses = load_statuses(dir.path(), &volume_id);
    let backend = FakeVisionBackend::new();

    // The cancel hook is wired to the production predicate `gate::should_stop`. Between the
    // first and second image, simulate the user turning "Index image contents" OFF.
    // An `AtomicU32` (not `Cell`), because `PassHooks.cancel` is now `+ Sync` (a parallel
    // pass checks it from N worker threads); this serial test runs at width 1 regardless.
    let calls = std::sync::atomic::AtomicU32::new(0);
    let cancel = || {
        use std::sync::atomic::Ordering;
        if calls.load(Ordering::SeqCst) == 1 {
            gate::set_enabled(false);
        }
        calls.fetch_add(1, Ordering::SeqCst);
        gate::should_stop()
    };
    let summary = enrich_and_gc(
        &images,
        &statuses,
        &backend,
        &writer,
        &|_| true,
        &|_| false,
        &PassHooks {
            cancel: &cancel,
            progress: &NoopProgressSink,
        },
    )
    .expect("pass");

    assert_eq!(
        summary.enriched, 1,
        "only the first image enriched before the toggle flipped off"
    );
    assert!(summary.cancelled, "flipping the master toggle off stops the pass");
    assert_eq!(
        summary.gc_count, 0,
        "a stopped pass skips GC — disabling is not a deletion"
    );

    let store = MediaStore::open(&media_db_path(dir.path(), &volume_id)).expect("reopen");
    assert!(
        store.status_for("/photos/a.jpg").expect("read").is_some(),
        "the first image was enriched and kept"
    );
    assert!(
        store.status_for("/photos/b.jpg").expect("read").is_none(),
        "the pass stopped before reaching the second image"
    );
    assert!(
        store.status_for("/survivor.jpg").expect("read").is_some(),
        "already-enriched rows are kept — disabling triggers no GC"
    );

    writer.shutdown();
    // Leave the gate disabled (the default) so other tests start clean.
    gate::set_enabled(false);
}

// ── Progress denominator + vanished-file handling ─────────────────

/// A progress sink that records the last reported snapshot, so a test can assert the
/// enrichable-subset denominator and that `done` reaches `total`.
#[derive(Default)]
struct RecordingSink {
    last: std::sync::Mutex<Option<EnrichProgress>>,
}
impl EnrichProgressSink for RecordingSink {
    fn report(&self, progress: EnrichProgress) {
        *self.last.lock().expect("recording sink lock") = Some(progress);
    }
}

#[test]
fn enrichable_totals_excludes_deferred_and_excluded_images() {
    // Pure denominator: only images passing BOTH gates count; a below-threshold
    // (should_enrich false) and an excluded image are left out, and bytes track the
    // subset (a `None` size counts 0).
    let img = |path: &str, size: Option<u64>| ImageEntry {
        path: path.to_string(),
        mtime: Some(1),
        size,
        kind: MediaKind::Image,
    };
    let images = vec![
        img("/keep/a.jpg", Some(100)),
        img("/keep/b.jpg", None),          // covered but size-unknown ⇒ counts, 0 bytes
        img("/skip/c.jpg", Some(999)),     // below threshold ⇒ not in the subset
        img("/keep/secret.jpg", Some(50)), // excluded ⇒ not in the subset
    ];
    let should_enrich = |p: &str| parent_dir(p) == "/keep";
    let is_excluded = |p: &str| p == "/keep/secret.jpg";
    let (total, bytes_total) = enrichable_totals(&images, &should_enrich, &is_excluded);
    assert_eq!(total, 2, "only the two covered, non-excluded images count");
    assert_eq!(bytes_total, 100, "bytes sum the subset; a None size counts 0");
}

#[test]
fn a_vanished_image_still_completes_the_pass_at_done_equals_total() {
    let volume_id = test_volume_id("root");
    // The enrichable subset is /keep/a.jpg + /keep/gone.jpg (both covered); /skip/b.jpg
    // is below threshold, so it's NOT in `total`. /keep/gone.jpg reads ENOENT (vanished),
    // so it writes NO row but STILL counts as processed — the bar reaches done == total,
    // never the never-finishes bug.
    let dir = tempfile::tempdir().expect("temp");
    let index_path = dir.path().join("index-root.db");
    build_index(
        &index_path,
        &[
            ("/keep", "a.jpg", 10, 100),
            ("/skip", "b.jpg", 11, 999),
            ("/keep", "gone.jpg", 12, 50),
        ],
    );
    let store = IndexStore::open(&index_path).expect("reopen");
    let images = walk_image_entries(store.read_conn()).expect("walk");
    let statuses = load_statuses(dir.path(), &volume_id);
    let writer = media_writer(dir.path(), &volume_id);
    // The vanished source: analyze returns `VisionError::Missing`.
    let backend = FakeVisionBackend::new().missing_for("/keep/gone.jpg");

    let should_enrich = |p: &str| parent_dir(p) == "/keep";
    let sink = RecordingSink::default();
    let summary = enrich_and_gc(
        &images,
        &statuses,
        &backend,
        &writer,
        &should_enrich,
        &|_| false,
        &PassHooks {
            cancel: &never_cancels,
            progress: &sink,
        },
    )
    .expect("pass");

    // /keep/a.jpg enriched; /keep/gone.jpg vanished (skipped, no row). Both counted.
    assert_eq!(summary.enriched, 1, "only the readable covered image enriches");
    let last = sink.last.lock().expect("sink").expect("a progress tick");
    assert_eq!(
        last.total, 2,
        "the below-threshold /skip image is NOT in the denominator"
    );
    assert_eq!(
        last.done, 2,
        "the vanished image still completes the pass (done == total)"
    );
    assert_eq!(last.bytes_total, 150, "bytes denominator is the covered subset only");

    let media = MediaStore::open(&media_db_path(dir.path(), &volume_id)).expect("reopen media");
    assert!(
        media.status_for("/keep/a.jpg").expect("read").is_some(),
        "the readable image has a row"
    );
    assert!(
        media.status_for("/keep/gone.jpg").expect("read").is_none(),
        "a vanished image writes NO row (not Failed); GC collects any stale one"
    );
    assert!(
        media.status_for("/skip/b.jpg").expect("read").is_none(),
        "a deferred image writes no row"
    );
    writer.shutdown();
}
