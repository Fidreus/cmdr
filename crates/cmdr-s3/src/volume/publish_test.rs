//! An edited file's save against a fake S3, at the moments no real server can be stopped at: another
//! writer between the check and the write, and a publish whose answer is lost. What an object keeps,
//! and the same outcomes on real servers: `s3_save_back_test.rs` in the write engine's suites.

use std::ops::ControlFlow;
use std::time::Duration;

use cmdr_fs::entry::FileEntry;
use cmdr_fs::volume::{NotPublished, PublishOnto, PublishedFile, Volume, VolumeReadStream};
use url::Url;

use super::S3Volume;
use super::fake_s3::FakeS3;
use super::test_support::at;
use super::testing::BytesSource;
use crate::params::S3Provider;

const KEY: &str = "site.conf";
const EDIT: usize = 100;

/// Checks before it writes and nothing more: a server nobody vouches for.
fn unvouched(s3: &FakeS3) -> S3Volume {
    s3.volume_for(S3Provider::Other {
        endpoint: Url::parse("http://testnas.local").expect("a URL"),
        region: None,
        path_style: true,
    })
}

/// Saves [`EDIT`] bytes over the object as a stat answers it now, once `meanwhile` happened.
async fn save(volume: &S3Volume, len: usize, meanwhile: impl FnOnce()) -> Result<PublishedFile, NotPublished> {
    let opened = volume.get_metadata(&at(volume, KEY)).await.expect("there").version;
    assert!(opened.is_some(), "an object's version is its ETag");
    meanwhile();
    let source = BytesSource::new(vec![7u8; len]);
    let length = source.total_size();
    let is_still = |now: &FileEntry| now.version == opened;
    let onto = PublishOnto::Only(&is_still);
    let path = at(volume, KEY);
    volume
        .publish_whole(&path, onto, length, Box::new(source), &|_| ControlFlow::Continue(()))
        .await
}

