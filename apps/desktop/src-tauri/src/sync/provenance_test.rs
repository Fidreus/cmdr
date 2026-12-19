//! Who a sync run credits: a person's own dialog is theirs, a proposal is its proposer's, and the
//! session decides "the person changed it" from the plan against the proposal, ❌ never from a
//! touch. Each cell starts a real run on an engine journaling into a scratch log and reads the
//! row's initiator back.

use std::sync::Arc;
use std::time::Duration;

use cmdr_operation_log::store::{open_read_connection, read_operation};
use cmdr_operation_log::types::{ExecutionStatus, Initiator};
use cmdr_operations::testing::{CollectorEventSink, TestOperationLog};
use cmdr_sync::model::{PlanAction, SyncMode};

use super::session::{Opened, SyncSessions};
use super::test_support::{Disk, generation, opened_as, options, store};
use crate::settings::SyncSettings;
use crate::test_support::wait_until_async;

async fn pair() -> (Disk, Disk) {
    let (left, right) = (Disk::new("prov-left"), Disk::new("prov-right"));
    left.file("/L/docs/a.txt", b"new!", 2_000).await;
    left.file("/L/only-left.txt", b"l", 100).await;
    right.file("/R/docs/a.txt", b"old", 1_000).await;
    (left, right)
}

fn by(initiator: Initiator) -> Opened {
    Opened {
        by: initiator,
        continues: None,
    }
}

/// Opens a session the way a proposer's dialog opens, and waits for its comparison.
async fn open(sessions: &SyncSessions, left: &Disk, right: &Disk, opened: &Opened) -> String {
    let (id, ready) = opened_as(
        sessions,
        left.at("/L"),
        right.at("/R"),
        SyncMode::UpdateRight,
        options(),
        opened,
    )
    .await;
    ready.expect("ready");
    id
}

/// Starts the run on a journaling engine and answers who its row credits.
async fn credited(sessions: &SyncSessions, id: &str) -> Initiator {
    sessions.review(id, SyncSettings::default()).await.expect("a review");
    let log = TestOperationLog::new("sync-provenance");
    let engine = crate::operations_host::test_engine_journaling_into(&log);
    let started = sessions
        .start(
            id,
            SyncSettings::default(),
            &engine,
            Arc::new(CollectorEventSink::new()),
            100,
        )
        .await
        .expect("the run starts");
    // A run journals no row of its own: its parts do, each under the run's initiator.
    let db = log.db().to_path_buf();
    let parts = started.part_operation_ids.clone();
    let rows = move || -> Vec<cmdr_operation_log::store::OperationRow> {
        let Ok(conn) = open_read_connection(&db) else {
            return Vec::new();
        };
        parts
            .iter()
            .filter_map(|id| read_operation(&conn, id).ok().flatten())
            .collect()
    };
    wait_until_async(Duration::from_secs(5), "the run's journal rows to finish", || {
        let rows = rows();
        !rows.is_empty() && rows.iter().all(|row| row.execution_status != ExecutionStatus::Running)
    })
    .await;
    let rows = rows();
    let first = rows.first().expect("the run journaled a row").initiator;
    assert!(
        rows.iter().all(|row| row.initiator == first),
        "every part of a run credits the same initiator"
    );
    first
}

/// The row a pick lands on: the first one, `docs`.
fn first_row(sessions: &SyncSessions, id: &str) -> u32 {
    sessions.rows(id, 0, 1).expect("rows").rows[0].item_id
}

#[tokio::test]
async fn a_dialog_a_person_opened_credits_the_person() {
    let (left, right) = pair().await;
    let sessions = store();
    let id = open(&sessions, &left, &right, &Opened::own()).await;
    let docs = first_row(&sessions, &id);
    sessions
        .set_action(&id, generation(&sessions, &id), docs, Some(PlanAction::Skip))
        .expect("a pick");

    assert_eq!(credited(&sessions, &id).await, Initiator::User);
}

#[tokio::test]
async fn a_proposal_nobody_changed_credits_its_proposer() {
    for proposer in [Initiator::Agent, Initiator::AiClient] {
        let (left, right) = pair().await;
        let sessions = store();
        let id = open(&sessions, &left, &right, &by(proposer)).await;

        assert_eq!(credited(&sessions, &id).await, proposer);
    }
}

