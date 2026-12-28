//! Which [`FriendlyGitErrorKind`] a failed object read is. The object database tells "isn't
//! here" from "can't be decoded" by class, and each needs its own repair: a fetch, more of a
//! shallow clone's history, or `git fsck`.

use cmdr_fs::volume::git_error::{FriendlyGitError, FriendlyGitErrorKind};

/// A tree or blob that wouldn't read. A corruption outranks a missing object under it (a
/// delta's base, say), which `dominant_class` decides.
pub(crate) fn object_error(e: gix::Error) -> FriendlyGitError {
    let kind = if e.dominant_class() == Some(gix::error::Class::NotFound) {
        FriendlyGitErrorKind::MissingObject
    } else {
        FriendlyGitErrorKind::CorruptRepo
    };
    FriendlyGitError::with_source(kind, e.to_string(), e)
}

/// A commit (or a tag's target) that wouldn't read. In a shallow clone, one that isn't here is
/// taken to be past the clone's history: that's what such a clone leaves out. ❌ Not for a tree
/// or a blob, which every commit a shallow clone does have came with.
pub(crate) fn commit_error(repo: &gix::Repository, e: gix::Error) -> FriendlyGitError {
    past_the_history(repo, object_error(e))
}

/// A typed SHA (or its first digits) that names no commit. gix gives that failure no class, so
/// this asks the object database whether anything here starts with `sha`: one that nothing does
/// is missing, ❌ not damage, and one that several do keeps the plain answer.
pub(crate) fn sha_error(repo: &gix::Repository, sha: &str, e: gix::Error) -> FriendlyGitError {
    let nothing_has_it = gix::hash::Prefix::from_hex(sha)
        .is_ok_and(|prefix| matches!(repo.objects.lookup_prefix(prefix, None), Ok(None)));
    let mut error = object_error(e);
    if nothing_has_it {
        error.kind = FriendlyGitErrorKind::MissingObject;
    }
    past_the_history(repo, error)
}

/// A missing commit of a shallow clone, said as what it is.
fn past_the_history(repo: &gix::Repository, mut error: FriendlyGitError) -> FriendlyGitError {
    // A `.git/shallow` that can't be read leaves the plainer answer.
    if error.kind == FriendlyGitErrorKind::MissingObject && repo.is_shallow().unwrap_or(false) {
        error.kind = FriendlyGitErrorKind::ShallowBoundary;
    }
    error
}
