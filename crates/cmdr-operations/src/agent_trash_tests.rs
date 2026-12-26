//! An agent's trash takes a folder whole (#1993 M9a): `trashItemAtURL` moves it in one call and
//! can't leave a child behind, so, like a rename, it walks the tree first and refuses a protected
//! entry the person's yes didn't cover, before anything goes. `protected_a_move_carries` with no
//! destination runs the same walk for the agent tools' plan. A person's trash of the same tree is the control.
#![cfg(unix)]

use cmdr_fs::volume::root_volume_id;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use cmdr_fs::ignore_poison::IgnorePoison;
use cmdr_fs::testing::wait_until_async;
use cmdr_operation_log::types::Initiator;

use crate::CarriedProtected;
use crate::agent_landing_tests::{AgentRules, private};
use crate::event_sinks::CollectorEventSink;
use crate::host::OperationEventSink;
use crate::testing::{TestOperations, app_path_of};
use crate::types::{AgreedGround, StartAnswers, WriteOperationConfig, WriteOperationError};

const WAIT: Duration = Duration::from_secs(10);

fn engine() -> TestOperations {
    let engine = TestOperations::with(|builder| builder.protected_entries(Arc::new(AgentRules)));
    engine.register_local_root();
    engine
}

fn write(root: &Path, rel: &str, content: &str) {
    let at = root.join(rel);
    std::fs::create_dir_all(at.parent().expect("a parent")).expect("a folder");
    std::fs::write(at, content).expect("a file");
}

/// `proj/` holding `notes.txt` and `deploy/.ssh/id_ed25519`.
fn proj_tree() -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("a scratch folder");
    write(dir.path(), "proj/notes.txt", "notes");
    write(dir.path(), "proj/deploy/.ssh/id_ed25519", "PRIVATE");
    dir
}

fn agent(agreed: AgreedGround) -> WriteOperationConfig {
    WriteOperationConfig {
        answers: Some(StartAnswers {
            agreed,
            ..StartAnswers::skipping_clashes()
        }),
        ..WriteOperationConfig::default()
    }
}

async fn trash(engine: &TestOperations, sink: &Arc<CollectorEventSink>, place: &Path, config: WriteOperationConfig) {
    engine
        .trash_files_start(
            Arc::clone(sink) as Arc<dyn OperationEventSink>,
            vec![app_path_of(place)],
            None,
            config,
            Initiator::Agent,
            None,
        )
        .await
        .expect("it starts");
    wait_until_async(WAIT, "the trash to end", || {
        !sink.settled.lock_ignore_poison().is_empty()
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_plans_walk_names_what_a_trash_takes_along_and_asks_nothing_about_a_landing() {
    let engine = engine();
    let dir = proj_tree();
    let root = dir.path().canonicalize().expect("real");
    // A folder named like an autostart place: a trash lands nowhere, so it's no question, and
    // the walk still goes in to find what sits under it.
    write(&root, "LaunchAgents/.ssh/key", "PRIVATE TOO");
    let sources = [app_path_of(&root.join("proj")), app_path_of(&root.join("LaunchAgents"))];

    let found = engine
        .protected_a_move_carries(&root_volume_id(), &sources, None, &Default::default())
        .await
        .expect("it walks");

    let mut paths: Vec<&str> = found.iter().map(CarriedProtected::path).collect();
    paths.sort_unstable();
    assert_eq!(
        paths,
        [
            format!("{}/LaunchAgents/.ssh", root.display()),
            format!("{}/proj/deploy/.ssh", root.display())
        ]
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
    );
    assert!(found.iter().all(|hit| matches!(hit, CarriedProtected::Holds { .. })));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_agents_trash_of_a_folder_holding_credentials_refuses_before_anything_goes() {
    let engine = engine();
    let dir = proj_tree();
    let root = dir.path().canonicalize().expect("real");
    let sink = Arc::new(CollectorEventSink::new());
    // Real trash: if the refusal ever stops holding, the fixture must not stay in the Trash.
    #[cfg(target_os = "macos")]
    let _cleanup = crate::testing::TrashCleanup::of(&[root.join("proj")]);

    trash(&engine, &sink, &root.join("proj"), agent(AgreedGround::nothing())).await;

    let errors = sink.errors.lock_ignore_poison();
    assert!(
        matches!(
            errors.first().map(|event| &event.error),
            Some(WriteOperationError::HoldsProtected { path }) if path.ends_with("proj/deploy/.ssh")
        ),
        "{errors:?}"
    );
    assert!(root.join("proj/deploy/.ssh/id_ed25519").exists(), "nothing went");
    assert!(root.join("proj/notes.txt").exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_yes_to_one_secret_never_trashes_another_the_question_didnt_name() {
    let engine = engine();
    let dir = proj_tree();
    let root = dir.path().canonicalize().expect("real");
    write(&root, "proj/other/.ssh/id_rsa", "PRIVATE TOO");
    let sink = Arc::new(CollectorEventSink::new());
    #[cfg(target_os = "macos")]
    let _cleanup = crate::testing::TrashCleanup::of(&[root.join("proj")]);
    let agreed = AgreedGround {
        carried: vec![(app_path_of(&root.join("proj/deploy/.ssh")), private())],
        landing: Vec::new(),
    };

    trash(&engine, &sink, &root.join("proj"), agent(agreed)).await;

    let errors = sink.errors.lock_ignore_poison();
    assert!(
        matches!(
            errors.first().map(|event| &event.error),
            Some(WriteOperationError::HoldsProtected { path }) if path.ends_with("proj/other/.ssh")
        ),
        "{errors:?}"
    );
    assert!(root.join("proj/other/.ssh/id_rsa").exists(), "nothing went");
}

/// The control, and the agreed case: a person's trash never walks, and an agent's, with a yes that
/// names the entry, goes. Real trash, so macOS only (the cleanup takes the item back out).
#[cfg(target_os = "macos")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_persons_trash_and_an_agreed_agents_trash_both_take_the_folder_whole() {
    for agreed in [None, Some(true)] {
        let engine = engine();
        let dir = proj_tree();
        let root = dir.path().canonicalize().expect("real");
        let proj = root.join("proj");
        let _cleanup = crate::testing::TrashCleanup::of(&[&proj]);
        let sink = Arc::new(CollectorEventSink::new());
        let config = match agreed {
            None => WriteOperationConfig::default(),
            Some(_) => agent(AgreedGround {
                carried: vec![(app_path_of(&proj.join("deploy/.ssh")), private())],
                landing: Vec::new(),
            }),
        };

        trash(&engine, &sink, &proj, config).await;

        assert!(sink.errors.lock_ignore_poison().is_empty(), "{agreed:?}");
        assert!(!proj.exists(), "the folder went whole ({agreed:?})");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_cancelled_plan_walk_stops_and_fails_closed() {
    let engine = engine();
    let dir = proj_tree();
    let root = dir.path().canonicalize().expect("real");
    let cancel = tokio_util::sync::CancellationToken::new();
    cancel.cancel();

    let walked = engine
        .protected_a_move_carries(&root_volume_id(), &[app_path_of(&root.join("proj"))], None, &cancel)
        .await;

    assert!(
        walked.is_err(),
        "a stopped walk never answers as if nothing was found: {walked:?}"
    );
}
