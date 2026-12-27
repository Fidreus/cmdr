//! Who may read an edited file, and its tags, across its save and its undo, against a fake S3 with
//! ACLs. Neither Docker fixture has object ACLs; what they answer instead:
//! `s3_save_back_test.rs` in the write engine's suites.

use std::ops::ControlFlow;
use std::time::Duration;

use cmdr_fs::entry::FileEntry;
use cmdr_fs::volume::{NotPublished, PublishOnto, PublishedFile, Unsure, Volume, VolumeError, VolumeReadStream};

use super::S3Volume;
use super::fake_s3::{BUSY, DENIED, FakeS3, OWNER};
use super::test_support::at;
use super::testing::BytesSource;
use crate::params::S3Provider;

const KEY: &str = "logo.svg";
const PUBLIC: &[(&str, &str)] = &[("x-amz-acl", "public-read")];
const SURE: Unsure = Unsure {
    access: false,
    tags: false,
};
const ACCESS_UNSURE: Unsure = Unsure { access: true, ..SURE };
const TAGS_UNSURE: Unsure = Unsure { tags: true, ..SURE };

/// Takes canned ACLs only, as far as anybody knows.
fn wasabi(s3: &FakeS3) -> S3Volume {
    s3.volume_for(S3Provider::Wasabi {
        region: "eu-central-1".into(),
    })
}

/// Documents the grant headers too.
fn spaces(s3: &FakeS3) -> S3Volume {
    s3.volume_for(S3Provider::DigitalOcean { region: "fra1".into() })
}

async fn an_object() -> FakeS3 {
    let s3 = FakeS3::start(Duration::ZERO).await;
    s3.seed(KEY, 32);
    s3
}

/// Saves `len` bytes over the object that's there now.
async fn save_of(volume: &S3Volume, len: usize) -> Result<PublishedFile, NotPublished> {
    let path = at(volume, KEY);
    let opened = volume.get_metadata(&path).await.expect("there").version;
    let source = BytesSource::new(vec![7u8; len]);
    let length = source.total_size();
    let is_still = |now: &FileEntry| now.version == opened;
    let onto = PublishOnto::Only(&is_still);
    volume
        .publish_whole(&path, onto, length, Box::new(source), &|_| ControlFlow::Continue(()))
        .await
}

async fn save(volume: &S3Volume) -> Unsure {
    save_of(volume, 100).await.expect("it lands").unsure
}

fn acl_at(s3: &FakeS3) -> Vec<(String, String)> {
    s3.object(KEY).expect("there").said.acl
}

fn owned(headers: &[(&str, &str)]) -> Vec<(String, String)> {
    headers
        .iter()
        .map(|(name, value)| ((*name).into(), (*value).into()))
        .collect()
}

/// ❗ The bug this exists for: a save turned a public image private.
#[tokio::test(flavor = "multi_thread")]
async fn a_public_object_stays_public_in_one_put_and_in_parts() {
    for len in [100, 3 * 1024 * 1024] {
        let s3 = an_object().await;
        s3.give_acl(KEY, PUBLIC);
        let volume = wasabi(&s3);
        volume.set_part_floor(1024 * 1024);
        let landed = save_of(&volume, len).await.expect("it lands");
        assert_eq!(landed.unsure, SURE, "{len}");
        assert_eq!(acl_at(&s3), owned(PUBLIC), "{len}");
        assert_eq!(s3.acl_asks(), 2, "{len}: before the write, and read back");
    }
}

