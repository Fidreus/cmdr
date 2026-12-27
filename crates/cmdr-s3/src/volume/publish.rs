//! Saving an edited file back over its object: `Volume::publish_whole`.
//!
//! No temp and no copy: a PUT (or a multipart completion) replaces an object whole, so the save goes
//! straight to its key, only while the object there is the one the edit was made from. ❗ Whether it
//! is gets asked by a HEAD right before the write everywhere, and `If-Match` closes the rest of the
//! window on the providers that document it (`ProviderProfile::honors_if_match`).
//!
//! The new object keeps what the old one wears ([`worn_by`]): its headers, its metadata, its storage
//! class, its tags, and who may read it (`access.rs`). A PUT that names none of them would drop them
//! all. ❗ Where the same access can't be given, the save is refused before its write; where nobody
//! can tell, it lands and says so ([`Unsure`]).
//!
//! `DETAILS.md` § "Saving an edited file back".

use std::ops::ControlFlow;

use cmdr_fs::app_path::AppPath;
use cmdr_fs::entry::FileEntry;
use cmdr_fs::log_private::LogPrivate;
use cmdr_fs::volume::patching::{patch_created, patch_modified};
use cmdr_fs::volume::{
    NotPublished, PublishOnto, PublishedFile, StreamLength, StreamWriteProgress, Unsure, VolumeError, VolumeReadStream,
    WriteMode,
};
use log::debug;

use super::S3Volume;
use super::access::Asked;
use super::paths::{Holder, Target, target_of};
use super::server_copy::SourceObject;
use super::upload::{OnlyOver, Progress, WriteTarget};
use super::upload_body::PauseHold;
use super::writes::refuse_unstorable;
use crate::acl::{Acl, Restated};
use crate::encoding::encode_component;
use crate::ops::ObjectMetadata;
use crate::transport::{Answer, S3Client};

/// The headers a replaced object keeps beside what a server-side copy restates
/// ([`SourceObject::restated`]).
const WORN_HEADERS: [&str; 2] = ["expires", "x-amz-website-redirect-location"];

/// The metadata key rclone keeps the MD5 of the content under. ❗ It names the old bytes, so it goes.
const STALE_CHECKSUM: &str = "x-amz-meta-md5chksum";

impl S3Volume {
    pub(super) async fn publish_whole_impl(
        &self,
        path: &AppPath,
        onto: PublishOnto<'_>,
        length: StreamLength,
        stream: Box<dyn VolumeReadStream>,
        on_progress: &(dyn Fn(StreamWriteProgress) -> ControlFlow<()> + Sync),
    ) -> Result<PublishedFile, NotPublished> {
        let is_new = matches!(onto, PublishOnto::FreeName { .. });
        // `noting` reads a `VolumeError`, and an object somebody else replaced isn't the link's fault.
        let published = self
            .noting(self.publish_onto(path, onto, length, stream, on_progress))
            .await?;
        let landed = match published {
            Outcome::Landed(landed) => *landed,
            Outcome::NotThatFile => return Err(NotPublished::NotThatFile),
            Outcome::AccessWouldChange => return Err(NotPublished::AccessWouldChange),
        };
        match is_new {
            true => patch_created(self, path).await,
            false => patch_modified(self, path).await,
        }
        Ok(landed)
    }

