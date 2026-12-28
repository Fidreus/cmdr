//! The two-part staleness of a CLIP embedding: when a pass embeds, re-embeds, or leaves the vision
//! results alone, and what deleting the model removes.

use std::collections::HashMap;

use cmdr_fs::testing::test_volume_id;

use super::enrich::{EnrichGates, GcScope, ImageEntry, enrich_and_gc_scoped, load_statuses, walk_image_entries};
use super::enrich_tests::{build_index, image, media_writer, no_op_hooks};
use crate::indexing::store::IndexStore;
use crate::media_index::backend::fake::FakeVisionBackend;
use crate::media_index::predicate::MediaKind;
use crate::media_index::read::MediaIndex;
use crate::media_index::store::{EnrichmentState, MediaStatusRow, media_db_path};
use crate::media_index::writer::MediaWriter;

// ── CLIP two-part staleness (plan M3) ──────────────────────────────────────

/// The number of `media_clip_embedding` rows for a path (0 or 1), and the stored
/// `media_status.clip_stamp`.
fn clip_state(db_path: &std::path::Path, path: &str) -> (i64, String) {
    let conn = crate::media_index::store::open_read_connection(db_path).expect("open read");
    let count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM media_clip_embedding c JOIN media_file f ON f.id = c.file_id WHERE f.path = ?1",
            rusqlite::params![path],
            |r| r.get(0),
        )
        .expect("count clip");
    let stamp: String = conn
        .query_row(
            "SELECT s.clip_stamp FROM media_status s JOIN media_file f ON f.id = s.file_id WHERE f.path = ?1",
            rusqlite::params![path],
            |r| r.get(0),
        )
        .unwrap_or_default();
    (count, stamp)
}

/// One whole-store pass over `images` with the given CLIP stamp, over `backend`.
fn clip_pass(
    images: &[ImageEntry],
    statuses: &HashMap<String, MediaStatusRow>,
    backend: &FakeVisionBackend,
    writer: &MediaWriter,
    clip_stamp: Option<&str>,
) -> super::enrich::PassSummary {
    enrich_and_gc_scoped(
        images,
        statuses,
        backend,
        writer,
        &EnrichGates {
            should_enrich: &|_| true,
            is_excluded: &|_| false,
            gc_scope: GcScope::WholeStore,
            clip_stamp,
        },
        &no_op_hooks(),
    )
    .expect("clip pass")
}

#[test]
fn model_absent_is_vision_only_no_clip_embedding() {
    // With NO CLIP model installed (clip_stamp None), a pass embeds Vision only — the
    // CLIP table stays empty and the row's clip_stamp stays blank.
    let dir = tempfile::tempdir().expect("temp");
    let index_path = dir.path().join("index-root.db");
    build_index(&index_path, &[("/p", "beach.jpg", 1, 10)]);
    let store = IndexStore::open(&index_path).expect("reopen");
    let images = walk_image_entries(store.read_conn()).expect("walk");
    let backend = FakeVisionBackend::new();
    let writer = media_writer(dir.path(), &test_volume_id("root"));
    let db_path = media_db_path(dir.path(), &test_volume_id("root"));

    let summary = clip_pass(&images, &HashMap::new(), &backend, &writer, None);
    writer.flush_blocking().expect("flush");
    assert_eq!(summary.enriched, 1, "Vision enriched the image");
    let (clip_rows, stamp) = clip_state(&db_path, "/p/beach.jpg");
    assert_eq!(clip_rows, 0, "no CLIP model ⇒ no CLIP embedding");
    assert_eq!(stamp, "", "clip_stamp stays blank without a model");
    writer.shutdown();
}