/// "Put back the original" is a save like any other: over what the last save left.
#[tokio::test(flavor = "multi_thread")]
async fn putting_the_original_back_keeps_it_public_too() {
    let s3 = an_object().await;
    s3.give_acl(KEY, PUBLIC);
    let volume = wasabi(&s3);
    assert_eq!(save(&volume).await, SURE);
    let back = save_of(&volume, 32).await.expect("the original goes back");
    assert_eq!(back.unsure, SURE);
    assert_eq!(s3.object(KEY).map(|o| o.len), Some(32));
    assert_eq!(acl_at(&s3), owned(PUBLIC));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_other_canned_ones_are_named_too() {
    for canned in ["public-read-write", "authenticated-read"] {
        let s3 = an_object().await;
        s3.give_acl(KEY, &[("x-amz-acl", canned)]);
        assert_eq!(save(&wasabi(&s3)).await, SURE, "{canned}");
        assert_eq!(acl_at(&s3), owned(&[("x-amz-acl", canned)]));
    }
}

/// ❗ Naming it could take a right the key lacks, and a bucket with ACLs off refuses any.
#[tokio::test(flavor = "multi_thread")]
async fn an_object_only_its_owner_reads_is_saved_without_a_word_about_it() {
    let s3 = an_object().await;
    s3.give_acl(KEY, &[]);
    assert_eq!(save(&wasabi(&s3)).await, SURE);
    assert_eq!(acl_at(&s3), []);
    assert_eq!(s3.acl_asks(), 1, "nothing to read back");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_without_acls_is_asked_once_a_session() {
    let s3 = an_object().await;
    let volume = wasabi(&s3);
    assert_eq!(save(&volume).await, SURE);
    assert_eq!(save(&volume).await, SURE);
    assert_eq!(s3.acl_asks(), 1);
}

/// R2 has none, and B2's are the bucket's.
#[tokio::test(flavor = "multi_thread")]
async fn a_provider_whose_objects_have_none_of_their_own_is_never_asked() {
    let s3 = an_object().await;
    s3.give_acl(KEY, PUBLIC);
    let b2 = s3.volume_for(S3Provider::B2 {
        region: "eu-central-003".into(),
    });
    for volume in [s3.volume(), b2] {
        assert_eq!(save(&volume).await, SURE);
    }
    assert_eq!(s3.acl_asks(), 0);
}

/// Shared with one other account, and with a group's own ACL reading: no canned one says that.
fn shared() -> Vec<(String, String)> {
    let full = format!("id=\"{OWNER}\"");
    owned(&[
        ("x-amz-grant-full-control", full.as_str()),
        ("x-amz-grant-read", "id=\"partner1\", id=\"partner2\""),
        ("x-amz-grant-read-acp", "id=\"partner1\""),
    ])
}

fn borrowed(headers: &[(String, String)]) -> Vec<(&str, &str)> {
    headers
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn single_grants_are_named_one_by_one_where_the_provider_takes_them() {
    let s3 = an_object().await;
    s3.give_acl(KEY, &borrowed(&shared()));
    assert_eq!(save(&spaces(&s3)).await, SURE);
    assert_eq!(acl_at(&s3), shared());
}

/// ❗ Before a byte goes out: the old file stays, and so does the edit, which can still go beside it.
#[tokio::test(flavor = "multi_thread")]
async fn single_grants_refuse_the_save_where_nobody_says_they_are_taken() {
    let s3 = an_object().await;
    s3.give_acl(KEY, &borrowed(&shared()));
    let volume = wasabi(&s3);
    let refused = save_of(&volume, 100).await;
    assert!(matches!(refused, Err(NotPublished::AccessWouldChange)), "{refused:?}");
    assert_eq!(s3.object(KEY).map(|o| o.len), Some(32));
    assert_eq!((acl_at(&s3), s3.puts()), (shared(), 0));

    assert_eq!(copy_beside(&volume).await, ACCESS_UNSURE);
}

/// "Save as a new file".
async fn copy_beside(volume: &S3Volume) -> Unsure {
    let (original, copy) = (at(volume, KEY), at(volume, "logo (my edit).svg"));
    let source = BytesSource::new(vec![7u8; 100]);
    let length = source.total_size();
    let onto = PublishOnto::FreeName { beside: &original };
    let landed = volume
        .publish_whole(&copy, onto, length, Box::new(source), &|_| ControlFlow::Continue(()))
        .await;
    landed.expect("a copy lands").unsure
}

/// A copy gets what any new object does. ❗ Not a word where the original has just that, and one where
/// it doesn't, or where nobody can tell.
#[tokio::test(flavor = "multi_thread")]
async fn a_copy_that_isnt_open_to_the_same_people_says_so() {
    let s3 = an_object().await;
    assert_eq!(copy_beside(&wasabi(&s3)).await, SURE, "no ACLs here");

    for (acl, says) in [(&[][..], SURE), (PUBLIC, ACCESS_UNSURE)] {
        let s3 = an_object().await;
        s3.give_acl(KEY, acl);
        assert_eq!(copy_beside(&wasabi(&s3)).await, says, "{acl:?}");
    }

    let s3 = an_object().await;
    s3.give_acl(KEY, &[]);
    let on_google = copy_beside(&s3.volume_for(S3Provider::Gcs)).await;
    assert_eq!(on_google, ACCESS_UNSURE, "a new object there may be public");

    let s3 = an_object().await;
    s3.give_acl(KEY, &[]);
    s3.refuse_acl_asks(&[DENIED]);
    assert_eq!(copy_beside(&wasabi(&s3)).await, ACCESS_UNSURE, "this key can't look");
}

/// ❗ Never sent again without the ACL.
#[tokio::test(flavor = "multi_thread")]
async fn a_key_that_may_not_name_an_acl_changes_nothing() {
    for len in [100, 3 * 1024 * 1024] {
        let s3 = an_object().await;
        s3.give_acl(KEY, PUBLIC);
        s3.refuse_acl_headers();
        let volume = wasabi(&s3);
        volume.set_part_floor(1024 * 1024);
        let refused = save_of(&volume, len).await;
        assert!(matches!(refused, Err(NotPublished::AccessWouldChange)), "{refused:?}");
        assert_eq!(s3.object(KEY).map(|o| o.len), Some(32), "{len}");
        assert_eq!((acl_at(&s3), s3.open_uploads()), (owned(PUBLIC), 0), "{len}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_acl_this_key_cant_read_lets_the_save_land_and_say_so() {
    let s3 = an_object().await;
    s3.give_acl(KEY, PUBLIC);
    s3.refuse_acl_asks(&[DENIED]);
    assert_eq!(save(&wasabi(&s3)).await, ACCESS_UNSURE);
}

/// A server that says 200 to the header and does nothing with it, and a key that can write but not
/// look again.
#[tokio::test(flavor = "multi_thread")]
async fn access_that_doesnt_read_back_the_same_is_said() {
    let s3 = an_object().await;
    s3.give_acl(KEY, PUBLIC);
    s3.ignore_acl_headers();
    assert_eq!(save(&wasabi(&s3)).await, ACCESS_UNSURE);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_busy_server_is_asked_again() {
    let s3 = an_object().await;
    s3.give_acl(KEY, PUBLIC);
    s3.refuse_acl_asks(&[BUSY]);
    assert_eq!(save(&wasabi(&s3)).await, SURE);
    assert_eq!(acl_at(&s3), owned(PUBLIC));
}

/// ❌ Never taken for "it has none".
#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_stays_busy_ends_the_save_before_its_write() {
    let s3 = an_object().await;
    s3.give_acl(KEY, PUBLIC);
    s3.refuse_acl_asks(&[BUSY; 4]);
    let ended = save_of(&wasabi(&s3), 100).await;
    assert!(
        matches!(ended, Err(NotPublished::Volume(VolumeError::IoError { .. }))),
        "{ended:?}"
    );
    assert_eq!((s3.puts(), acl_at(&s3)), (0, owned(PUBLIC)));
}

/// ❗ The bucket's default may be public, so a private object says it's private.
#[tokio::test(flavor = "multi_thread")]
async fn on_google_a_private_object_says_so() {
    let s3 = an_object().await;
    s3.give_acl(KEY, &[]);
    assert_eq!(save(&s3.volume_for(S3Provider::Gcs)).await, SURE);
    assert_eq!(acl_at(&s3), owned(&[("x-amz-acl", "private")]));
}

/// How GCS answers for a bucket with uniform access. One bucket's answer: the next save asks again.
#[tokio::test(flavor = "multi_thread")]
async fn a_google_bucket_with_acls_off_is_saved_as_ever() {
    let s3 = an_object().await;
    let off = ("400 Bad Request", "InvalidArgument");
    s3.refuse_acl_asks(&[off, off]);
    let volume = s3.volume_for(S3Provider::Gcs);
    assert_eq!(save(&volume).await, SURE);
    assert_eq!(save(&volume).await, SURE);
    assert_eq!((acl_at(&s3), s3.acl_asks()), (Vec::new(), 2));
}

#[tokio::test(flavor = "multi_thread")]
async fn tags_are_kept_and_ones_nobody_can_read_are_said() {
    let s3 = an_object().await;
    s3.give_tags(KEY, "project=website");
    let volume = wasabi(&s3);
    assert_eq!(save(&volume).await, SURE);
    assert_eq!(
        s3.object(KEY).and_then(|o| o.said.tags).as_deref(),
        Some("project=website")
    );

    s3.refuse_tag_asks(DENIED, true);
    assert_eq!(save(&volume).await, TAGS_UNSURE);
}

/// ❗ Here the save would drop them for certain.
#[tokio::test(flavor = "multi_thread")]
async fn tags_the_server_counts_and_wont_show_refuse_the_save() {
    let s3 = an_object().await;
    s3.give_tags(KEY, "project=website");
    s3.refuse_tag_asks(DENIED, false);
    let refused = save_of(&wasabi(&s3), 100).await;
    assert!(
        matches!(refused, Err(NotPublished::Volume(VolumeError::PermissionDenied { .. }))),
        "{refused:?}"
    );
    assert_eq!(s3.puts(), 0);
}