    async fn publish_onto(
        &self,
        path: &AppPath,
        onto: PublishOnto<'_>,
        length: StreamLength,
        stream: Box<dyn VolumeReadStream>,
        on_progress: &(dyn Fn(StreamWriteProgress) -> ControlFlow<()> + Sync),
    ) -> Result<Outcome, VolumeError> {
        let resolved = self.resolve(path)?;
        let remote = resolved.remote;
        let Target::Key { bucket, key } = target_of(&remote) else {
            return Err(VolumeError::IsADirectory(remote));
        };
        if resolved.holder == Holder::Folder {
            return Err(VolumeError::IsADirectory(remote));
        }
        let client = self.clone_client().await?;
        refuse_unstorable(&client, key, &remote)?;
        let token = Some(crate::metadata::write_token());
        let progress = Progress::new(
            on_progress,
            length,
            PauseHold::new(stream.stop_signal(), self.pause_hold()),
        );
        let (worn, over) = match onto {
            PublishOnto::FreeName { beside } => (self.worn_beside(&client, beside, &progress).await?, None),
            PublishOnto::Only(is_still) => {
                let head = self.head_object(&client, bucket, key, &remote).await?;
                let Some(head) = head else {
                    return Ok(Outcome::NotThatFile);
                };
                let entry = self.object_entry(name_of(key), &remote, &head);
                if !entry.is_some_and(|entry| is_still(&entry)) {
                    return Ok(Outcome::NotThatFile);
                }
                let worn = self.what_it_wears(&client, (bucket, key), &remote, &head, &progress);
                let Some(worn) = worn.await? else {
                    return Ok(Outcome::AccessWouldChange);
                };
                let etag = head.header("etag").map(str::to_owned);
                (worn, Some(OnlyOver::new(etag, is_still)))
            }
        };
        let metadata = ObjectMetadata {
            write_token: token,
            ..worn.metadata
        };
        let target = WriteTarget {
            bucket,
            key,
            remote: &remote,
            mode: match over {
                Some(_) => WriteMode::CreateOrReplace,
                None => WriteMode::CreateNew,
            },
            metadata: &metadata,
            over: over.as_ref(),
        };
        let written = self.write_object(&client, &target, length, stream, &progress).await;
        let published = match written {
            Ok(published) => published,
            Err(VolumeError::AlreadyExists(_)) if over.as_ref().is_none_or(OnlyOver::has_changed) => {
                return Ok(Outcome::NotThatFile);
            }
            // This key may write but not say who reads, or the bucket blocks public ACLs. One that
            // may not write at all hears its own answer once the edit goes beside the file.
            Err(VolumeError::PermissionDenied { .. }) if worn.acl.is_some() => {
                return Ok(Outcome::AccessWouldChange);
            }
            Err(error) => return Err(error),
        };
        // Another writer's object is there already, so ours has no date to tell: a look nothing
        // matches, and the next save asks. What it kept went with it.
        let Some(entry) = published.entry else {
            let entry = self.undated_entry(key, &remote, published.bytes);
            return Ok(entry.map_or(Outcome::NotThatFile, |entry| {
                Outcome::Landed(Box::new(PublishedFile {
                    entry,
                    unsure: worn.unsure,
                }))
            }));
        };
        let mut unsure = worn.unsure;
        if let Some(wanted) = &worn.acl
            && !self.has_acl(&client, (bucket, key), &remote, wanted).await
        {
            debug!(target: "volume", "s3: {} may not have kept who may read it", LogPrivate::file_path(&remote));
            unsure.access = true;
        }
        Ok(Outcome::Landed(Box::new(PublishedFile { entry, unsure })))
    }

    fn undated_entry(&self, key: &str, remote: &str, bytes: u64) -> Option<FileEntry> {
        let row_path = self.row_path(&self.shown_remote(remote))?;
        let namer = cmdr_fs::app_path::Namer::Bytes;
        let mut entry = FileEntry::native_or_skipped(name_of(key), &row_path, namer, false, false)?;
        entry.size = Some(bytes);
        Some(entry)
    }

    /// Whether the key may be written now: under [`WriteTarget::over`] it holds that very object,
    /// else nothing. One HEAD, asked right before the write.
    pub(super) async fn check_the_key(&self, client: &S3Client, target: &WriteTarget<'_>) -> Result<(), VolumeError> {
        let Some(over) = target.over else {
            return self.refuse_if_taken(client, target).await;
        };
        let head = self
            .head_object(client, target.bucket, target.key, target.remote)
            .await?;
        let entry = head.and_then(|head| self.object_entry(name_of(target.key), target.remote, &head));
        match entry.is_some_and(|entry| over.is_still(&entry)) {
            true => Ok(()),
            false => Err(over.not_that_object(target.remote)),
        }
    }

    /// What `head`'s object wears that the write has to name, or `None` when no write can give the
    /// new one the same access.
    async fn what_it_wears(
        &self,
        client: &S3Client,
        at: (&str, &str),
        remote: &str,
        head: &Answer,
        progress: &Progress<'_>,
    ) -> Result<Option<Worn>, VolumeError> {
        // A HEAD that counts no tags settles it.
        let count = head.header("x-amz-tagging-count");
        let tags = async {
            match count {
                Some("0") => Ok(Asked::HasNone),
                _ => self.tags_of(client, at, remote, progress).await,
            }
        };
        let (acl, tags) = tokio::try_join!(self.acl_of(client, at, remote, Some(progress)), tags)?;

        let mut unsure = Unsure::default();
        let mut access = Vec::new();
        let mut named = None;
        match acl {
            Asked::HasNone => {}
            Asked::Is(acl) => match acl.restated(client.profile().object_acls()) {
                Restated::ByDefault => {}
                Restated::With(headers) => {
                    access = headers;
                    named = Some(acl);
                }
                Restated::CantBe => return Ok(None),
            },
            Asked::WontSay(_) => {
                debug!(target: "volume", "s3: this key can't see who may read {}", LogPrivate::file_path(remote));
                unsure.access = true;
            }
        }
        let tags = match tags {
            Asked::HasNone => None,
            Asked::Is(tags) => as_header(&tags),
            // ❗ There are some, and the save would drop them.
            Asked::WontSay(refused) if count.is_some() => return Err(refused),
            Asked::WontSay(_) => {
                debug!(target: "volume", "s3: {} may have tags this key can't read", LogPrivate::file_path(remote));
                unsure.tags = true;
                None
            }
        };
        let mut metadata = worn_by(head, tags);
        metadata.carried.extend(access);
        Ok(Some(Worn {
            metadata,
            acl: named,
            unsure,
        }))
    }

