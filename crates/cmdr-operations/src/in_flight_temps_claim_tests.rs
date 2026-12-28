//! Only one claim per engine reads, starts over, or sweeps a ledger file, and an
//! engine that never claims leaves every ledger file alone: the type-level
//! stand-in for the one process-wide ledger a second engine could otherwise
//! replay mid-copy.

use std::path::Path;
use std::time::Duration;

use cmdr_fs::ignore_poison::IgnorePoison;

use super::super::host::OperationErrorReport;
use super::super::testing::TestOperations;
use super::{AlreadyClaimed, Ledger, STORE_FILENAME, TempHome, register};
use cmdr_fs::testing::TestDir;

/// A previous run's ledger in `data_dir` holding one live temp at `temp`, the
/// file still on disk: what a crash mid-copy leaves for the next launch.
fn crashed_run_with_a_live_temp(data_dir: &Path, temp: &Path) -> Vec<u8> {
    std::fs::write(temp, b"partial bytes").expect("the temp is on disk");
    let previous_run = Ledger::recording_in(data_dir);
    let state = TestOperations::new().new_operation_state(Duration::from_millis(50));
    let state = state.with_in_flight_ledger(previous_run.clone());
    register(&state, temp, Some(TempHome::LocalFs));
    previous_run.die();
    std::fs::read(data_dir.join(STORE_FILENAME)).expect("the ledger file is on disk")
}

#[test]
fn a_second_claim_on_one_engine_is_refused_and_leaves_the_ledger_file_as_it_is() {
    let dir = TestDir::new("ledger-second-claim");
    let engine = TestOperations::new();
    engine
        .claim_ledger(Some(&*dir))
        .expect("the first claim is the engine's")
        .wait();
    let temp = dir.join("photo.jpg.cmdr-tmp-11111111-1111-1111-1111-111111111111");
    let state = engine.new_operation_state(Duration::from_millis(50));
    register(&state, &temp, Some(TempHome::LocalFs));
    engine.flush_in_flight_temps();
    let after_first = std::fs::read(dir.join(STORE_FILENAME)).expect("the claimed ledger file");

    assert_eq!(engine.claim_ledger(Some(&*dir)).err(), Some(AlreadyClaimed));
    assert_eq!(
        std::fs::read(dir.join(STORE_FILENAME)).expect("the ledger file"),
        after_first,
        "a refused claim neither starts over nor replays the live ledger"
    );
}

/// The launch leaves nothing of a record it swept in the log, so it's never replayed
/// again. Regression anchor: Windows refused the old truncate on the append
/// handle and dropped the error, so every launch replayed every record the log
/// ever held, and the log only grew (`log_writer::open_emptied`).
#[test]
fn a_launch_that_swept_everything_leaves_an_empty_ledger() {
    let dir = TestDir::new("ledger-launch-empties");
    let temp = dir.join("song.mp3.cmdr-tmp-44444444-4444-4444-4444-444444444444");
    let crashed = crashed_run_with_a_live_temp(&dir, &temp);
    assert_eq!(Ledger::replay_log(&dir).len(), 1, "the crashed run left one record");

    let first = TestOperations::new();
    first.claim_ledger(Some(&*dir)).expect("the first launch claims").wait();
    first.flush_in_flight_temps();
    assert!(!temp.exists(), "the first launch swept the temp");
    drop(first);

    assert!(
        Ledger::replay_log(&dir).is_empty(),
        "the second launch replays nothing: the first settled its one record"
    );
    // A retire line alone replays as nothing either way, so the bytes are what
    // tell a log that started over from one that kept growing: the crashed run's
    // record line must be gone.
    let after = std::fs::read(dir.join(STORE_FILENAME)).expect("the ledger file");
    assert!(
        !after.windows(crashed.len()).any(|line| line == crashed.as_slice()),
        "the first launch started the log over once it was done, got {:?}",
        String::from_utf8_lossy(&after)
    );
    let second = TestOperations::new();
    second
        .claim_ledger(Some(&*dir))
        .expect("the second launch claims")
        .wait();
    second.flush_in_flight_temps();
    assert!(Ledger::replay_log(&dir).is_empty(), "and stays empty");
}