fn is_somebody_elses(outcome: &Result<PublishedFile, NotPublished>) -> bool {
    matches!(outcome, Err(NotPublished::NotThatFile))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_save_answers_the_object_that_landed() {
    let s3 = FakeS3::start(Duration::ZERO).await;
    s3.seed(KEY, 32);
    for volume in [s3.volume(), unvouched(&s3)] {
        let landed = save(&volume, EDIT, || {}).await.expect("it lands").entry;
        assert_eq!(landed.size, Some(EDIT as u64));
        let now = volume.get_metadata(&at(&volume, KEY)).await.expect("there");
        assert_eq!((landed.version, landed.modified_at), (now.version, now.modified_at));
        assert_eq!(s3.open_uploads(), 0);
    }
}

/// While the save was on its way: every server is asked again right before the write.
#[tokio::test(flavor = "multi_thread")]
async fn an_object_replaced_before_the_write_stays() {
    for vouched in [true, false] {
        let s3 = FakeS3::start(Duration::ZERO).await;
        s3.seed(KEY, 32);
        let volume = if vouched { s3.volume() } else { unvouched(&s3) };
        let outcome = save(&volume, EDIT, || s3.replace_after_heads(KEY, 1)).await;
        assert!(is_somebody_elses(&outcome), "{vouched}: {outcome:?}");
        assert_eq!(s3.object(KEY).map(|o| o.len), Some(32), "{vouched}: theirs");
        assert_eq!(s3.open_uploads(), 0, "{vouched}: no upload stays behind");
    }
}

/// The window behind the last HEAD, closed where the provider takes `If-Match`: in one PUT, and at
/// the completion of an upload in parts.
#[tokio::test(flavor = "multi_thread")]
async fn if_match_keeps_an_object_replaced_after_the_last_look() {
    for len in [EDIT, 3 * 1024 * 1024] {
        let s3 = FakeS3::start(Duration::ZERO).await;
        s3.seed(KEY, 32);
        let volume = s3.volume();
        volume.set_part_floor(1024 * 1024);
        let outcome = save(&volume, len, || s3.replace_after_heads(KEY, 2)).await;
        assert!(is_somebody_elses(&outcome), "{len}: {outcome:?}");
        assert_eq!(s3.object(KEY).map(|o| o.len), Some(32), "{len}: theirs");
        assert_eq!(s3.open_uploads(), 0, "{len}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_deleted_object_isnt_brought_back() {
    let s3 = FakeS3::start(Duration::ZERO).await;
    s3.seed(KEY, 32);
    let volume = s3.volume();
    let opened = volume.get_metadata(&at(&volume, KEY)).await.expect("there").version;
    volume.delete(&at(&volume, KEY)).await.expect("deleted");
    let source = BytesSource::new(vec![7u8; EDIT]);
    let length = source.total_size();
    let is_still = |now: &FileEntry| now.version == opened;
    let path = at(&volume, KEY);
    let onto = PublishOnto::Only(&is_still);
    let outcome = volume
        .publish_whole(&path, onto, length, Box::new(source), &|_| ControlFlow::Continue(()))
        .await;
    assert!(is_somebody_elses(&outcome), "{outcome:?}");
    assert!(s3.object(KEY).is_none());
}

/// The server published and the link died before it said so.
#[tokio::test(flavor = "multi_thread")]
async fn a_save_whose_answer_is_lost_still_landed() {
    for vouched in [true, false] {
        let s3 = FakeS3::start(Duration::ZERO).await;
        s3.seed(KEY, 32);
        let volume = if vouched { s3.volume() } else { unvouched(&s3) };
        s3.hang_up_after_commit();
        let landed = save(&volume, EDIT, || {}).await;
        assert!(landed.is_ok(), "{vouched}: {landed:?}");
        assert_eq!(s3.object(KEY).map(|o| o.len), Some(EDIT), "{vouched}");
    }
}

/// Another writer's object right after ours: ours landed, and what it answers matches nothing, so
/// the next save asks.
#[tokio::test(flavor = "multi_thread")]
async fn an_object_replaced_right_after_the_save_isnt_taken_for_ours() {
    let s3 = FakeS3::start(Duration::from_millis(300)).await;
    s3.seed(KEY, 32);
    let volume = s3.volume();
    let (landed, ()) = tokio::join!(save(&volume, EDIT, || {}), async {
        cmdr_fs::testing::wait_until_async(Duration::from_secs(10), "the save is stored", || {
            s3.object(KEY).is_some_and(|stored| stored.len == EDIT)
        })
        .await;
        s3.seed(KEY, 5);
    });
    let landed = landed.expect("it landed first").entry;
    assert_eq!(
        (landed.size, landed.version, landed.modified_at),
        (Some(EDIT as u64), None, None)
    );
}

/// The write went through, and the HEAD that says what's there is faulted: it's asked again.
#[tokio::test(flavor = "multi_thread")]
async fn a_landed_save_outlasts_a_faulted_look() {
    for len in [EDIT, 3 * 1024 * 1024] {
        let s3 = FakeS3::start(Duration::ZERO).await;
        s3.seed(KEY, 32);
        s3.fault_heads_after_the_next_write(2);
        let landed = save(&s3.volume(), len, || {}).await;
        assert_eq!(landed.expect("it landed").entry.size, Some(len as u64));
    }
}

/// ❗ And when nobody ever says, nobody knows: an unanswered write, ❌ never a refused one.
#[tokio::test(flavor = "multi_thread")]
async fn a_save_nobody_can_look_at_is_unanswered() {
    let unanswered = async |len, faulted| {
        let s3 = FakeS3::start(Duration::ZERO).await;
        s3.seed(KEY, 32);
        s3.fault_heads_after_the_next_write(usize::MAX);
        if faulted {
            s3.fault_a_put_after_commit();
        }
        let outcome = save(&s3.volume(), len, || {}).await;
        let Err(NotPublished::Volume(error)) = outcome else {
            panic!("{len}, {faulted}: {outcome:?}");
        };
        assert!(error.transport_fault().is_some(), "{len}, {faulted}: {error:?}");
        assert_eq!(s3.object(KEY).map(|o| o.len), Some(len), "the save is there");
    };
    tokio::join!(
        unanswered(EDIT, false),
        unanswered(3 * 1024 * 1024, false),
        unanswered(EDIT, true)
    );
}

/// Every try faulted, the last one after it stored the object.
#[tokio::test(flavor = "multi_thread")]
async fn a_last_try_that_faults_after_storing_is_the_save() {
    let s3 = FakeS3::start(Duration::ZERO).await;
    s3.seed(KEY, 32);
    s3.fault_puts_and_store_the_last(3);
    let landed = save(&s3.volume(), EDIT, || {}).await;
    assert!(landed.is_ok(), "{landed:?}");
    assert_eq!(s3.object(KEY).map(|o| o.len), Some(EDIT));
}
