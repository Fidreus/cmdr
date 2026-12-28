//! Every kind of live change, one at a time, against a recount: after each, every
//! folder's stored totals have to be what adding up its contents gives.

use super::*;
use crate::indexing::stress_test_helpers::check_db_consistency;
use crate::indexing::writer::entry_fixtures::{dir_entry, file_entry};

/// What a change says about a file, a folder, or a link. The sizes are the logical and
/// the physical one, which differ here so mixing them up shows.
fn upsert(parent_id: i64, name: &str, kind: Kind) -> WriteMessage {
    let sizes = match kind {
        Kind::File(logical, physical) => Some((logical, physical)),
        Kind::Folder | Kind::Link => None,
    };
    WriteMessage::UpsertEntryV2 {
        parent_id,
        name: name.into(),
        is_directory: matches!(kind, Kind::Folder),
        is_symlink: matches!(kind, Kind::Link),
        logical_size: sizes.map(|(logical, _)| logical),
        physical_size: sizes.map(|(_, physical)| physical),
        modified_at: None,
        inode: None,
        nlink: None,
        tags: None,
    }
}

enum Kind {
    File(u64, u64),
    Folder,
    Link,
}

#[test]
fn every_live_change_leaves_every_folder_exact() {
    use Kind::{File, Folder, Link};
    let (db_path, _dir) = setup_db();
    let writer = IndexWriter::spawn(&db_path, crate::NoopEventSink::shared()).unwrap();
    // `top`(10) → `sub`(11) → `note.txt`(12); `other`(20) → `empty`(21), beside `top`.
    writer
        .send(WriteMessage::InsertEntriesV2(vec![
            dir_entry(10, ROOT_ID, "top"),
            dir_entry(11, 10, "sub"),
            file_entry(12, 11, "note.txt", 100),
            dir_entry(20, ROOT_ID, "other"),
            dir_entry(21, 20, "empty"),
        ]))
        .unwrap();
    writer
        .send(WriteMessage::ComputeAllAggregates { source: AggSource::Sql })
        .unwrap();
    writer.flush_blocking().unwrap();
    let conn = IndexStore::open_write_connection(&db_path).unwrap();
    check_db_consistency(&conn);

    let id_of = |parent: i64, name: &str| IndexStore::resolve_component(&conn, parent, name).unwrap().unwrap();
    let after = |change: &str, message: WriteMessage| {
        writer.send(message).unwrap();
        writer.flush_blocking().unwrap();
        // It says which folder is off; this says after what.
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| check_db_consistency(&conn)))
            .unwrap_or_else(|_| panic!("the totals are off after {change}"));
    };

    after("a file grows", upsert(11, "note.txt", File(5_000, 8_192)));
    after(
        "a file takes less disk at the same length",
        upsert(11, "note.txt", File(5_000, 4_096)),
    );
    after(
        "a file gets longer in the same blocks",
        upsert(11, "note.txt", File(5_001, 4_096)),
    );
    after("a file becomes a link", upsert(11, "note.txt", Link));
    after("a link becomes a file", upsert(11, "note.txt", File(70, 4_096)));
    after("a file arrives", upsert(11, "data.bin", File(900, 1_024)));
    after("a folder arrives", upsert(11, "fresh", Folder));
    after("a link arrives", upsert(11, "link", Link));
    after(
        "a folder with all that moves",
        WriteMessage::MoveEntryV2 {
            entry_id: 11,
            new_parent_id: 20,
            new_name: "moved".into(),
        },
    );
    after(
        "a file moves",
        WriteMessage::MoveEntryV2 {
            entry_id: 12,
            new_parent_id: 10,
            new_name: "note.txt".into(),
        },
    );
    after(
        "a link reported as a folder goes",
        WriteMessage::DeleteSubtreeById(id_of(11, "link")),
    );
    after(
        "an empty folder reported as a file goes",
        WriteMessage::DeleteEntryById(21),
    );
    after("a file goes", WriteMessage::DeleteEntryById(12));
    after("a folder becomes a file", upsert(20, "moved", File(33, 512)));
    after("a file becomes a folder", upsert(20, "moved", Folder));
    after("a folder goes", WriteMessage::DeleteSubtreeById(20));

    writer.shutdown();
}