#[test]
fn installing_clip_embeds_without_re_running_vision() {
    let volume_id = test_volume_id("root");
    // The data-safety-relevant case (plan M3 Q5): a Vision-enriched image, then CLIP is
    // installed. The next pass must embed CLIP WITHOUT re-running OCR/tags — proven by
    // scripting a DIFFERENT OCR text on the second backend and asserting the stored OCR
    // text is unchanged (Vision was not re-run), while a CLIP embedding now exists.
    let dir = tempfile::tempdir().expect("temp");
    let index_path = dir.path().join("index-root.db");
    build_index(&index_path, &[("/p", "beach.jpg", 1, 10)]);
    let store = IndexStore::open(&index_path).expect("reopen");
    let images = walk_image_entries(store.read_conn()).expect("walk");
    let writer = media_writer(dir.path(), &volume_id);
    let db_path = media_db_path(dir.path(), &volume_id);

    // Pass 1: Vision only (no model). OCR text = "original beach".
    let backend1 = FakeVisionBackend::new().with_text("/p/beach.jpg", "original beach");
    clip_pass(&images, &HashMap::new(), &backend1, &writer, None);
    writer.flush_blocking().expect("flush");

    // Pass 2: CLIP now installed (clip_stamp Some), and a backend that WOULD produce
    // different OCR if Vision re-ran. Vision is current (same mtime/size/engine), so only
    // CLIP should run.
    let backend2 = FakeVisionBackend::new().with_text("/p/beach.jpg", "CHANGED text");
    let statuses = load_statuses(dir.path(), &volume_id);
    let summary = clip_pass(&images, &statuses, &backend2, &writer, Some("clip-v1"));
    writer.flush_blocking().expect("flush");
    assert_eq!(summary.enriched, 1, "the CLIP-only work counts as enriched");

    // CLIP embedding now present; clip_stamp stamped.
    let (clip_rows, stamp) = clip_state(&db_path, "/p/beach.jpg");
    assert_eq!(clip_rows, 1, "CLIP embedding written");
    assert_eq!(stamp, "clip-v1", "clip_stamp stamped to the installed model");

    // Vision was NOT re-run: the OCR text is still the original, not "CHANGED text".
    let index = MediaIndex::open(dir.path(), &volume_id);
    assert_eq!(
        index.search_ocr("original", 10).expect("s").len(),
        1,
        "original OCR intact"
    );
    assert_eq!(
        index.search_ocr("CHANGED", 10).expect("s").len(),
        0,
        "Vision was not re-run (no CHANGED text)"
    );

    // Pass 3: nothing stale now (Vision current, CLIP current) ⇒ no work.
    let statuses = load_statuses(dir.path(), &volume_id);
    let again = clip_pass(&images, &statuses, &backend2, &writer, Some("clip-v1"));
    assert_eq!(again.enriched, 0, "both sides current ⇒ nothing re-enriched");
    writer.shutdown();
}

#[test]
fn a_clip_model_bump_re_embeds_without_touching_vision() {
    let volume_id = test_volume_id("root");
    // A CLIP model/OS change bumps clip_stamp, so a fresh CLIP embedding is written while
    // the Vision side (unchanged engine) is left alone.
    let dir = tempfile::tempdir().expect("temp");
    let index_path = dir.path().join("index-root.db");
    build_index(&index_path, &[("/p", "beach.jpg", 1, 10)]);
    let store = IndexStore::open(&index_path).expect("reopen");
    let images = walk_image_entries(store.read_conn()).expect("walk");
    let backend = FakeVisionBackend::new();
    let writer = media_writer(dir.path(), &volume_id);
    let db_path = media_db_path(dir.path(), &volume_id);

    clip_pass(&images, &HashMap::new(), &backend, &writer, Some("clip-v1"));
    writer.flush_blocking().expect("flush");
    assert_eq!(clip_state(&db_path, "/p/beach.jpg").1, "clip-v1");

    // Bump the CLIP stamp ⇒ re-embed.
    let statuses = load_statuses(dir.path(), &volume_id);
    let summary = clip_pass(&images, &statuses, &backend, &writer, Some("clip-v2"));
    writer.flush_blocking().expect("flush");
    assert_eq!(summary.enriched, 1, "the model bump re-embeds CLIP");
    assert_eq!(clip_state(&db_path, "/p/beach.jpg"), (1, "clip-v2".to_string()));
    writer.shutdown();
}

