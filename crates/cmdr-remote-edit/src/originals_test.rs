use std::fs;

use cmdr_fs::testing::TestDir;

use super::*;

const FOUR_HOURS: Duration = Duration::from_secs(4 * 3_600);
const HOUR: u64 = 3_600_000;

fn entry(id: &str) -> LogEntryId {
    LogEntryId::try_from(id.to_string()).expect("an id")
}

fn expired(removed: &[&str], next_due: Option<Millis>) -> Expired {
    Expired {
        removed: removed.iter().map(|id| entry(id)).collect(),
        next_due,
    }
}

fn rig() -> (TestDir, Originals, PathBuf) {
    let dir = TestDir::new("remote_edit_originals");
    let originals = Originals::new(dir.join("originals"));
    let copy = dir.join("site.conf");
    fs::write(&copy, "original").expect("written");
    (dir, originals, copy)
}

#[test]
fn an_original_stays_what_it_was() {
    let (_dir, originals, copy) = rig();
    originals
        .keep(&entry("a"), &copy, ContentHash::of(b"original"))
        .unwrap();
    fs::write(&copy, "edited").unwrap();
    let kept = originals.find(&entry("a")).unwrap();
    assert_eq!(fs::read_to_string(kept).unwrap(), "original");
}

#[test]
fn a_missing_original_is_a_normal_answer() {
    let (dir, originals, copy) = rig();
    assert_eq!(originals.find(&entry("a")), None);
    originals
        .keep(&entry("a"), &copy, ContentHash::of(b"original"))
        .unwrap();
    // The OS empties its temp folder.
    dir_read::remove_dir_all(dir.join("originals")).unwrap();
    assert_eq!(originals.find(&entry("a")), None);
    originals.release(&entry("a"), Millis(1)).unwrap();
    originals.clear(&entry("a"));
    assert_eq!(
        originals.expire(&HashSet::new(), FOUR_HOURS, Millis(1)),
        expired(&[], None)
    );
    originals
        .keep(&entry("b"), &copy, ContentHash::of(b"original"))
        .unwrap();
    assert!(originals.find(&entry("b")).is_some(), "and the folder comes back");
}

#[test]
fn an_original_goes_four_hours_after_its_session_ends() {
    let (_dir, originals, copy) = rig();
    for id in ["live", "ended"] {
        originals.keep(&entry(id), &copy, ContentHash::of(b"original")).unwrap();
    }
    let live = HashSet::from([entry("live")]);
    let ended_at = 100 * HOUR;
    originals.release(&entry("ended"), Millis(ended_at)).unwrap();
    let due = Millis(ended_at + 4 * HOUR);
    assert_eq!(
        originals.expire(&live, FOUR_HOURS, Millis(due.0 - 1)),
        expired(&[], Some(due))
    );
    assert!(originals.find(&entry("ended")).is_some());
    assert_eq!(originals.expire(&live, FOUR_HOURS, due), expired(&["ended"], None));
    assert_eq!(originals.find(&entry("ended")), None);
    assert!(originals.find(&entry("live")).is_some(), "however old");
}

#[test]
fn an_original_a_crash_left_without_an_end_gets_its_hours_from_now() {
    let (_dir, originals, copy) = rig();
    originals
        .keep(&entry("a"), &copy, ContentHash::of(b"original"))
        .unwrap();
    let none = HashSet::new();
    let due = expired(&[], Some(Millis(14 * HOUR)));
    assert_eq!(originals.expire(&none, FOUR_HOURS, Millis(10 * HOUR)), due);
    assert_eq!(
        originals.expire(&none, FOUR_HOURS, Millis(11 * HOUR)),
        due,
        "counted once"
    );
}

#[test]
fn a_clock_that_went_back_starts_the_hours_over() {
    let (_dir, originals, copy) = rig();
    originals
        .keep(&entry("a"), &copy, ContentHash::of(b"original"))
        .unwrap();
    originals.release(&entry("a"), Millis(1_000 * HOUR)).unwrap();
    let due = originals.expire(&HashSet::new(), FOUR_HOURS, Millis(10 * HOUR));
    assert_eq!(due, expired(&[], Some(Millis(14 * HOUR))));
}

#[cfg(unix)] // POSIX modes and symlinks
#[test]
fn a_planted_folder_is_refused_or_closed() {
    use std::os::unix::fs::{PermissionsExt as _, symlink};

    let (dir, originals, copy) = rig();
    let elsewhere = dir.join("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    symlink(&elsewhere, dir.join("originals")).unwrap();
    assert!(
        originals
            .keep(&entry("a"), &copy, ContentHash::of(b"original"))
            .is_err(),
        "a link leads anywhere"
    );
    assert_eq!(dir_read::read_dir(&elsewhere).unwrap().count(), 0);

    fs::remove_file(dir.join("originals")).unwrap();
    fs::create_dir(dir.join("originals")).unwrap();
    fs::set_permissions(dir.join("originals"), fs::Permissions::from_mode(0o755)).unwrap();
    originals
        .keep(&entry("a"), &copy, ContentHash::of(b"original"))
        .unwrap();
    let mode = fs::metadata(dir.join("originals")).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o700);
}

#[test]
fn a_copy_somebody_saved_in_is_no_original() {
    let (_dir, originals, copy) = rig();
    fs::write(&copy, "edited").unwrap();
    assert!(
        originals
            .keep(&entry("a"), &copy, ContentHash::of(b"original"))
            .is_err()
    );
    assert_eq!(originals.find(&entry("a")), None);
}

#[test]
fn a_moved_original_is_the_other_entrys_and_its_hours_start_over() {
    let (_dir, originals, copy) = rig();
    originals
        .keep(&entry("a"), &copy, ContentHash::of(b"original"))
        .unwrap();
    originals.release(&entry("a"), Millis(1)).unwrap();
    originals.move_to(&entry("a"), &entry("b")).unwrap();
    assert_eq!(originals.find(&entry("a")), None);
    let now = Millis(100 * HOUR);
    let due = Some(Millis(104 * HOUR));
    assert_eq!(originals.expire(&HashSet::new(), FOUR_HOURS, now), expired(&[], due));
    assert!(originals.find(&entry("b")).is_some());
}
