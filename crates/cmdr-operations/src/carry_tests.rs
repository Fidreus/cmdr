use std::sync::Arc;

use cmdr_fs::app_path;
use cmdr_fs::app_path::AppPath;
use cmdr_fs::volume::{InMemoryVolume, ListingProgress, StreamWritten, Volume, VolumeError};

use super::*;
use crate::testing::app_path_buf;
use crate::transfer::volume::{FaultyOp, FaultyVolume};

/// A volume holding `/d/a.txt`, `/d/deep/b.txt`, and nothing else.
async fn holding_a_folder(volume: InMemoryVolume) -> Arc<InMemoryVolume> {
    volume
        .create_directory_all(app_path!("/d/deep"))
        .await
        .expect("a folder");
    for (path, bytes) in [("/d/a.txt", b"a"), ("/d/deep/b.txt", b"b")] {
        volume.create_file(&app_path_buf(path), bytes).await.expect("a file");
    }
    Arc::new(volume)
}

fn object_store() -> InMemoryVolume {
    InMemoryVolume::new("Store")
        .with_object_store_renames()
        .with_copy_within()
}

/// Stops a carry once `left` files went.
pub(crate) struct StopsAfter(std::sync::atomic::AtomicUsize);

impl StopsAfter {
    pub(crate) fn files(left: usize) -> Self {
        Self(std::sync::atomic::AtomicUsize::new(left))
    }
}

impl Along for StopsAfter {
    fn stops(&self) -> bool {
        self.0.load(std::sync::atomic::Ordering::SeqCst) == 0
    }

    fn moved(&self, _file: &AppPath) {
        self.0.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    }
}

async fn there(volume: &dyn Volume, path: &str) -> bool {
    volume.get_metadata(&app_path_buf(path)).await.is_ok()
}

/// A folder is at its new name whole, and nothing is at the old one, whether the volume renames
/// it or it goes file by file.
#[tokio::test]
async fn a_folder_arrives_whole() {
    for volume in [InMemoryVolume::new("Disk"), object_store()] {
        let volume = holding_a_folder(volume).await;

        let carried = carry(&*volume, app_path!("/d"), app_path!("/kept"), &ToTheEnd).await;

        assert_eq!(carried.expect("carried"), Carried::Whole);
        assert!(there(&*volume, "/kept/a.txt").await && there(&*volume, "/kept/deep/b.txt").await);
        assert!(!there(&*volume, "/d").await, "nothing stays behind");
    }
}

/// ❗ A name something holds is refused, ❌ never filled up beside it.
#[tokio::test]
async fn a_taken_name_is_refused() {
    for volume in [InMemoryVolume::new("Disk"), object_store()] {
        let volume = holding_a_folder(volume).await;
        volume.create_directory(app_path!("/kept")).await.expect("a folder");

        let carried = carry(&*volume, app_path!("/d"), app_path!("/kept"), &ToTheEnd).await;

        assert!(matches!(carried, Err(VolumeError::AlreadyExists(_))), "{carried:?}");
        assert!(there(&*volume, "/d/a.txt").await && !there(&*volume, "/kept/a.txt").await);
    }
}

/// A carry a stop or a refusal cut off between two files goes home again, whole.
#[tokio::test]
async fn a_carry_cut_off_halfway_goes_home_whole() {
    let volume = holding_a_folder(object_store()).await;
    let after_one = StopsAfter::files(1);
    let stopped = carry(&*volume, app_path!("/d"), app_path!("/kept"), &after_one).await;
    assert!(matches!(stopped, Err(VolumeError::Cancelled(_))), "{stopped:?}");
    assert!(
        there(&*volume, "/kept").await && there(&*volume, "/d").await,
        "it's at both names"
    );

    let back = carry_back(&*volume, app_path!("/kept"), app_path!("/d"), &ToTheEnd).await;

    assert_eq!(back.expect("back"), Carried::Whole);
    assert!(there(&*volume, "/d/a.txt").await && there(&*volume, "/d/deep/b.txt").await);
    assert!(!there(&*volume, "/kept").await);
}

/// ❗ Going home never replaces what took a name meanwhile: that file stays where it was.
#[tokio::test]
async fn going_home_keeps_what_took_a_name() {
    let volume = holding_a_folder(object_store()).await;
    carry(&*volume, app_path!("/d"), app_path!("/kept"), &ToTheEnd)
        .await
        .expect("carried");
    volume.create_directory(app_path!("/d")).await.expect("a folder");
    volume
        .create_file(app_path!("/d/a.txt"), b"newer")
        .await
        .expect("a file");

    let back = carry_back(&*volume, app_path!("/kept"), app_path!("/d"), &ToTheEnd).await;

    assert_eq!(back.expect("back"), Carried::InPart);
    let newer = volume.get_metadata(app_path!("/d/a.txt")).await.expect("there");
    assert_eq!(newer.size, Some(5), "the newer file");
    assert!(
        there(&*volume, "/kept/a.txt").await,
        "and ours, still at its other name"
    );
    assert!(there(&*volume, "/d/deep/b.txt").await);
}

