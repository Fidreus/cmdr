//! A temp whose folder was renamed goes, and nothing that only looks like one does.

use std::sync::Arc;

use cmdr_fs::app_path;
use cmdr_fs::app_path::AppPath;
use cmdr_fs::volume::{InMemoryVolume, Volume, VolumeError};

use super::*;
use crate::transfer::volume::stats_through_links::StatsThroughLinks;

pub(crate) async fn share(folders: &[&AppPath], files: &[&AppPath]) -> Arc<InMemoryVolume> {
    let share = Arc::new(InMemoryVolume::new("Testnas"));
    for folder in folders {
        share.create_directory(folder).await.expect("a folder");
    }
    for file in files {
        share.create_file(file, b"half").await.expect("a file");
    }
    share
}

/// Every file on `share`, sorted.
pub(crate) async fn files_on(share: &InMemoryVolume) -> Vec<String> {
    let mut files = Vec::new();
    let mut folders = vec![app_path!("/").to_owned()];
    while let Some(folder) = folders.pop() {
        for entry in share.list_directory(&folder, None).await.expect("a listing") {
            let path = entry.path.as_app_path().to_owned();
            if entry.is_directory {
                folders.push(path);
            } else {
                files.push(path.as_str().to_string());
            }
        }
    }
    files.sort();
    files
}

/// The part of a replacement that a cut-off run got to keeps the temp of the file it was at.
#[tokio::test]
async fn a_temp_in_the_unfinished_part_of_a_folder_goes() {
    let temp = app_path!("/Album/live/a.jpg.cmdr-tmp-33333333");
    let there = app_path!("/Album (unfinished)/live/a.jpg.cmdr-tmp-33333333");
    let share = share(
        &[
            app_path!("/Album"),
            app_path!("/Album/live"),
            app_path!("/Album (unfinished)"),
            app_path!("/Album (unfinished)/live"),
        ],
        &[there, app_path!("/Album (unfinished)/live/b.jpg")],
    )
    .await;

    delete_left_temp(&*share, temp).await.expect("it's found there");

    assert_eq!(files_on(&share).await, ["/Album (unfinished)/live/b.jpg"]);
    let again = delete_left_temp(&*share, temp).await;
    assert!(matches!(again, Err(VolumeError::NotFound(_))), "{again:?}");
}

/// A name without the marker is a person's file, whatever asked for it, and a folder of the name isn't
/// what was written.
#[tokio::test]
async fn nothing_but_the_file_itself_goes() {
    let share = share(
        &[
            app_path!("/New"),
            app_path!("/New/a.jpg.cmdr-tmp-44444444"),
            app_path!("/Newer"),
        ],
        &[app_path!("/New/a.jpg"), app_path!("/Newer/a.jpg.cmdr-tmp-55555555")],
    )
    .await;
    let before = files_on(&share).await;

    for asked in [app_path!("/Old/a.jpg"), app_path!("/Old/a.jpg.cmdr-tmp-44444444")] {
        let answer = delete_left_temp(&*share, asked).await;
        assert!(matches!(answer, Err(VolumeError::NotFound(_))), "{asked:?}: {answer:?}");
    }

    assert_eq!(files_on(&share).await, before);
    assert!(share.exists(app_path!("/New/a.jpg.cmdr-tmp-44444444")).await);
}

/// A link a transfer carries is made under a temp name too, and a server's stat (SFTP) follows it to the
/// folder it leads to.
#[tokio::test]
async fn a_links_temp_goes_from_a_renamed_folder_and_what_it_leads_to_stays() {
    let share = share(
        &[app_path!("/New"), app_path!("/Elsewhere")],
        &[app_path!("/Elsewhere/kept.txt"), app_path!("/New/a.jpg")],
    )
    .await;
    share.plant_symlink(
        std::path::Path::new("/New/link.cmdr-tmp-66666666"),
        std::path::Path::new("/Elsewhere"),
    );
    let server = StatsThroughLinks::over(&share);

    let gone = delete_left_temp(&*server, app_path!("/Old/link.cmdr-tmp-66666666")).await;

    assert!(gone.is_ok(), "it's found there: {gone:?}");
    assert_eq!(files_on(&share).await, ["/Elsewhere/kept.txt", "/New/a.jpg"]);
}

/// The person works in a folder they reach by a link, and renames one in it.
#[tokio::test]
async fn a_temp_goes_from_a_folder_renamed_below_a_link() {
    let dir = cmdr_fs::testing::TestDir::new("moved-temp-link");
    std::fs::create_dir_all(dir.join("Real/New")).expect("mkdir");
    for file in ["a.jpg.cmdr-tmp-77777777", "b.jpg"] {
        std::fs::write(dir.join("Real/New").join(file), b"half").expect("write");
    }
    cmdr_fs::testing::symlink(dir.join("Real"), dir.join("Link")).expect("symlink");
    let disk =
        cmdr_local::LocalVolume::local_folder("Disk", dir.to_path_buf(), crate::host::testing::pane_order_host());

    let asked = crate::testing::app_path_of(&dir.join("Link/Old/a.jpg.cmdr-tmp-77777777"));
    let gone = delete_left_temp(&disk, &asked).await;

    assert!(gone.is_ok(), "it's found there: {gone:?}");
    assert!(!dir.join("Real/New/a.jpg.cmdr-tmp-77777777").exists());
    assert!(dir.join("Real/New/b.jpg").exists());
}
