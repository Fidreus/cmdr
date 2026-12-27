//! A save on a server that goes away: every step it can go at, on every kind of server, and what
//! the save says once it's back, or never is, or the person cancels.

use super::*;

// ── A server that drops ──────────────────────────────────────────────────────

/// How the server puts a new file in an old one's place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Replaces {
    /// One rename over it (NFS).
    InOneStep,
    /// The same, for a file that got the old one's access list first (SMB).
    WithItsAccess,
    /// The old one renamed aside first (SFTP, WebDAV, a phone).
    ThroughAnAside,
    /// Nothing staged: an object store.
    Whole,
}

/// Where the connection goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cut {
    FirstLook,
    Upload,
    AsideUnsent,
    AsideUnanswered,
    RenameUnsent,
    RenameUnanswered,
    PublishUnsent,
    PublishUnanswered,
}

impl Cut {
    /// The server does what was cut off.
    fn unanswered(self) -> bool {
        matches!(
            self,
            Self::AsideUnanswered | Self::RenameUnanswered | Self::PublishUnanswered
        )
    }
}

const EVERY_DROP: [(Replaces, Cut); 14] = [
    (Replaces::ThroughAnAside, Cut::FirstLook),
    (Replaces::ThroughAnAside, Cut::Upload),
    (Replaces::ThroughAnAside, Cut::AsideUnsent),
    (Replaces::ThroughAnAside, Cut::AsideUnanswered),
    (Replaces::ThroughAnAside, Cut::RenameUnsent),
    (Replaces::ThroughAnAside, Cut::RenameUnanswered),
    (Replaces::InOneStep, Cut::FirstLook),
    (Replaces::InOneStep, Cut::Upload),
    (Replaces::InOneStep, Cut::RenameUnsent),
    (Replaces::InOneStep, Cut::RenameUnanswered),
    (Replaces::WithItsAccess, Cut::Upload),
    (Replaces::Whole, Cut::FirstLook),
    (Replaces::Whole, Cut::PublishUnsent),
    (Replaces::Whole, Cut::PublishUnanswered),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Meanwhile {
    ComesBack,
    /// Somebody saves the file before the server is back.
    ComesBackChanged,
    StaysGone,
    Cancel,
    /// Another task has the connection back at the moment the cancel comes.
    CancelOnceBack,
}

struct Dropped {
    label: String,
    outcome: SaveOutcome,
    server: Arc<InMemoryVolume>,
    waited: bool,
    /// The save's own, whose ledger holds what its landing left.
    state: Arc<WriteOperationState>,
    look: OriginalLook,
}

/// One save on a server that goes away at `cut`, driven without the queue so its patience can be
/// short.
async fn dropping(drop: (Replaces, Cut), meanwhile: Meanwhile) -> Dropped {
    dropping_as(drop, meanwhile, Which::Over).await
}

/// [`dropping`] at every step on every kind of server, all at once: each waits for its server, and has a rig
/// of its own.
async fn dropping_at_each(meanwhile: Meanwhile) -> Vec<Dropped> {
    futures_util::future::join_all(EVERY_DROP.map(|cut| dropping(cut, meanwhile))).await
}

async fn dropping_as((replaces, cut): (Replaces, Cut), meanwhile: Meanwhile, which: Which) -> Dropped {
    let label = format!("{replaces:?}/{cut:?}/{meanwhile:?}/{which:?}");
    let engine = TestOperations::new();
    let server = match replaces {
        Replaces::Whole => a_store().with_backend_kind(BackendKind::S3),
        Replaces::ThroughAnAside => InMemoryVolume::new("Server").with_backend_kind(BackendKind::Smb),
        Replaces::InOneStep | Replaces::WithItsAccess => {
            let server = InMemoryVolume::new("Server")
                .with_backend_kind(BackendKind::Smb)
                .with_atomic_replace_rename();
            match replaces {
                Replaces::WithItsAccess => server.with_access(SavedAccess::Kept),
                _ => server,
            }
        }
    };
    let rig = Rig::on(server).await;
    let look = rig.look().await;
    let server = Arc::clone(&rig.server);
    let nas = OutageVolume::forwarding(Arc::clone(&server), &format!("save-{label}"));
    let path = Path::new(match which {
        Which::Over => FILE,
        Which::Beside => BESIDE,
    });
    match cut {
        Cut::FirstLook => nas.drop_at_stat_of(path),
        Cut::Upload | Cut::PublishUnsent => nas.drop_at_write(0),
        Cut::PublishUnanswered => nas.drop_after_write(0),
        Cut::AsideUnsent => nas.drop_at_rename_of(path, RenameDrop::BeforeTheServerSeesIt),
        Cut::AsideUnanswered => nas.drop_at_rename_of(path, RenameDrop::AfterTheServerPerformsIt),
        Cut::RenameUnsent => nas.drop_at_rename_onto(path, RenameDrop::BeforeTheServerSeesIt),
        Cut::RenameUnanswered => nas.drop_at_rename_onto(path, RenameDrop::AfterTheServerPerformsIt),
    }
    let budget = match meanwhile {
        Meanwhile::StaysGone => Duration::from_millis(200),
        _ => Duration::from_secs(30),
    };
    let state = Arc::new(
        engine
            .new_operation_state(Duration::from_millis(50))
            .with_in_flight_ledger(crate::in_flight_temps::Ledger::for_test())
            .with_outage_policy(OutagePolicy {
                budget,
                cadence: CADENCE,
                poll_every: Duration::from_millis(5),
                attempt_timeout: Duration::from_secs(1),
            }),
    );
    let op = engine.register_state(&format!("op-{label}"), Arc::clone(&state));
    let heard = Arc::new(Mutex::new(Vec::new()));
    let hears = Arc::clone(&heard);
    let progress = report_to(
        &state,
        op.id(),
        None,
        Arc::new(move |said| hears.lock_ignore_poison().push(said)),
    );
    let during = {
        let (state, nas, server) = (Arc::clone(&state), Arc::clone(&nas), Arc::clone(&server));
        let (engine, id): (crate::Operations, _) = (engine.clone(), op.id().clone());
        tokio::spawn(async move {
            wait_until_async(WAIT, "the save waits for the server", || {
                state.outage.waiting_for().is_some()
            })
            .await;
            match meanwhile {
                Meanwhile::ComesBack => nas.become_reachable(),
                Meanwhile::ComesBackChanged => {
                    // At its name, unless the landing has it aside right now: then it's a new file.
                    if server.get_metadata(file()).await.is_ok() {
                        server.replace_file_from_outside(file(), THEIRS.to_vec(), 7);
                    } else {
                        server.create_file(file(), THEIRS).await.expect("saved");
                    }
                    nas.become_reachable();
                }
                Meanwhile::Cancel => {
                    engine.cancel_write_operation(&id, false);
                }
                Meanwhile::CancelOnceBack => {
                    nas.reconnected_elsewhere();
                    engine.cancel_write_operation(&id, false);
                }
                Meanwhile::StaysGone => {}
            }
        })
    };
    let volume = Arc::clone(&nas) as Arc<dyn Volume>;
    let snapshot = rig.snapshot(NEW);
    let placing = Placing {
        state: &state,
        volume: &volume,
        volume_id: &server_id(),
        path: file(),
        local: &snapshot,
        progress: Some(&progress),
    };
    let saving = async {
        match which {
            Which::Over => placing.over(look).await,
            Which::Beside => placing.beside(None).await,
        }
    };
    let outcome = tokio::time::timeout(Duration::from_secs(30), saving)
        .await
        .expect("it ends");
    during.abort();
    let waited = heard.lock_ignore_poison().contains(&SaveProgress::WaitingForServer);
    Dropped {
        label,
        outcome,
        server,
        waited,
        state,
        look,
    }
}

#[tokio::test]
async fn a_dropped_server_is_waited_for_and_the_save_lands() {
    for ran in dropping_at_each(Meanwhile::ComesBack).await {
        let label = &ran.label;
        assert!(ran.waited, "{label}: the wait is said");
        let landed = landed_as(ran.outcome);
        assert_eq!(read(&ran.server, file()).await.as_deref(), Some(NEW), "{label}");
        assert_eq!(names(&ran.server).await, ["site.conf"], "{label}: nothing beside it");
        assert_eq!(landed.look, look_at(&ran.server).await, "{label}");
    }
}

/// ❗ Whatever the drop cut off, somebody else's save is never lost: it's at the name.
#[tokio::test]
async fn a_file_saved_while_the_server_was_away_stays() {
    // Where our rename went through before the drop, theirs came after ours, onto it.
    for ran in dropping_at_each(Meanwhile::ComesBackChanged).await {
        let label = &ran.label;
        assert!(
            !matches!(ran.outcome, SaveOutcome::Landed(_)),
            "{label}: {:?}",
            ran.outcome
        );
        assert_eq!(read(&ran.server, file()).await.as_deref(), Some(THEIRS), "{label}");
    }
}

#[tokio::test]
async fn a_server_that_stays_away_says_so_and_keeps_one_whole_file() {
    for ran in dropping_at_each(Meanwhile::StaysGone).await {
        assert!(
            matches!(ran.outcome, SaveOutcome::ServerAway),
            "{}: {:?}",
            ran.label,
            ran.outcome
        );
        assert_a_whole_version_is_there(&ran).await;
    }
}

/// The server is back, and the sweep that puts the file back hasn't got to it: a save that comes
/// first waits for that, ❌ it doesn't say the file is gone.
#[tokio::test]
async fn a_file_set_aside_by_a_cut_off_save_isnt_gone() {
    let ran = dropping((Replaces::ThroughAnAside, Cut::AsideUnanswered), Meanwhile::StaysGone).await;
    assert_eq!(read(&ran.server, file()).await, None, "its name is empty for now");
    let dir = TestDir::new("save-set-aside");
    let snapshot = dir.join("snapshot");
    std::fs::write(&snapshot, NEW).expect("snapshot");
    let volume = Arc::clone(&ran.server) as Arc<dyn Volume>;
    let id = server_id();
    let placing = |state| Placing {
        state,
        volume: &volume,
        volume_id: &id,
        path: file(),
        local: &snapshot,
        progress: None,
    };

    let outcome = placing(&ran.state).over(ran.look).await;
    assert!(matches!(outcome, SaveOutcome::ServerAway), "{outcome:?}");

    // One whose ledger knows nothing of it has no such hope.
    let engine = TestOperations::new();
    let knows_nothing = engine
        .new_operation_state(Duration::from_millis(50))
        .with_in_flight_ledger(crate::in_flight_temps::Ledger::for_test());
    let outcome = placing(&Arc::new(knows_nothing)).over(ran.look).await;
    assert!(
        matches!(outcome, SaveOutcome::Refused(SaveRefusal::Gone)),
        "{outcome:?}"
    );
}

/// ❗ "Canceled" says the server is as it was, so a save that may have landed never says it.
#[tokio::test]
async fn a_cancel_while_the_server_is_away_keeps_one_whole_file() {
    for meanwhile in [Meanwhile::Cancel, Meanwhile::CancelOnceBack] {
        for ran in dropping_at_each(meanwhile).await {
            let label = &ran.label;
            let there = read(&ran.server, file()).await;
            match ran.outcome {
                SaveOutcome::Canceled => {
                    assert_eq!(there.as_deref(), Some(OLD), "{label}: canceled means untouched");
                }
                SaveOutcome::Landed(ref landed) => {
                    assert_eq!(there.as_deref(), Some(NEW), "{label}");
                    assert_eq!(landed.look, look_at(&ran.server).await, "{label}");
                }
                SaveOutcome::ServerAway => {}
                ref other => panic!("{label}: {other:?}"),
            }
            assert_a_whole_version_is_there(&ran).await;
        }
    }
}

/// With the server there to say so, a rename that never got through is no riddle: the temp is still
/// there, and once it's taken away nothing can land it.
#[tokio::test]
async fn a_cancel_with_the_server_back_knows_whether_it_landed() {
    for which in [Which::Over, Which::Beside] {
        let drop = (Replaces::InOneStep, Cut::RenameUnsent);
        let ran = dropping_as(drop, Meanwhile::CancelOnceBack, which).await;
        assert!(
            matches!(ran.outcome, SaveOutcome::Canceled | SaveOutcome::Landed(_)),
            "{}: {:?}",
            ran.label,
            ran.outcome
        );
        let names = names(&ran.server).await;
        assert!(names.iter().all(|name| !name.contains("cmdr-tmp")), "{names:?}");
    }
}

/// A new file beside the edited one, whose first rename is onto a free name.
#[tokio::test]
async fn a_copy_that_may_have_landed_never_says_canceled() {
    for meanwhile in [Meanwhile::Cancel, Meanwhile::CancelOnceBack] {
        for (replaces, cut) in EVERY_DROP {
            if matches!(cut, Cut::FirstLook | Cut::AsideUnsent | Cut::AsideUnanswered) {
                continue; // nothing is looked at under its name first, or moved aside for it
            }
            let ran = dropping_as((replaces, cut), meanwhile, Which::Beside).await;
            let label = &ran.label;
            let there = read(&ran.server, app_path!("/etc/site (my edit).conf")).await;
            match ran.outcome {
                SaveOutcome::Canceled => assert_eq!(there, None, "{label}"),
                SaveOutcome::Landed(_) => assert_eq!(there.as_deref(), Some(NEW), "{label}"),
                SaveOutcome::ServerAway => {}
                ref other => panic!("{label}: {other:?}"),
            }
            if cut.unanswered() {
                assert_eq!(there.as_deref(), Some(NEW), "{label}: the server did it");
            }
            assert_eq!(read(&ran.server, file()).await.as_deref(), Some(OLD), "{label}");
        }
    }
}

/// The old version or the new one, whole, under one of the names in the folder.
async fn assert_a_whole_version_is_there(ran: &Dropped) {
    let mut whole = false;
    for name in names(&ran.server).await {
        let bytes = read(&ran.server, &app_path_buf(&format!("/etc/{name}"))).await;
        whole |= bytes.as_deref() == Some(OLD) || bytes.as_deref() == Some(NEW);
    }
    assert!(whole, "{}: no whole version left", ran.label);
}