/// ❗ A launch that ends before its sweep is through leaves every record it didn't settle: the log
/// names all of them from the moment the claim opens it, one that waits for its drive included.
#[test]
fn a_launch_that_ends_early_leaves_the_rest_to_the_next_one() {
    let dir = TestDir::new("ledger-launch-ends-early");
    let previous_run = Ledger::recording_in(&dir);
    let state = TestOperations::new().new_operation_state(Duration::from_millis(50));
    let state = state.with_in_flight_ledger(previous_run.clone());
    let temp = dir.join("song.mp3.cmdr-tmp-55555555-5555-5555-5555-555555555555");
    register(&state, &temp, Some(TempHome::LocalFs));
    let away = Path::new("/photo.jpg.cmdr-tmp-66666666-6666-6666-6666-666666666666");
    register(&state, away, Some(TempHome::Volume("nas-away")));
    previous_run.die();
    let crashed = Ledger::replay_log(&dir);
    assert_eq!(crashed.len(), 2);

    let opened = super::log_writer::open_holding(&dir.join(STORE_FILENAME), &super::whole_log(&crashed));
    drop(opened.expect("the log opens"));

    assert_eq!(
        Ledger::replay_log(&dir),
        crashed,
        "nothing swept yet, and nothing forgotten"
    );
}

/// Where the log can't start over (its scratch name is taken by a folder here), it goes on as it is,
/// the half line it stopped in included.
#[test]
fn a_log_that_cant_start_over_keeps_every_record_and_takes_new_ones() {
    let dir = TestDir::new("ledger-cant-start-over");
    let temp = dir.join("a.bin.cmdr-tmp-77777777-7777-7777-7777-777777777777");
    let whole = crashed_run_with_a_live_temp(&dir, &temp);
    let path = dir.join(STORE_FILENAME);
    std::fs::write(&path, [&whole[..], b"A{\"kind\":"].concat()).expect("a torn last line");
    std::fs::create_dir(dir.join(format!("{STORE_FILENAME}.compacting"))).expect("the folder in the way");
    let crashed = Ledger::replay_log(&dir);

    let log = super::log_writer::open_holding(&path, &super::whole_log(&crashed)).expect("the log opens");
    let writer = super::log_writer::LogWriter::spawn(log, path).expect("the writer starts");
    let other = String::from_utf8(whole).expect("text").replace("a.bin", "b.bin");
    writer.append(other.into_bytes());
    drop(writer);

    let now = Ledger::replay_log(&dir);
    assert!(
        now.len() == 2 && crashed.iter().all(|record| now.contains(record)),
        "{now:?}"
    );
}

/// ❗ A full disk can cut a line in the middle of a letter. The half line reads as nothing, and every
/// record around it still counts.
#[test]
fn a_line_cut_inside_a_letter_costs_no_other_record() {
    let dir = TestDir::new("ledger-cut-letter");
    let temp = dir.join("a.bin.cmdr-tmp-88888888-8888-8888-8888-888888888888");
    let whole = crashed_run_with_a_live_temp(&dir, &temp);
    let later = String::from_utf8(whole.clone())
        .expect("text")
        .replace("a.bin", "b.bin");
    let cut = "A2{\"kind\":\"volume_aside\",\"destination\":\"/é".as_bytes();
    let cut = &cut[..cut.len() - 1];
    assert!(std::str::from_utf8(cut).is_err(), "cut inside the last letter");
    let log = [&whole[..], cut, b"\n", later.as_bytes()].concat();
    std::fs::write(dir.join(STORE_FILENAME), log).expect("the log");

    assert_eq!(Ledger::replay_log(&dir).len(), 2);
}

