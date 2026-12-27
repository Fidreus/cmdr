//! Who may read a saved file, once it lands and while it uploads.

use super::*;

/// An account's own server: what it makes is `ME`'s, and it may hand a file to a group it's in.
struct AccountsServer {
    inner: Arc<InMemoryVolume>,
    in_groups: &'static [u32],
    /// The mode each upload asked for.
    uploads_wore: Arc<Mutex<Vec<Option<u32>>>>,
}

const ME: OwnerIds = OwnerIds { user: 501, group: 20 };
const HER_TEAM: OwnerIds = OwnerIds { user: 502, group: 34 };

crate::forward_volume_methods!(impl Volume for AccountsServer, inner => every_other_method {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn write_from_stream<'a>(
        &'a self,
        dest: &'a AppPath,
        mode: cmdr_fs::volume::WriteMode,
        length: cmdr_fs::volume::StreamLength,
        stream: Box<dyn cmdr_fs::volume::VolumeReadStream>,
        on_progress: &'a (dyn Fn(cmdr_fs::volume::StreamWriteProgress) -> std::ops::ControlFlow<()> + Sync),
    ) -> Pin<Box<dyn Future<Output = Result<cmdr_fs::volume::StreamWritten, VolumeError>> + Send + 'a>> {
        Box::pin(async move {
            let asked = stream.metadata(cmdr_fs::metadata::MetadataClasses::MODE).mode;
            self.uploads_wore.lock_ignore_poison().push(asked);
            let written = self.inner.write_from_stream(dest, mode, length, stream, on_progress).await?;
            self.inner.set_owner(dest, ME);
            Ok(written)
        })
    }
    fn write_owner<'a>(
        &'a self,
        path: &'a AppPath,
        owner: OwnerIds,
    ) -> Pin<Box<dyn Future<Output = Result<AttributeState, VolumeError>> + Send + 'a>> {
        Box::pin(async move {
            if self.in_groups.contains(&owner.group) {
                self.inner.set_owner(path, OwnerIds { group: owner.group, ..ME });
            }
            self.inner.read_attributes(path).await
        })
    }
});

/// Saves over her `mode` file, or beside it, as `ME`. Answers what the file wears then, what the
/// upload asked for, and whether the save says that the mode changed.
async fn saved_by_me(mode: u32, in_groups: &'static [u32], which: Which) -> (AttributeState, u32, bool) {
    let rig = Rig::new().await;
    rig.mode(mode).await;
    rig.server.set_owner(file(), HER_TEAM);
    let uploads_wore = Arc::new(Mutex::new(Vec::new()));
    let server = AccountsServer {
        inner: Arc::clone(&rig.server),
        in_groups,
        uploads_wore: Arc::clone(&uploads_wore),
    };
    let save = rig.save().await;
    rig.engine.volumes().register(&server_id(), Arc::new(server));
    let landed = landed_as(match which {
        Which::Over => rig.run(save, quiet).await,
        Which::Beside => {
            let started = rig.engine.save_beside(
                server_id(),
                file().to_owned(),
                None,
                None,
                save.snapshot,
                Arc::new(quiet),
            );
            ended(started).await
        }
    });
    let wears = rig.server.read_attributes(&landed.path).await.expect("reads");
    let asked = uploads_wore.lock_ignore_poison().clone();
    let [Some(asked)] = asked[..] else {
        panic!("one upload, which says its mode: {asked:?}");
    };
    (wears, asked, landed.mode_changed)
}

/// ❗ The group bits are for HER group. In a group she never shared the file with, only what
/// everybody may do is left.
#[tokio::test]
async fn a_file_that_changes_groups_is_open_to_no_new_people() {
    for which in [Which::Over, Which::Beside] {
        for (mode, left) in [
            (0o640, 0o600),
            (0o660, 0o600),
            (0o664, 0o644),
            (0o775, 0o755),
            (0o644, 0o644),
            (0o600, 0o600),
        ] {
            let (wears, _, changed) = saved_by_me(mode, &[], which).await;
            assert_eq!(wears.mode, Some(left), "{mode:o}, {which:?}");
            assert_eq!(changed, mode != left, "{mode:o}, {which:?}");

            let (wears, _, changed) = saved_by_me(mode, &[34], which).await;
            assert_eq!(wears.mode, Some(mode), "{mode:o}, {which:?}: still her group's");
            assert_eq!(wears.owner.map(|owner| owner.group), Some(34));
            assert!(!changed);
        }
    }
}

/// ❗ While it uploads, a file is open to nobody its original wasn't: a mode of no bits at all is
/// one, ❌ never "none given", which every server answers with its default. Nor to the account's own
/// group, which may not be the file's.
#[tokio::test]
async fn a_private_file_is_private_while_it_uploads() {
    for (mode, asked_for) in [
        (0o000, 0o600),
        (0o400, 0o600),
        (0o640, 0o600),
        (0o664, 0o644),
        (0o755, 0o755),
    ] {
        let (wears, asked, _) = saved_by_me(mode, &[34], Which::Over).await;
        assert_eq!(asked, asked_for, "{mode:o}");
        assert_eq!(wears.mode, Some(mode), "{mode:o}: exactly, once it lands");
    }
}

/// A share that takes a small file in one request and would give it its name with it
/// (`Volume::write_and_land`).
struct LandsSmallFiles {
    inner: Arc<InMemoryVolume>,
    asked: Arc<Mutex<Vec<String>>>,
}

crate::forward_volume_methods!(impl Volume for LandsSmallFiles, inner => every_other_method {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn write_is_single_shot<'a>(
        &'a self,
        _length: cmdr_fs::volume::StreamLength,
    ) -> Pin<Box<dyn Future<Output = bool> + Send + 'a>> {
        Box::pin(async { true })
    }
    fn write_and_land<'a>(
        &'a self,
        temp: &'a AppPath,
        final_path: &'a AppPath,
        length: cmdr_fs::volume::StreamLength,
        stream: Box<dyn cmdr_fs::volume::VolumeReadStream>,
        on_progress: &'a (dyn Fn(cmdr_fs::volume::StreamWriteProgress) -> std::ops::ControlFlow<()> + Sync),
    ) -> Pin<Box<dyn Future<Output = Result<cmdr_fs::volume::LandedWrite, VolumeError>> + Send + 'a>> {
        self.asked.lock_ignore_poison().push(final_path.wire().into_owned());
        self.inner.write_and_land(temp, final_path, length, stream, on_progress)
    }
});

/// ❗ A save never takes the road that names a small file with its last byte: what the file wears goes
/// on before it gets its name, and the look at the original comes right before the swap.
#[tokio::test]
async fn a_small_save_is_dressed_before_it_gets_its_name() {
    let rig = Rig::new().await;
    rig.mode(0o600).await;
    let save = rig.save().await;
    let asked = Arc::new(Mutex::new(Vec::new()));
    let share = LandsSmallFiles {
        inner: Arc::clone(&rig.server),
        asked: Arc::clone(&asked),
    };
    rig.engine.volumes().register(&server_id(), Arc::new(share));

    landed_as(rig.run(save, quiet).await);
    landed_as(ended(rig.beside(NEW)).await);

    assert_eq!(*asked.lock_ignore_poison(), Vec::<String>::new());
    for path in [FILE, BESIDE] {
        let path = AppPath::from_normalized(path).expect("a path");
        let wears = rig.server.read_attributes(path).await.expect("there");
        assert_eq!(wears.mode, Some(0o600), "{path:?}");
    }
}
