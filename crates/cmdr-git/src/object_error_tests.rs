//! Which kind an object that can't be read gets: missing, past a shallow clone's history, or
//! damaged. Each has repair copy of its own, so the wrong one sends people to the wrong fix.

#![cfg(test)]

use std::path::{Path, PathBuf};

use crate::test_fixtures::{Fixture, cleanup, discover_repo, git_cli, row_at, temp_dir};
use crate::{log, tree};
use cmdr_fs::volume::git_error::FriendlyGitErrorKind;

/// A repo with two commits, and both their ids, the older one first.
fn two_commits(name: &str) -> (PathBuf, gix::ObjectId, gix::ObjectId) {
    let dir = temp_dir("object_error", name);
    let mut fixture = Fixture::init(dir.clone());
    let older = fixture.commit_file("a.txt", b"one\n", "older");
    let newer = fixture.commit_file("a.txt", b"two\n", "newer");
    (dir, older, newer)
}

/// `source` cloned with its newest commit only.
fn shallow_clone_of(source: &Path, name: &str) -> PathBuf {
    let dir = temp_dir("object_error", name);
    // A plain path clones by copying every object, whatever the depth.
    let url = format!("file://{}", source.display());
    git_cli(&dir, &["clone", "-q", "--depth", "1", &url, "."]);
    dir
}

fn loose_object(repo: &Path, id: gix::ObjectId) -> PathBuf {
    let hex = id.to_string();
    repo.join(".git/objects").join(&hex[..2]).join(&hex[2..])
}

fn remove_object(repo: &Path, id: gix::ObjectId) {
    std::fs::remove_file(loose_object(repo, id)).expect("the fixture's objects are loose");
}

#[test]
fn a_sha_the_repo_doesnt_have_is_a_missing_object() {
    let (dir, ..) = two_commits("unknown_sha");
    let (handle, _root) = discover_repo(&dir).unwrap();
    for sha in ["deadbeefdeadbeefdeadbeefdeadbeefdeadbeef", "deadbee"] {
        let refused = log::resolve_commit_id(&handle, sha).unwrap_err();
        assert_eq!(refused.kind, FriendlyGitErrorKind::MissingObject, "{sha}: {refused:?}");
    }
    cleanup(&dir);
}

#[test]
fn a_sha_past_a_shallow_clones_history_says_so() {
    let (source, older, newer) = two_commits("shallow_source");
    let clone = shallow_clone_of(&source, "shallow_clone");
    let (handle, root) = discover_repo(&clone).unwrap();

    let full = older.to_string();
    for sha in [&full[..], &full[..log::SHORT_SHA_LEN]] {
        let refused = log::resolve_commit_id(&handle, sha).unwrap_err();
        assert_eq!(
            refused.kind,
            FriendlyGitErrorKind::ShallowBoundary,
            "{sha}: {refused:?}"
        );
    }
    let refused = tree::list_tree(&handle, older, "", &row_at(&root, "commits/older")).unwrap_err();
    assert_eq!(refused.kind, FriendlyGitErrorKind::ShallowBoundary, "{refused:?}");
    assert_eq!(log::resolve_commit_id(&handle, &newer.to_string()).unwrap(), newer);

    cleanup(&clone);
    cleanup(&source);
}

#[test]
fn a_file_or_folder_of_a_commit_we_have_is_missing_even_in_a_shallow_clone() {
    let (dir, _older, newer) = two_commits("gone");
    // Marks the repo shallow at its newest commit, as `git clone --depth 1` does.
    std::fs::write(dir.join(".git/shallow"), format!("{newer}\n")).unwrap();
    let (handle, root) = discover_repo(&dir).unwrap();
    let blob = tree::lookup_blob(&handle, newer, "a.txt")
        .unwrap()
        .expect("the file is there");
    let tree_id = handle
        .to_thread_local()
        .find_commit(newer)
        .unwrap()
        .tree_id()
        .unwrap()
        .detach();

    remove_object(&dir, blob.id);
    let refused = tree::read_blob(&handle, blob.id).unwrap_err();
    assert_eq!(refused.kind, FriendlyGitErrorKind::MissingObject, "{refused:?}");

    remove_object(&dir, tree_id);
    let refused = tree::list_tree(&handle, newer, "", &row_at(&root, "branches/main")).unwrap_err();
    assert_eq!(refused.kind, FriendlyGitErrorKind::MissingObject, "{refused:?}");
    cleanup(&dir);
}

#[test]
fn an_object_that_is_there_but_unreadable_is_still_a_damaged_repo() {
    let (dir, _older, newer) = two_commits("damaged");
    let (handle, _root) = discover_repo(&dir).unwrap();
    let blob = tree::lookup_blob(&handle, newer, "a.txt")
        .unwrap()
        .expect("the file is there");
    remove_object(&dir, blob.id);
    std::fs::write(loose_object(&dir, blob.id), b"not an object").unwrap();

    let refused = tree::read_blob(&handle, blob.id).unwrap_err();
    assert_eq!(refused.kind, FriendlyGitErrorKind::CorruptRepo, "{refused:?}");
    cleanup(&dir);
}