#[test]
fn delete_clip_model_reports_a_prune_that_did_not_land() {
    // A full disk or a locked database refuses one volume's CLIP delete. "Delete model" must
    // say so rather than claim every volume's data is gone, and still prune the others.
    let dir = tempfile::tempdir().expect("temp");
    let data_dir = dir.path();
    for vid in ["root", "testshare"] {
        let writer = media_writer(data_dir, &test_volume_id(vid));
        writer
            .upsert(
                MediaStatusRow {
                    path: "/p/beach.jpg".to_string(),
                    mtime: Some(1),
                    size: Some(10),
                    media_kind: MediaKind::Image,
                    state: EnrichmentState::Done,
                    engine_version: "e1".to_string(),
                    clip_stamp: String::new(),
                },
                Some(crate::media_index::writer::UpsertAnalysis::ocr_only("beach text")),
            )
            .expect("seed vision");
        writer
            .upsert_clip("/p/beach.jpg".to_string(), "clip-v1".to_string(), Some(vec![1.0, 0.0]))
            .expect("seed clip");
        writer.flush_blocking().expect("flush");
        writer.shutdown();
    }
    let refused_db = media_db_path(data_dir, &test_volume_id("testshare"));
    crate::media_index::store::open_write_connection(&refused_db)
        .expect("open media.db to install the fault")
        .execute_batch(
            "CREATE TRIGGER refuse_clip_deletes BEFORE DELETE ON media_clip_embedding
             BEGIN SELECT RAISE(ABORT, 'clip deletes refused by a test'); END;",
        )
        .expect("install the delete-refusing trigger");

    let backend: std::sync::Arc<dyn crate::media_index::backend::VisionBackend> =
        std::sync::Arc::new(FakeVisionBackend::new());
    let scheduler = super::MediaScheduler::new(data_dir.to_path_buf(), backend);

    assert_eq!(
        scheduler.delete_clip_model(),
        Err(super::reclaim::PruneFailure::DeleteFailed),
        "a prune that didn't land is a failure, never a success"
    );
    assert_eq!(
        clip_state(&refused_db, "/p/beach.jpg").0,
        1,
        "the refused volume still holds its embedding"
    );
    assert_eq!(
        clip_state(&media_db_path(data_dir, &test_volume_id("root")), "/p/beach.jpg"),
        (0, String::new()),
        "the other volume's prune still landed"
    );
}