    /// What a new object beside the one at `beside` wears: nothing of that one's, and a word when who
    /// may read the two isn't sure to be the same.
    async fn worn_beside(
        &self,
        client: &S3Client,
        beside: &AppPath,
        progress: &Progress<'_>,
    ) -> Result<Worn, VolumeError> {
        let remote = self.resolve(beside)?.remote;
        let Target::Key { bucket, key } = target_of(&remote) else {
            return Err(VolumeError::IsADirectory(remote));
        };
        let access = match self.acl_of(client, (bucket, key), &remote, Some(progress)).await? {
            Asked::HasNone => false,
            Asked::Is(acl) => !matches!(acl.restated(client.profile().object_acls()), Restated::ByDefault),
            Asked::WontSay(_) => true,
        };
        Ok(Worn {
            unsure: Unsure { access, tags: false },
            ..Worn::default()
        })
    }

    /// Whether the object that landed gives the access of the one it replaced. ❗ `false` too when
    /// nobody can say: it's landed, so nothing here ends the save.
    async fn has_acl(&self, client: &S3Client, at: (&str, &str), remote: &str, wanted: &Acl) -> bool {
        match self.acl_of(client, at, remote, None).await {
            Ok(Asked::Is(now)) => now.allows_the_same_as(wanted),
            Ok(Asked::HasNone | Asked::WontSay(_)) | Err(_) => false,
        }
    }
}

/// How a save ended, when nothing stood in its way.
enum Outcome {
    Landed(Box<PublishedFile>),
    /// The key doesn't hold what [`PublishOnto`] allows.
    NotThatFile,
    AccessWouldChange,
}

/// What a replaced object wears.
#[derive(Default)]
struct Worn {
    metadata: ObjectMetadata,
    /// The ACL the write names, to compare with what landed. `None` where it names none.
    acl: Option<Acl>,
    unsure: Unsure,
}

fn as_header(tags: &[(String, String)]) -> Option<String> {
    let pairs: Vec<String> = tags
        .iter()
        .map(|(key, value)| format!("{}={}", encode_component(key), encode_component(value)))
        .collect();
    (!pairs.is_empty()).then(|| pairs.join("&"))
}

fn name_of(key: &str) -> &str {
    key.rsplit('/').next().unwrap_or(key)
}

/// What the object behind `head` wears, for the one that replaces it: its content headers and user
/// metadata as a server-side copy restates them, `Expires`, the redirect, the storage class, a KMS
/// key of its own, and `tags`.
///
/// ❗ Not its date: the server dates the save. Who may read it is [`Acl::restated`]'s.
fn worn_by(head: &Answer, tags: Option<String>) -> ObjectMetadata {
    let mut metadata = ObjectMetadata {
        mtime: None,
        ..SourceObject::from_head(head).restated()
    };
    let worn = &mut metadata.carried;
    worn.retain(|(name, _)| name != STALE_CHECKSUM);
    let mut keep = |name: &str| {
        if let Some(value) = head.header(name) {
            worn.push((name.to_owned(), value.to_owned()));
        }
    };
    WORN_HEADERS.into_iter().for_each(&mut keep);
    // A bucket's own default needs no naming, and naming it can need a right the key lacks.
    if head
        .header("x-amz-storage-class")
        .is_some_and(|class| class != "STANDARD")
    {
        keep("x-amz-storage-class");
    }
    if (head.header("x-amz-server-side-encryption")).is_some_and(|with| with.starts_with("aws:kms")) {
        keep("x-amz-server-side-encryption");
        keep("x-amz-server-side-encryption-aws-kms-key-id");
        keep("x-amz-server-side-encryption-bucket-key-enabled");
    }
    if let Some(tags) = tags {
        worn.push(("x-amz-tagging".to_owned(), tags));
    }
    metadata
}
