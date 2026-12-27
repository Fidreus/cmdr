//! What no HEAD says about an object a save replaces: who may read it (its ACL) and its tags.
//!
//! ❗ An answer that a second try could change is asked for again, ❌ never taken for "it has none":
//! that would publish the save without them. One that stays away ends the save before its write.
//!
//! `DETAILS.md` § "Who may read a saved object".

use std::time::Duration;

use cmdr_fs::volume::VolumeError;

use super::S3Volume;
use super::errors::map_s3_error;
use super::query::body_error;
use super::upload::{PROGRESS_TICK, Progress, retry_after};
use crate::acl::Acl;
use crate::error::{S3Error, S3ErrorCode};
use crate::ops;
use crate::profile::ObjectAcls;
use crate::request::S3Request;
use crate::transport::{ExchangeError, QUERY_BUDGET, S3Client, map_exchange_error};
use crate::xml::{BodyError, parse_acl, parse_tagging};

/// What a server said to a question about one object.
pub(super) enum Asked<T> {
    Is(T),
    /// There's no such thing here.
    HasNone,
    /// It won't say, or what it says makes no sense. A second try can't help.
    WontSay(VolumeError),
}

/// Why there's no document to read, once a retry can't help.
enum NoDocument {
    Refused(Box<S3Error>),
    Garbled(VolumeError),
}

impl S3Volume {
    /// Who may read the object at `key`. `until`: whose Cancel ends the wait before a second try.
    pub(super) async fn acl_of(
        &self,
        client: &S3Client,
        (bucket, key): (&str, &str),
        remote: &str,
        until: Option<&Progress<'_>>,
    ) -> Result<Asked<Acl>, VolumeError> {
        let acls = client.profile().object_acls();
        if acls == ObjectAcls::NotTheirOwn {
            return Ok(Asked::HasNone);
        }
        let request =
            ops::get_object_acl(client.profile(), bucket, key).map_err(|_| VolumeError::NotFound(remote.to_owned()))?;
        Ok(
            match self
                .ask_until_answered(client, request, remote, until, parse_acl)
                .await?
            {
                Ok(acl) => Asked::Is(acl),
                Err(NoDocument::Refused(error)) => {
                    if error.is_not_implemented() {
                        client.profile().note_no_object_acls();
                        return Ok(Asked::HasNone);
                    }
                    let are_off = error.code == S3ErrorCode::AccessControlListNotSupported
                    || error.status == http::StatusCode::METHOD_NOT_ALLOWED
                    // How GCS answers for a bucket with uniform access, under a code it doesn't
                    // document. ❗ This bucket's answer, not the account's.
                    || (acls == ObjectAcls::Google && error.status == http::StatusCode::BAD_REQUEST);
                    match are_off {
                        true => Asked::HasNone,
                        false => Asked::WontSay(map_s3_error(&error, remote)),
                    }
                }
                Err(NoDocument::Garbled(error)) => Asked::WontSay(error),
            },
        )
    }

    /// The tags of the object at `key`.
    pub(super) async fn tags_of(
        &self,
        client: &S3Client,
        (bucket, key): (&str, &str),
        remote: &str,
        until: &Progress<'_>,
    ) -> Result<Asked<Vec<(String, String)>>, VolumeError> {
        if !client.profile().has_tags() {
            return Ok(Asked::HasNone);
        }
        let request = ops::get_object_tagging(client.profile(), bucket, key)
            .map_err(|_| VolumeError::NotFound(remote.to_owned()))?;
        Ok(
            match self
                .ask_until_answered(client, request, remote, Some(until), parse_tagging)
                .await?
            {
                Ok(tags) => Asked::Is(tags),
                Err(NoDocument::Refused(error))
                    if error.is_not_implemented() || error.status == http::StatusCode::METHOD_NOT_ALLOWED =>
                {
                    client.profile().note_no_tags();
                    Asked::HasNone
                }
                Err(NoDocument::Refused(error)) => Asked::WontSay(map_s3_error(&error, remote)),
                Err(NoDocument::Garbled(error)) => Asked::WontSay(error),
            },
        )
    }

    /// Sends `request` until the server gives an answer that stands. `Err` for a lost connection, a
    /// cancel, or a server that stays too busy to say.
    async fn ask_until_answered<T>(
        &self,
        client: &S3Client,
        request: S3Request,
        remote: &str,
        until: Option<&Progress<'_>>,
        parse: fn(&str) -> Result<T, BodyError>,
    ) -> Result<Result<T, NoDocument>, VolumeError> {
        let mut tries = 0;
        loop {
            let answer = match client.exchange(request.clone(), QUERY_BUDGET).await {
                Ok(answer) => answer,
                Err(error) => {
                    let mapped = map_exchange_error(&error, self.volume_id(), remote);
                    return match error {
                        // No such document is that long: a server that doesn't know the question
                        // answered with the object itself.
                        ExchangeError::BodyTooLarge { .. } => Ok(Err(NoDocument::Garbled(mapped))),
                        ExchangeError::Transport(_) => Err(mapped),
                    };
                }
            };
            let refused = if answer.status.is_success() {
                match parse(&answer.text()) {
                    Ok(document) => return Ok(Ok(document)),
                    Err(BodyError::Embedded(error)) => error,
                    Err(garbled) => return Ok(Err(NoDocument::Garbled(body_error(&garbled, remote)))),
                }
            } else {
                Box::new(S3Error::from_response(answer.status, &answer.text()))
            };
            if !refused.is_retryable() {
                return Ok(Err(NoDocument::Refused(refused)));
            }
            tries += 1;
            let Some(wait) = retry_after(tries) else {
                return Err(map_s3_error(&refused, remote));
            };
            self.wait_before_asking_again(wait, until).await?;
        }
    }

    async fn wait_before_asking_again(&self, wait: Duration, until: Option<&Progress<'_>>) -> Result<(), VolumeError> {
        let over = tokio::time::Instant::now() + wait;
        while let left = over.saturating_duration_since(tokio::time::Instant::now())
            && !left.is_zero()
        {
            if until.is_some_and(|progress| progress.at(0).is_break()) {
                return Err(VolumeError::Cancelled(self.volume_id().to_string().into()));
            }
            tokio::time::sleep(left.min(PROGRESS_TICK)).await;
        }
        Ok(())
    }
}