/// ❗ Opening a log that can't start over needs no room on the disk: a full one would otherwise leave
/// the whole session with no ledger, long after there's room again.
#[test]
fn a_log_that_cant_start_over_opens_without_a_write() {
    let dir = TestDir::new("ledger-opens-on-a-full-disk");
    let temp = dir.join("a.bin.cmdr-tmp-99999999-9999-9999-9999-999999999999");
    let whole = crashed_run_with_a_live_temp(&dir, &temp);
    let path = dir.join(STORE_FILENAME);
    std::fs::create_dir(dir.join(format!("{STORE_FILENAME}.compacting"))).expect("the folder in the way");

    let log = super::log_writer::open_holding(&path, &whole);

    assert!(log.is_ok());
    assert_eq!(std::fs::read(&path).expect("the log"), whole);
}

/// ❗ A log that's there and won't read isn't an empty one: a launch adds to it, and never writes it
/// anew, so what it holds is still there for one that can read it.
#[cfg(unix)]
#[test]
fn a_log_that_wont_read_keeps_what_it_holds() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = TestDir::new("ledger-wont-read");
    let temp = dir.join("a.bin.cmdr-tmp-88888888-8888-8888-8888-888888888888");
    crashed_run_with_a_live_temp(&dir, &temp);
    let path = dir.join(STORE_FILENAME);
    let allow = |mode| std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).expect("a mode");
    allow(0o200);

    let engine = TestOperations::new();
    engine.claim_ledger(Some(&*dir)).expect("the claim").wait();
    let state = engine.new_operation_state(Duration::from_millis(50));
    let own = dir.join("b.bin.cmdr-tmp-77777777-7777-7777-7777-777777777777");
    register(&state, &own, Some(TempHome::LocalFs));
    engine.flush_in_flight_temps();

    allow(0o600);
    assert!(temp.exists(), "nothing was swept unread");
    assert_eq!(Ledger::replay_log(&dir).len(), 2);
}

#[test]
fn an_engine_that_never_claims_leaves_another_runs_ledger_and_its_temps_alone() {
    let dir = TestDir::new("ledger-unclaimed-engine");
    let temp = dir.join("clip.mov.cmdr-tmp-22222222-2222-2222-2222-222222222222");
    let before = crashed_run_with_a_live_temp(&dir, &temp);

    // A second engine (a test's, a duplicate that lost the install) runs and
    // records, but never claims.
    let unclaimed = TestOperations::new();
    let state = unclaimed.new_operation_state(Duration::from_millis(50));
    let own_temp = dir.join("other.bin.cmdr-tmp-33333333-3333-3333-3333-333333333333");
    register(&state, &own_temp, Some(TempHome::LocalFs));
    unclaimed.flush_in_flight_temps();
    drop(unclaimed);

    assert_eq!(
        std::fs::read(dir.join(STORE_FILENAME)).expect("the ledger file"),
        before,
        "an unclaimed engine never starts over, appends to, or replays a ledger file"
    );
    assert!(temp.exists(), "nor sweeps the temp another run recorded");
}

#[test]
fn a_claim_with_no_data_dir_runs_unpersisted_and_raises_one_error_report() {
    let engine = TestOperations::new();

    engine.claim_ledger(None).expect("the claim is taken").wait();

    let reports = engine.events().error_reports.lock_ignore_poison();
    assert!(
        matches!(reports.as_slice(), [OperationErrorReport::LedgerUnpersisted]),
        "exactly one report, saying the ledger isn't kept: {reports:?}"
    );
    drop(reports);
    let dir = TestDir::new("ledger-no-data-dir");
    assert_eq!(
        engine.claim_ledger(Some(&*dir)).err(),
        Some(AlreadyClaimed),
        "the claim is spent: no later data dir can replay anything"
    );
    assert!(!dir.join(STORE_FILENAME).exists());
}