/// A volume's own refusal is the answer, and nothing goes file by file on a volume that renames.
#[tokio::test]
async fn a_refused_rename_stays_a_refusal() {
    let disk = holding_a_folder(InMemoryVolume::new("Disk")).await;
    let volume = FaultyVolume::wrapping(disk).failing_call(FaultyOp::Rename, 1, VolumeError::NotSupported);

    let carried = carry(&volume, app_path!("/d"), app_path!("/kept"), &ToTheEnd).await;

    assert!(matches!(carried, Err(VolumeError::NotSupported)), "{carried:?}");
    assert!(there(&volume, "/d/a.txt").await && !there(&volume, "/kept").await);
}

/// The kept names: an original keeps its extension last, a folder's part takes the suffix last,
/// and a taken name goes on to the next number.
#[tokio::test]
async fn an_entry_kept_beside_its_name_says_what_it_is() {
    let volume = InMemoryVolume::new("Disk");
    let keep = |from: &'static str, beside| {
        let volume = &volume;
        async move {
            let from: &AppPath = &app_path_buf(from);
            let kept = keep_beside(volume, from, app_path!("/v1.2"), beside, &ToTheEnd, &NobodyToTell).await;
            kept.map(|kept| kept.at.wire().into_owned())
        }
    };
    for (beside, names) in [
        (Beside::Recovered, ["/v1 (recovered).2", "/v1 (recovered) (1).2"]),
        (Beside::Unfinished, ["/v1.2 (unfinished)", "/v1.2 (unfinished) (1)"]),
    ] {
        for name in names {
            volume.create_directory(app_path!("/x")).await.expect("a folder");
            assert_eq!(keep("/x", beside).await.as_deref(), Some(name));
        }
    }
}

/// A store whose every file is too big to rename in one call, as S3's past 64 MiB: it copies one on
/// the server, and refuses a copy onto a taken name.
struct BigObjects {
    inner: Arc<InMemoryVolume>,
    /// How many bytes each copy comes out short of its source.
    short_by: u64,
    /// What another app saves over the original while it's being copied.
    saved_meanwhile: Option<&'static [u8]>,
    /// It gives no file a date.
    undated: bool,
}

crate::forward_volume_methods!(impl Volume for BigObjects, inner => every_other_method {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn rename<'a>(
        &'a self,
        _from: &'a AppPath,
        _to: &'a AppPath,
        _force: bool,
    ) -> Pin<Box<dyn Future<Output = Result<(), VolumeError>> + Send + 'a>> {
        Box::pin(async { Err(VolumeError::NotSupported) })
    }

    fn renames_can_copy(&self) -> bool {
        true
    }

    fn get_metadata<'a>(
        &'a self,
        path: &'a AppPath,
    ) -> Pin<Box<dyn Future<Output = Result<FileEntry, VolumeError>> + Send + 'a>> {
        Box::pin(async move {
            let mut entry = self.inner.get_metadata(path).await?;
            if self.undated {
                entry.modified_at = None;
            }
            Ok(entry)
        })
    }

    fn copy_on_server<'a>(
        &'a self,
        _source: &'a dyn Volume,
        from: &'a AppPath,
        to: &'a AppPath,
        mode: WriteMode,
        _progress: &'a dyn ServerCopyProgress,
    ) -> Pin<Box<dyn Future<Output = Result<StreamWritten, VolumeError>> + Send + 'a>> {
        Box::pin(async move {
            assert!(mode.refuses_occupied(), "a copy that could replace something");
            let size = self.inner.get_metadata(from).await?.size.unwrap_or(0);
            let bytes = vec![b'x'; usize::try_from(size - self.short_by).expect("small")];
            self.inner.create_file(to, &bytes).await?;
            if let Some(saved) = self.saved_meanwhile {
                self.inner.replace_file_from_outside(from, saved.to_vec(), 4_000_000_000);
            }
            Ok(StreamWritten::nothing_refused(size))
        })
    }
});

/// A file too big for one call is copied on the server, and its original goes only after the copy
/// is there in full.
#[tokio::test]
async fn a_file_too_big_to_rename_is_copied_then_deleted() {
    for (short_by, arrives) in [(0, true), (1, false)] {
        let inner = holding_a_folder(InMemoryVolume::new("Store")).await;
        let volume = BigObjects {
            inner,
            short_by,
            saved_meanwhile: None,
            undated: false,
        };

        let carried = carry(&volume, app_path!("/d/a.txt"), app_path!("/a"), &ToTheEnd).await;

        assert_eq!(carried.is_ok(), arrives, "{carried:?}");
        assert_eq!(
            there(&volume, "/d/a.txt").await,
            !arrives,
            "the original goes only for a whole copy"
        );
    }
}

