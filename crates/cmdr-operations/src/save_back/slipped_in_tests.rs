//! Somebody else's save that gets in behind the last look at the file.

use super::*;

/// When somebody else's save slips past the last look at the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SlipsIn {
    /// Right before the file is moved aside.
    BeforeTheMove,
    /// Into the moved file, which another program has open.
    IntoTheAside,
    Never,
}

/// A server that replaces through an aside, with somebody else at work on the file.
struct BusyServer {
    inner: Arc<InMemoryVolume>,
    slips_in: SlipsIn,
    theirs: &'static [u8],
}

crate::forward_volume_methods!(impl Volume for BusyServer, inner => every_other_method {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn rename<'a>(
        &'a self,
        from: &'a AppPath,
        to: &'a AppPath,
        force: bool,
    ) -> Pin<Box<dyn Future<Output = Result<(), VolumeError>> + Send + 'a>> {
        Box::pin(async move {
            let sets_aside = from == file();
            let date = self.inner.get_metadata(from).await?.modified_at.unwrap_or(0);
            if sets_aside && self.slips_in == SlipsIn::BeforeTheMove {
                self.inner.replace_file_from_outside(from, self.theirs.to_vec(), date);
            }
            self.inner.rename(from, to, force).await?;
            if sets_aside && self.slips_in == SlipsIn::IntoTheAside {
                // Whatever date the move left it.
                let date = self.inner.get_metadata(to).await?.modified_at.unwrap_or(0);
                self.inner.replace_file_from_outside(to, self.theirs.to_vec(), date);
            }
            Ok(())
        })
    }
});

/// The version their save left, of the old one's size, in the same second.
const THEIRS_ALIKE: &[u8] = b"THE VERSION ON THE SERVER";

/// ❗ Between the last look and the move aside, and through an open handle after it, somebody's save
/// can still get in. It went aside with the file, so it's looked at once more before it's deleted.
#[tokio::test]
async fn a_save_that_slipped_in_is_kept_beside_and_the_person_hears() {
    for slips_in in [SlipsIn::BeforeTheMove, SlipsIn::IntoTheAside, SlipsIn::Never] {
        for (theirs, versions) in [
            (THEIRS, None),
            (THEIRS_ALIKE, Some(TaggedBy::Write)),
            // ❗ Every version differs after a move there, so ❌ none is a sign of anything.
            (THEIRS, Some(TaggedBy::WriteAndPath)),
        ] {
            let label = format!("{slips_in:?}, {versions:?}");
            let server = InMemoryVolume::new("Server");
            let rig = Rig::on(match versions {
                Some(versions) => server.with_version_tags(versions),
                None => server,
            })
            .await;
            let save = rig.save().await;
            let busy = BusyServer {
                inner: Arc::clone(&rig.server),
                slips_in,
                theirs,
            };
            rig.engine.volumes().register(&server_id(), Arc::new(busy));

            landed_as(rig.run(save, quiet).await);

            assert_eq!(read(&rig.server, file()).await.as_deref(), Some(NEW), "{label}");
            let heard = rig.engine.events().leftovers_kept.lock_ignore_poison().clone();
            if slips_in == SlipsIn::Never {
                rig.assert_only(NEW).await;
                assert!(heard.is_empty(), "{label}: {heard:?}");
                continue;
            }
            assert_eq!(
                names(&rig.server).await,
                ["site (recovered).conf", "site.conf"],
                "{label}"
            );
            let kept = read(&rig.server, app_path!("/etc/site (recovered).conf")).await;
            assert_eq!(kept.as_deref(), Some(theirs), "{label}");
            let expected = KeptLeftover::NewerVersionKept {
                name: "site.conf".to_owned(),
                kept_name: "site (recovered).conf".to_owned(),
            };
            assert_eq!(heard.len(), 1, "{label}: {heard:?}");
            assert_eq!(
                (&*heard[0].volume_name, &heard[0].kept),
                ("Server", &expected),
                "{label}"
            );
        }
    }
}

/// What the file held when the session last read or wrote it, as a session tells the engine.
fn holding(look: OriginalLook, bytes: &[u8]) -> OriginalLook {
    look.holding(*blake3::hash(bytes).as_bytes())
}

/// A server that counts a rename as a change dates the file anew as it goes aside, and the new one as it
/// lands. Neither is somebody's save.
#[tokio::test]
async fn a_server_that_dates_a_renamed_file_anew_is_nobody_elses_save() {
    // An ETag from the write tells by itself; one that changes with the rename, or none, leaves the bytes.
    for versions in [None, Some(TaggedBy::Write), Some(TaggedBy::WriteAndPath)] {
        let server = InMemoryVolume::new("Server").with_renames_that_redate();
        let rig = Rig::on(match versions {
            Some(versions) => server.with_version_tags(versions),
            None => server,
        })
        .await;
        let mut over = holding(rig.look().await, OLD);
        for content in [NEW, b"once more", b"and again"] {
            let save = SaveBack {
                snapshot: rig.snapshot(content),
                over,
                ..rig.save().await
            };
            let landed = landed_as(rig.run(save, quiet).await);
            rig.assert_only(content).await;
            assert_eq!(
                landed.look,
                rig.look().await,
                "{versions:?}: the look is the landed file's"
            );
            over = holding(landed.look, content);
        }
        let heard = rig.engine.events().leftovers_kept.lock_ignore_poison().clone();
        assert!(heard.is_empty(), "{versions:?}: {heard:?}");
    }
}

/// ❗ And where somebody did save, or nobody can tell, the file that went aside is kept.
#[tokio::test]
async fn on_such_a_server_a_save_that_slipped_in_is_still_kept() {
    for (slips_in, is_known) in [
        (SlipsIn::BeforeTheMove, true),
        (SlipsIn::IntoTheAside, true),
        (SlipsIn::BeforeTheMove, false),
        (SlipsIn::Never, false),
    ] {
        let label = format!("{slips_in:?}, known: {is_known}");
        let rig = Rig::on(InMemoryVolume::new("Server").with_renames_that_redate()).await;
        let mut save = rig.save().await;
        if is_known {
            save.over = holding(save.over, OLD);
        }
        let busy = BusyServer {
            inner: Arc::clone(&rig.server),
            slips_in,
            theirs: THEIRS_ALIKE,
        };
        rig.engine.volumes().register(&server_id(), Arc::new(busy));

        landed_as(rig.run(save, quiet).await);

        let kept = read(&rig.server, app_path!("/etc/site (recovered).conf")).await;
        let expected = if slips_in == SlipsIn::Never { OLD } else { THEIRS_ALIKE };
        assert_eq!(kept.as_deref(), Some(expected), "{label}");
        assert_eq!(read(&rig.server, file()).await.as_deref(), Some(NEW), "{label}");
    }
}
