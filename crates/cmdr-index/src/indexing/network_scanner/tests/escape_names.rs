//! A listed name holding an escape-range code point (U+10FEFF here) walks like any other,
//! on every walk: the fresh scan and the reconcile list the folder through the listed-text
//! door (`AppName::from_listed_text`), so a remote or device backend, which decodes every
//! app path through `listed_text` (#1310), lists what its row names. Read as app spelling
//! instead, U+10FEFF is a live escape for the byte `0xFF`, which no backend lists, so the
//! folder's subtree went unindexed (#1355). The cover walk's cell is in
//! `lifecycle/cover/network_tests.rs`, next to its harness.

use super::*;
use crate::indexing::network_scanner::listed_text_volume::ListedTextVolume;

/// The folder's name as the server lists it: a literal U+10FEFF.
const LISTED: &str = "x\u{10FEFF}";

/// `/LISTED/inside.txt` and `/LISTED/deeper/below.txt`, spelled as the server lists them,
/// so the walk has to go through the folder twice (its row, then a folder under it).
fn escape_tree() -> Vec<FileEntry> {
    vec![
        entry(LISTED, &format!("/{LISTED}"), true, None),
        entry("inside.txt", &format!("/{LISTED}/inside.txt"), false, Some(3)),
        entry("deeper", &format!("/{LISTED}/deeper"), true, None),
        entry("below.txt", &format!("/{LISTED}/deeper/below.txt"), false, Some(4)),
    ]
}

fn listed_volume(entries: Vec<FileEntry>) -> Arc<dyn Volume> {
    Arc::new(ListedTextVolume::new(InMemoryVolume::with_entries("Test", entries)))
}

/// The row names under the folder the server lists as [`LISTED`], keyed as the index keys
/// every listed row: by its listed name.
fn names_under_the_listed_folder(conn: &Connection) -> Vec<String> {
    let id = resolve_path(conn, &format!("/{LISTED}"))
        .expect("resolve")
        .expect("the folder keeps its row under its listed name");
    let mut names: Vec<String> = IndexStore::list_children_on(id, conn)
        .expect("list children")
        .into_iter()
        .map(|row| row.name)
        .collect();
    names.sort();
    names
}

#[tokio::test]
async fn a_fresh_walk_lists_a_folder_named_with_an_escape_range_code_point() {
    let (writer, db_path, _dir) = fresh_scan(listed_volume(escape_tree())).await;
    writer.shutdown();

    let conn = IndexStore::open_read_connection(&db_path).expect("read conn");
    assert_eq!(names_under_the_listed_folder(&conn), vec!["deeper", "inside.txt"]);
    assert!(
        resolve_path(&conn, &format!("/{LISTED}/deeper/below.txt"))
            .expect("resolve")
            .is_some(),
        "and the walk reaches a folder under it, by the path it joined"
    );
}

#[tokio::test]
async fn a_reconcile_lists_a_folder_named_with_an_escape_range_code_point() {
    // The first index saw the folder empty; the reconcile finds what landed in it since.
    let (writer, db_path, _dir) =
        fresh_scan(listed_volume(vec![entry(LISTED, &format!("/{LISTED}"), true, None)])).await;
    {
        let wconn = IndexStore::open_write_connection(&db_path).expect("write conn");
        IndexStore::bump_current_epoch(&wconn).expect("bump epoch");
    }

    reconcile_volume_via_trait(
        listed_volume(escape_tree()),
        cmdr_fs::app_path!("/").to_owned(),
        writer.clone(),
        progress(),
        CancellationToken::new(),
        ScanPacer::unpaced(),
    )
    .await
    .expect("reconcile");
    writer.flush().await.expect("flush");
    writer.shutdown();

    let conn = IndexStore::open_read_connection(&db_path).expect("read conn");
    assert_eq!(names_under_the_listed_folder(&conn), vec!["deeper", "inside.txt"]);
    assert!(
        resolve_path(&conn, &format!("/{LISTED}/deeper/below.txt"))
            .expect("resolve")
            .is_some(),
        "and the reconcile reaches a folder under it, by the path it joined"
    );
}