#[test]
fn delete_clip_model_removes_the_model_and_every_volumes_embeddings() {
    use crate::media_index::clip::{install, pins};
    // Two enriched volumes, each with a CLIP embedding + stamp, plus a fake installed
    // model on disk (both towers). Deleting must remove the model dir (status →
    // not-installed) AND every volume's CLIP rows, while keeping the Vision side.
    let dir = tempfile::tempdir().expect("temp");
    let data_dir = dir.path();
    for vid in ["root", "testshare"] {
        let writer = media_writer(data_dir, &test_volume_id(vid));
        writer
            .upsert(
                MediaStatusRow {
                    path: "/p/beach.jpg".to_string(),
                    mtime: Some(1),
                    size: Some(10),
                    media_kind: MediaKind::Image,
                    state: EnrichmentState::Done,
                    engine_version: "e1".to_string(),
                    clip_stamp: String::new(),
                },
                Some(crate::media_index::writer::UpsertAnalysis::ocr_only("beach text")),
            )
            .expect("seed vision");
        writer
            .upsert_clip("/p/beach.jpg".to_string(), "clip-v1".to_string(), Some(vec![1.0, 0.0]))
            .expect("seed clip");
        writer.flush_blocking().expect("flush");
        writer.shutdown();
    }
    // Fake an installed model (both towers) so status reads installed.
    let model_dir = pins::clip_model_dir(data_dir);
    for tower in pins::CLIP_TOWERS {
        std::fs::create_dir_all(model_dir.join(tower.package_dir)).expect("mk tower dir");
        crate::media_index::clip::identity::mark_current_for_test(&model_dir, tower);
    }
    assert!(install::is_installed(data_dir), "the fake model reads as installed");
    // A partial upgrade download beside it goes too.
    let staging = data_dir.join("clip-model.staging");
    std::fs::create_dir_all(&staging).expect("mk staging");
    std::fs::write(staging.join("clip-image.mlpackage.zip"), b"partial").expect("partial archive");

    let backend: std::sync::Arc<dyn crate::media_index::backend::VisionBackend> =
        std::sync::Arc::new(FakeVisionBackend::new());
    let scheduler = super::MediaScheduler::new(data_dir.to_path_buf(), backend);

    let removed = scheduler.delete_clip_model().expect("every volume's prune lands");
    assert_eq!(removed, 2, "one CLIP embedding removed per volume");
    assert!(!staging.exists(), "the partial download is removed with the model");

    // Status transitions back to not-installed (the on-disk artifacts are gone).
    assert!(
        !install::is_installed(data_dir),
        "the model dir is gone ⇒ status is no longer installed"
    );
    // Every volume's CLIP rows are gone and stamps reset, Vision kept.
    for vid in ["root", "testshare"] {
        let db_path = media_db_path(data_dir, &test_volume_id(vid));
        assert_eq!(
            clip_state(&db_path, "/p/beach.jpg"),
            (0, String::new()),
            "{vid}: clip embedding gone + stamp reset (re-install re-embeds)"
        );
        let index = MediaIndex::open(data_dir, &test_volume_id(vid));
        assert_eq!(
            index.search_ocr("beach", 10).expect("ocr").len(),
            1,
            "{vid}: Vision OCR survives the CLIP-model delete"
        );
    }
}

/// A camera RAW the index read before it named the type to ImageIO is read once more, for text
/// and embedding both, whether that read failed or stored its tiny embedded picture. Every
/// other photo keeps its entry, a failed one too: nobody's library is read again.
#[test]
fn a_raw_read_without_its_type_is_read_once_more_and_nothing_else_is() {
    use crate::media_index::backend::VisionBackend as _;
    let dir = tempfile::tempdir().expect("temp");
    let db_path = media_db_path(dir.path(), &test_volume_id("root"));
    let writer = media_writer(dir.path(), &test_volume_id("root"));
    let backend = FakeVisionBackend::new();
    let stamp = backend.analysis_stamp();
    let paths = ["/p/failed.pef", "/p/tiny.NEF", "/p/failed.jpg", "/p/good.cr3"];
    let images: Vec<ImageEntry> = paths.iter().map(|path| image(path)).collect();
    // The rows as an older build left them: the plain stamps, on every format.
    let older: HashMap<String, MediaStatusRow> = images
        .iter()
        .map(|image| {
            let state = if image.path.contains("failed") {
                EnrichmentState::Failed
            } else {
                EnrichmentState::Done
            };
            let mut row = super::enrich::status_row(image, state, &stamp);
            row.clip_stamp = "clip-v1".to_string();
            (image.path.clone(), row)
        })
        .collect();

    let summary = clip_pass(&images, &older, &backend, &writer, Some("clip-v1"));
    writer.flush_blocking().expect("flush");
    assert_eq!(summary.enriched, 2, "the two RAWs that need their type, and only those");

    let statuses = load_statuses(dir.path(), &test_volume_id("root"));
    let mut read_again: Vec<&str> = statuses.keys().map(String::as_str).collect();
    read_again.sort_unstable();
    assert_eq!(read_again, ["/p/failed.pef", "/p/tiny.NEF"]);
    for path in read_again {
        assert_eq!(statuses[path].state, EnrichmentState::Done, "{path}");
        assert_eq!(clip_state(&db_path, path).0, 1, "{path} has its embedding");
    }

    let raws = &images[..2];
    let summary = clip_pass(raws, &statuses, &backend, &writer, Some("clip-v1"));
    assert_eq!(summary.enriched, 0, "once is enough");
    writer.shutdown();
}
