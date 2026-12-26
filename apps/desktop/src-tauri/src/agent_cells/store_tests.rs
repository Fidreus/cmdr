//! What becomes of a `main.db` nothing can read.

use cmdr_agent::testing::open_main_db;
use cmdr_main_db::main_db_path;

/// A `main.db` SQLite can't parse is kept beside the new one, and the person hears once that their
/// chats reset. Which files count as unparseable is `cmdr-main-db`'s to hold.
#[test]
fn an_unparseable_main_db_is_kept_and_reported() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = main_db_path(dir.path());
    std::fs::write(&path, b"this is not a sqlite database at all").expect("write garbage");

    let notices = crate::state_recovery::testing::capture_recoveries();
    open_main_db(&path).expect("open recreates an unparseable file");

    let kept = crate::state_recovery::testing::kept_copies(&path);
    assert_eq!(kept.len(), 1, "the unreadable DB is kept beside the new one: {kept:?}");
    assert_eq!(
        std::fs::read(&kept[0]).expect("read the copy"),
        b"this is not a sqlite database at all"
    );
    let recoveries = notices.recoveries();
    assert_eq!(recoveries.len(), 1, "one notice");
    assert_eq!(recoveries[0].file, crate::state_recovery::StateFile::ChatHistory);
}