/// ❗ A save that arrives while the server copies is in the original alone, so the original stays, and
/// the copy of what it was goes. Of another size or of the same one.
#[tokio::test]
async fn a_file_saved_while_it_was_copied_stays() {
    for saved in [&b"saved"[..], b"s"] {
        let inner = holding_a_folder(InMemoryVolume::new("Store")).await;
        let volume = BigObjects {
            inner,
            short_by: 0,
            saved_meanwhile: Some(saved),
            undated: false,
        };

        let carried = carry(&volume, app_path!("/d/a.txt"), app_path!("/a"), &ToTheEnd).await;

        assert_eq!(carried.expect("nothing failed"), Carried::Stayed);
        let original = volume.get_metadata(app_path!("/d/a.txt")).await.expect("it's there");
        assert_eq!(original.size, Some(saved.len() as u64));
        assert!(!there(&volume, "/a").await, "the outdated copy is gone");
    }
}

/// ❗ A lone file that stayed where it was has no new name to tell anyone: nothing is there. And one
/// copy is all it costs, ❌ never one for each name there is.
#[tokio::test]
async fn a_lone_file_that_stayed_is_kept_nowhere_else() {
    let inner = holding_a_folder(InMemoryVolume::new("Store")).await;
    let volume = BigObjects {
        inner,
        short_by: 0,
        saved_meanwhile: Some(b"s"),
        undated: false,
    };
    let (from, name) = (app_path!("/d/a.txt"), app_path!("/a.txt"));

    let kept = keep_beside(&volume, from, name, Beside::Recovered, &ToTheEnd, &NobodyToTell).await;

    assert!(kept.is_none(), "named {:?}", kept.map(|kept| kept.at));
    assert!(there(&volume, "/d/a.txt").await && !there(&volume, "/a (recovered).txt").await);
}

/// Without a date a save can't show, so nothing proves that the original may go: it stays, whole, and
/// no copy of it is left over.
#[tokio::test]
async fn a_file_on_a_store_without_dates_stays() {
    let inner = holding_a_folder(InMemoryVolume::new("Store")).await;
    let volume = BigObjects {
        inner,
        short_by: 0,
        saved_meanwhile: None,
        undated: true,
    };

    let lone = carry(&volume, app_path!("/d/a.txt"), app_path!("/a"), &ToTheEnd).await;
    let folder = carry(&volume, app_path!("/d"), app_path!("/kept"), &ToTheEnd).await;

    assert_eq!(lone.expect("nothing failed"), Carried::Stayed);
    assert_eq!(folder.expect("nothing failed"), Carried::InPart);
    assert!(there(&volume, "/d/a.txt").await && there(&volume, "/d/deep/b.txt").await);
    assert!(!there(&volume, "/a").await && !there(&volume, "/kept/a.txt").await);
}

/// Goes along the way a run that reviewed the folder does: each file has to be `reviewed` at this
/// date and size.
struct Reviewed {
    at: u64,
    size: u64,
}

impl Along for Reviewed {
    fn asks_again(&self) -> bool {
        true
    }

    fn takes(&self, file: &FileEntry) -> bool {
        file.modified_at == Some(self.at) && file.size == Some(self.size)
    }
}

/// A store where another app saves `victim` again, as long as before, right after the first folder
/// was listed.
struct SavedOnceListed {
    inner: Arc<InMemoryVolume>,
    victim: &'static AppPath,
    saved: std::sync::atomic::AtomicBool,
}

crate::forward_volume_methods!(impl Volume for SavedOnceListed, inner => every_other_method {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn list_directory<'a>(
        &'a self,
        path: &'a AppPath,
        on_progress: Option<&'a (dyn Fn(ListingProgress) + Sync)>,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<FileEntry>, VolumeError>> + Send + 'a>> {
        Box::pin(async move {
            let listed = self.inner.list_directory(path, on_progress).await;
            if !self.saved.swap(true, std::sync::atomic::Ordering::SeqCst) {
                self.inner.replace_file_from_outside(self.victim, b"s".to_vec(), 4_000_000_000);
            }
            listed
        })
    }
});