#[tokio::test]
async fn a_row_the_person_changed_makes_the_agents_proposal_mixed_provenance() {
    let (left, right) = pair().await;
    let sessions = store();
    let id = open(&sessions, &left, &right, &by(Initiator::Agent)).await;
    let docs = first_row(&sessions, &id);
    sessions
        .set_action(&id, generation(&sessions, &id), docs, Some(PlanAction::Skip))
        .expect("a pick");

    assert_eq!(credited(&sessions, &id).await, Initiator::AgentEdited);
}

/// "Edited" is a diff: a pick put back on the plan's own action changed nothing.
#[tokio::test]
async fn a_pick_put_back_is_no_edit() {
    let (left, right) = pair().await;
    let sessions = store();
    let id = open(&sessions, &left, &right, &by(Initiator::Agent)).await;
    let docs = first_row(&sessions, &id);
    sessions
        .set_action(&id, generation(&sessions, &id), docs, Some(PlanAction::Skip))
        .expect("a pick");
    sessions
        .set_action(&id, generation(&sessions, &id), docs, None)
        .expect("back to the plan's");

    assert_eq!(credited(&sessions, &id).await, Initiator::Agent);
}

/// An outside client's proposal stays the client's, whatever the person changed: the log has
/// no mixed variant for a client, and Ask Cmdr never proposed it.
#[tokio::test]
async fn an_outside_clients_proposal_stays_the_clients_after_an_edit() {
    let (left, right) = pair().await;
    let sessions = store();
    let id = open(&sessions, &left, &right, &by(Initiator::AiClient)).await;
    let docs = first_row(&sessions, &id);
    sessions
        .set_action(&id, generation(&sessions, &id), docs, Some(PlanAction::Skip))
        .expect("a pick");

    assert_eq!(credited(&sessions, &id).await, Initiator::AiClient);
}

/// A preset re-opens the dialog on its folders, so the proposal rides on to the new session
/// (`continues`). One that lands back on what was proposed changed nothing.
#[tokio::test]
async fn a_preset_that_lands_on_the_proposed_plan_is_no_edit() {
    let (left, right) = pair().await;
    let sessions = store();
    let first = open(&sessions, &left, &right, &by(Initiator::Agent)).await;
    let again = Opened {
        by: Initiator::Agent,
        continues: Some(first),
    };
    let id = open(&sessions, &left, &right, &again).await;

    assert_eq!(credited(&sessions, &id).await, Initiator::Agent);
}

/// A preset that moves the dialog to other folders is the person's change to the proposal.
#[tokio::test]
async fn a_preset_that_changes_the_folders_is_an_edit() {
    let (left, right) = pair().await;
    let (other_left, _) = (Disk::new("prov-other-left"), ());
    other_left.file("/L/docs/a.txt", b"other", 2_000).await;
    let sessions = store();
    let first = open(&sessions, &left, &right, &by(Initiator::Agent)).await;
    let again = Opened {
        by: Initiator::Agent,
        continues: Some(first),
    };
    let (id, ready) = opened_as(
        &sessions,
        other_left.at("/L"),
        right.at("/R"),
        SyncMode::UpdateRight,
        options(),
        &again,
    )
    .await;
    ready.expect("ready");

    assert_eq!(credited(&sessions, &id).await, Initiator::AgentEdited);
}

/// A preset that sets another mode or option is an edit too.
#[tokio::test]
async fn a_preset_that_changes_the_mode_is_an_edit() {
    let (left, right) = pair().await;
    let sessions = store();
    let first = open(&sessions, &left, &right, &by(Initiator::Agent)).await;
    let again = Opened {
        by: Initiator::Agent,
        continues: Some(first),
    };
    let (id, ready) = opened_as(
        &sessions,
        left.at("/L"),
        right.at("/R"),
        SyncMode::BothWays,
        options(),
        &again,
    )
    .await;
    ready.expect("ready");

    assert_eq!(credited(&sessions, &id).await, Initiator::AgentEdited);
}
