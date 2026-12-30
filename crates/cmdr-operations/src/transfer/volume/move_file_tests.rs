//! The three steps of bringing one file home between two of this computer's drives, attacked in
//! between: what may ❌ never let the moved copy go, nor say more than is known about it.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use cmdr_fs::app_path::AppPathBuf;
use cmdr_fs::testing::TestDir;
use cmdr_fs::volume::{Volume, VolumeError};
use cmdr_local::LocalVolume;
use cmdr_operation_log::rollback::HalfMoved;
use std::ops::ControlFlow;

use super::move_file::{land_file, remove_landed_source};
use super::stream_disk::StreamDisk;
use crate::state::WriteOperationState;
use crate::testing::{TestOperations, app_path_of};

/// `there/` and `home/`, two drives, with the moved copy on the first, which reports streams.
struct Drives {
    dir: TestDir,
    there: Arc<dyn Volume>,
    home: Arc<dyn Volume>,
    // The state goes by it.
    _engine: TestOperations,
    state: Arc<WriteOperationState>,
}

impl Drives {
    fn with_a_moved_copy(bytes: &[u8]) -> Self {
        let dir = TestDir::new("move_file");
        let disk = |name: &str| -> Arc<dyn Volume> {
            std::fs::create_dir(dir.join(name)).expect("a drive");
            let host = crate::host::testing::pane_order_host();
            Arc::new(LocalVolume::local_folder(name, dir.join(name), host))
        };
        let (there, home) = (StreamDisk::over(disk("there")), disk("home"));
        std::fs::write(dir.join("there/a.bin"), bytes).expect("the moved copy");
        let engine = TestOperations::with(|builder| builder.items_on_another_disk(|_| true));
        let state = Arc::new(engine.new_operation_state(Duration::ZERO));
        Self {
            dir,
            there,
            home,
            _engine: engine,
            state,
        }
    }

    fn moved(&self) -> PathBuf {
        self.dir.join("there/a.bin")
    }

    fn at_home(&self) -> PathBuf {
        self.dir.join("home/a.bin")
    }

    fn ends(&self) -> (AppPathBuf, AppPathBuf) {
        (app_path_of(&self.moved()), app_path_of(&self.at_home()))
    }

    async fn land(&self) -> Result<HalfMoved, VolumeError> {
        let (from, to) = self.ends();
        land_file(&self.there, &from, &self.home, &to, &self.state, &|_| {
            ControlFlow::Continue(())
        })
        .await
    }

    async fn remove(&self, half: &HalfMoved) -> Result<(), Box<HalfMoved>> {
        let (from, to) = self.ends();
        remove_landed_source(&self.state, &self.there, &from, &self.home, &to, half).await
    }
}

/// ❗ Whoever hears "only the extra data wasn't copied back" may delete the moved copy. One that was
/// saved over meanwhile holds more than that, so it has to say that the two differ.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_moved_copy_that_was_saved_over_never_reads_as_lacking_only_extra_data() {
    let drives = Drives::with_a_moved_copy(b"first");
    drives
        .state
        .destination_streams
        .pretend_for_test(|item: &Path| Ok(item.components().any(|part| part.as_os_str() == "there")));
    let half = drives.land().await.expect("it comes home");
    std::fs::write(drives.moved(), b"saved since").expect("a save");

    let kept = drives.remove(&half).await.expect_err("both stay");

    assert!(!kept.holds_more, "it says that only extra data is missing");
    assert_eq!(std::fs::read(drives.moved()).expect("the save"), b"saved since");

    // Unchanged, the extra data is all it is.
    let again = Drives::with_a_moved_copy(b"first");
    again
        .state
        .destination_streams
        .pretend_for_test(|item: &Path| Ok(item.components().any(|part| part.as_os_str() == "there")));
    let half = again.land().await.expect("it comes home");
    assert!(again.remove(&half).await.expect_err("both stay").holds_more);
}

/// A name that somebody took since the planner looked keeps what's there, and the moved copy.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_name_taken_meanwhile_is_left_alone_and_says_so() {
    let drives = Drives::with_a_moved_copy(b"moved");
    std::fs::write(drives.at_home(), b"somebody else's").expect("a file");

    let refused = drives.land().await.expect_err("the name is taken");

    assert!(matches!(refused, VolumeError::AlreadyExists(_)), "{refused:?}");
    assert_eq!(std::fs::read(drives.at_home()).expect("theirs"), b"somebody else's");
    assert_eq!(std::fs::read(drives.moved()).expect("ours"), b"moved");
    let names = std::fs::read_dir(drives.dir.join("home")).expect("a list").count();
    assert_eq!(names, 1, "no scratch stays");
}

/// ❗ A read that ends early without an error (a mount that hiccups, a file that shrank for a moment)
/// lands a short file, and the moved copy then looks as it did before. The streamed way holds a file to its
/// length (`source_reads.rs`), so this one has to as well.
#[cfg(target_os = "macos")] // The chunked loop parks here; Linux and Windows copy in a call of the OS's.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_file_that_came_home_short_is_never_vouched_for() {
    use crate::transfer::chunked_copy::chunk_park;

    const MIB: usize = 1024 * 1024;
    let drives = Drives::with_a_moved_copy(&vec![7; 3 * MIB]);
    let moved = drives.moved();
    let park = chunk_park::park_after(&moved, MIB as u64);
    let shrinking = std::thread::spawn(move || {
        assert!(park.wait_until_parked(Duration::from_secs(20)).is_some(), "it parks");
        let file = std::fs::File::options().write(true).open(&moved).expect("the copy");
        file.set_len(MIB as u64).expect("shorter");
        park.release();
    });

    let half = drives.land().await.expect("it lands");
    shrinking.join().expect("it shrank");

    assert_eq!(std::fs::metadata(drives.at_home()).expect("home").len(), MIB as u64);
    assert!(half.unsynced, "a short file is taken for the whole one");
}