/// ❗ A file saved again after its folder was listed stays, also at the same size, and the rest goes.
#[tokio::test]
async fn a_file_saved_after_its_folder_was_listed_stays() {
    const REVIEWED: u64 = 1_700_000_000;
    let inner = holding_a_folder(object_store()).await;
    for path in ["/d/a.txt", "/d/deep/b.txt"] {
        inner.set_modified_at(&app_path_buf(path), Some(REVIEWED));
    }
    let volume = SavedOnceListed {
        inner,
        victim: app_path!("/d/a.txt"),
        saved: false.into(),
    };

    let along = Reviewed { at: REVIEWED, size: 1 };
    let carried = carry(&volume, app_path!("/d"), app_path!("/kept"), &along).await;

    assert_eq!(carried.expect("nothing failed"), Carried::InPart);
    assert!(there(&volume, "/d/a.txt").await, "the save stays where it was made");
    assert!(!there(&volume, "/kept/a.txt").await);
    assert!(there(&volume, "/kept/deep/b.txt").await, "what nobody touched goes");
}

/// A store that tells of a save during its own rename leaves that file where it was.
#[tokio::test]
async fn a_file_its_store_saw_saved_during_the_rename_stays() {
    for (whole, nth, stays) in [("/d", 2, Carried::InPart), ("/d/a.txt", 1, Carried::Stayed)] {
        let inner = holding_a_folder(object_store()).await;
        let volume =
            FaultyVolume::wrapping(inner).failing_call(FaultyOp::Rename, nth, VolumeError::SourceChanged("a".into()));

        let carried = carry(&volume, &app_path_buf(whole), app_path!("/kept"), &ToTheEnd).await;

        assert_eq!(carried.expect("nothing failed"), stays, "{whole}");
        assert!(there(&volume, "/d/a.txt").await, "{whole}");
    }
}

/// An object store that holds a file to its row by itself, and counts the listings it's asked for.
struct HoldsToTheRow {
    inner: Arc<InMemoryVolume>,
    listings: std::sync::atomic::AtomicUsize,
}

crate::forward_volume_methods!(impl Volume for HoldsToTheRow, inner => every_other_method {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn list_directory<'a>(
        &'a self,
        path: &'a AppPath,
        on_progress: Option<&'a (dyn Fn(ListingProgress) + Sync)>,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<FileEntry>, VolumeError>> + Send + 'a>> {
        self.listings.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.inner.list_directory(path, on_progress)
    }

    fn list_files_again<'a>(
        &'a self,
        dir: &'a AppPath,
        files: &'a [AppPathBuf],
    ) -> Pin<Box<dyn Future<Output = Result<Vec<FileEntry>, VolumeError>> + Send + 'a>> {
        self.listings.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.inner.list_files_again(dir, files)
    }

    fn rename_as_listed<'a>(
        &'a self,
        from: &'a AppPath,
        to: &'a AppPath,
        _row: &'a FileEntry,
    ) -> Pin<Box<dyn Future<Output = Result<AsListed, VolumeError>> + Send + 'a>> {
        Box::pin(async move { self.inner.rename(from, to, false).await.map(|()| AsListed::Renamed) })
    }
});

/// ❗ Where the rename itself holds a file to its row, no file costs a listing of its own: a folder of
/// ten thousand would cost ten thousand.
#[tokio::test]
async fn a_store_that_holds_files_to_their_rows_is_asked_for_no_other() {
    const REVIEWED: u64 = 1_700_000_000;
    let along = Reviewed { at: REVIEWED, size: 1 };
    let mut listings = Vec::new();
    for files in [1, 9] {
        let inner = Arc::new(object_store());
        inner.create_directory(app_path!("/d")).await.expect("a folder");
        for n in 0..files {
            let path = app_path_buf(&format!("/d/{n}.txt"));
            inner.create_file(&path, b"x").await.expect("a file");
            inner.set_modified_at(&path, Some(REVIEWED));
        }
        let volume = HoldsToTheRow {
            inner,
            listings: 0.into(),
        };

        let carried = carry(&volume, app_path!("/d"), app_path!("/kept"), &along).await;

        assert_eq!(carried.expect("nothing failed"), Carried::Whole);
        listings.push(volume.listings.into_inner());
    }
    assert_eq!(listings[0], listings[1]);
}

/// A copy the store couldn't take back is something at the new name, so the carry isn't "nothing went".
#[tokio::test]
async fn a_copy_that_stays_at_the_new_name_counts_as_a_part() {
    for whole in ["/d", "/d/a.txt"] {
        let copy_stays = VolumeError::SourceChangedCopyStays {
            path: "a".into(),
            copy: "b".into(),
        };
        let nth = if whole == "/d" { 2 } else { 1 };
        let volume = FaultyVolume::wrapping(holding_a_folder(object_store()).await).failing_call(
            FaultyOp::Rename,
            nth,
            copy_stays,
        );

        let carried = carry(&volume, &app_path_buf(whole), app_path!("/kept"), &ToTheEnd).await;

        assert_eq!(carried.expect("nothing failed"), Carried::InPart, "{whole}");
        assert!(there(&volume, "/d/a.txt").await, "{whole}");
    }
}
