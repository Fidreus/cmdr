//! Approving a server card: the claim, the checks again against what's saved now, one save, and
//! the group's end by what the save wrote.
//!
//! A fake [`ServerSaver`] answers from the saved-server fixture and records every save it was
//! asked for, so each refusal can prove it never reached a core.

use cmdr_fs::testing::test_volume_id;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::future::BoxFuture;
use rusqlite::Connection;

use super::*;
use crate::store::{ConversationEvent, StoredContent, create_conversation, list_messages};
use cmdr_fs::ignore_poison::IgnorePoison;
use cmdr_main_db::proposals::{
    GroupIntent, NewGroup, NewSweep, ServerEdit, create_group, create_sweep, get_group, recover_interrupted_groups,
    repropose_group,
};
use cmdr_main_db::types::{ProposalOutcomeKind, ProposalStatus};
use cmdr_main_db::{MIGRATIONS, run_migrations};
use cmdr_saved_servers::SshProxy;
use cmdr_saved_servers::server_fields::SavedServerOutcome;
use cmdr_suggested_ops::server::test_fixtures::{
    NFS_ID, S3_ACCOUNT, SFTP_ID, SMB_HOST, SMB_SHARE, from_ssh_box, new_sftp, renamed_sftp, saved, sftp_edit,
    sftp_saved, smb_saved,
};

fn migrated_conn() -> Connection {
    let conn = cmdr_fs::sqlite_util::open_in_memory().expect("in-memory db");
    conn.execute_batch("PRAGMA foreign_keys = ON;").expect("pragma");
    run_migrations(&conn, MIGRATIONS).expect("migrate");
    conn
}

/// A saver over the fixture that answers `answer` (or never, when it's `None`) and records
/// every save.
struct FakeSaver {
    saved: SavedServers,
    answer: Option<SaveResult>,
    saves: Arc<Mutex<Vec<ServerSave>>>,
    /// The SSH config at the click.
    ssh: Vec<SshHost>,
}

impl FakeSaver {
    fn answering(answer: SaveResult) -> Self {
        Self::over(saved(), Some(answer))
    }

    fn over(saved: SavedServers, answer: Option<SaveResult>) -> Self {
        Self {
            saved,
            answer,
            saves: Arc::default(),
            ssh: vec![ssh_box()],
        }
    }

    fn saves(&self) -> Vec<ServerSave> {
        self.saves.lock_ignore_poison().clone()
    }
}

impl ServerSaver for FakeSaver {
    fn saved(&self) -> SavedServers {
        self.saved.clone()
    }

    fn ssh_host(&self, alias: &str) -> Option<SshHost> {
        self.ssh.iter().find(|host| host.alias == alias).cloned()
    }

    fn save(&self, save: ServerSave) -> BoxFuture<'static, SaveResult> {
        self.saves.lock_ignore_poison().push(save);
        match self.answer.clone() {
            Some(answer) => Box::pin(async move { answer }),
            None => Box::pin(std::future::pending()),
        }
    }
}

/// What `testbox` stands for in the SSH config.
fn ssh_box() -> SshHost {
    SshHost {
        alias: "testbox".into(),
        host: "box.example.com".into(),
        port: 2222,
        username: "test_user_1".into(),
        key_file: Some("/keys/id_test".into()),
        proxy: None,
    }
}

/// Stage a server group in a sweep of a fresh thread; answers the group and the thread.
fn stage(conn: &Connection, draft: ServerDraft, edit: Option<ServerEdit>) -> (i64, i64) {
    let conversation_id = create_conversation(conn, "Servers", 50, None).expect("thread");
    let sweep = NewSweep {
        conversation_id: Some(conversation_id),
        ..NewSweep::default()
    };
    let set_id = create_sweep(conn, &sweep, 100).expect("sweep");
    let group = NewGroup {
        proposer: cmdr_operation_log::types::Initiator::Agent,
        intent: GroupIntent::SaveServer { draft, edit },
        source_volume_id: test_volume_id(""),
        display_name: "a server".into(),
        rationale: None,
        selector: None,
    };
    (create_group(conn, set_id, &group, 100).expect("group"), conversation_id)
}

fn status(conn: &Connection, group_id: i64) -> ProposalStatus {
    get_group(conn, group_id).expect("read").expect("exists").status
}

async fn approve(conn: &Connection, group_id: i64, saver: &FakeSaver) -> ServerApprovalOutcome {
    approve_server_within(conn, group_id, 0, saver, 200, None, Duration::from_millis(200))
        .await
        .expect("the store answers")
}

fn decisions(conn: &Connection, conversation_id: i64) -> Vec<ProposalOutcomeKind> {
    list_messages(conn, conversation_id, 100, 0)
        .expect("messages")
        .into_iter()
        .filter_map(|message| match message.content {
            StoredContent::Event(ConversationEvent::ProposalDecided { decision }) => Some(decision.outcome),
            _ => None,
        })
        .collect()
}

// ── A save, and what it ends as ──────────────────────────────────────────────

#[tokio::test]
async fn an_approved_add_saves_through_its_core_and_completes_with_its_line_and_metric() {
    let conn = migrated_conn();
    let (group_id, thread) = stage(&conn, new_sftp(), None);
    let saver = FakeSaver::answering(SaveResult::Saved);
    crate::test_support::take_counted();

    let outcome = approve(&conn, group_id, &saver).await;

    let id = cmdr_fs::volume::sftp_volume_id("render.lan", 22, "test_user_13");
    assert_eq!(
        outcome,
        ServerApprovalOutcome::Saved {
            volume_id: Some(test_volume_id(id.as_str()))
        }
    );
    assert_eq!(
        saver.saves(),
        [ServerSave::Add(ServerTarget::Sftp {
            display_name: "Render farm".into(),
            host: "render.lan".into(),
            port: 22,
            username: "test_user_13".into(),
            remote_root: "/".into(),
            start_folder: None,
            // The add form's defaults, ❌ never anything the draft could carry, except the SSH
            // agent: off, so the first connect offers no key to a host the agent picked.
            key_file: None,
            use_agent: false,
            auto_reconnect: true,
        })]
    );
    assert_eq!(status(&conn, group_id), ProposalStatus::Completed);
    assert_eq!(decisions(&conn, thread), [ProposalOutcomeKind::Saved { note: None }]);
    assert_eq!(
        crate::test_support::take_counted(),
        ["approved"],
        "counted once, on the save"
    );
}

#[tokio::test]
async fn a_refused_save_gives_the_card_back_pending_and_counts_nothing() {
    let conn = migrated_conn();
    let (group_id, thread) = stage(&conn, new_sftp(), None);
    let saver = FakeSaver::answering(SaveResult::Refused(SaveRefusal::Server(
        SavedServerOutcome::StartFolderOutsideRoot,
    )));
    crate::test_support::take_counted();

    let outcome = approve(&conn, group_id, &saver).await;

    assert_eq!(
        outcome,
        ServerApprovalOutcome::Refused(SaveRefusal::Server(SavedServerOutcome::StartFolderOutsideRoot))
    );
    assert_eq!(status(&conn, group_id), ProposalStatus::Pending, "nothing was written");
    assert!(decisions(&conn, thread).is_empty(), "no line: nothing was decided");
    assert!(crate::test_support::take_counted().is_empty());
}

/// ❗ **Anything that may have written never goes back to approvable**: a second click would
/// write twice. A save that went through is `completed`.
#[tokio::test]
async fn a_saved_card_is_never_approvable_again() {
    let conn = migrated_conn();
    let (group_id, _) = stage(&conn, new_sftp(), None);
    let saver = FakeSaver::answering(SaveResult::Saved);

    assert!(matches!(
        approve(&conn, group_id, &saver).await,
        ServerApprovalOutcome::Saved { .. }
    ));
    assert_eq!(
        approve(&conn, group_id, &saver).await,
        ServerApprovalOutcome::AlreadyAnswered
    );
    assert_eq!(saver.saves().len(), 1, "the second click reached no core");
}

/// ❗ The other half of the same rule: a save that never answered (or whose task died) may
/// have written, so it stays `approved`, the next launch calls it `interrupted`, and nothing
/// approves it again.
#[tokio::test]
async fn a_save_that_never_answers_stays_approved_and_the_next_launch_calls_it_interrupted() {
    let conn = migrated_conn();
    let (group_id, _) = stage(&conn, new_sftp(), None);
    let saver = FakeSaver::over(saved(), None);

    assert_eq!(approve(&conn, group_id, &saver).await, ServerApprovalOutcome::NoAnswer);
    assert_eq!(status(&conn, group_id), ProposalStatus::Approved, "it may have written");

    recover_interrupted_groups(&conn).expect("recovery");
    assert_eq!(status(&conn, group_id), ProposalStatus::Interrupted);
    assert_eq!(
        approve(&conn, group_id, &saver).await,
        ServerApprovalOutcome::AlreadyAnswered
    );
    assert_eq!(saver.saves().len(), 1);
}

#[tokio::test]
async fn a_card_amended_since_it_was_read_answers_list_changed_and_saves_nothing() {
    let conn = migrated_conn();
    let (group_id, _) = stage(&conn, new_sftp(), None);
    let amended = NewGroup {
        proposer: cmdr_operation_log::types::Initiator::Agent,
        intent: GroupIntent::SaveServer {
            draft: ServerDraft {
                host: Some("elsewhere.lan".into()),
                ..new_sftp()
            },
            edit: None,
        },
        source_volume_id: test_volume_id(""),
        display_name: "a server".into(),
        rationale: None,
        selector: None,
    };
    repropose_group(&conn, group_id, &amended, 150).expect("amend");
    let saver = FakeSaver::answering(SaveResult::Saved);

    assert_eq!(
        approve(&conn, group_id, &saver).await,
        ServerApprovalOutcome::ListChanged
    );
    assert!(saver.saves().is_empty());
    assert_eq!(status(&conn, group_id), ProposalStatus::Pending);
}

// ── The checks again, against what's saved now ───────────────────────────────

/// A server saved between the proposal and the click (by the user, or another approved card)
/// makes the add one of a saved server, and the check refuses it before any core runs.
#[tokio::test]
async fn an_add_saved_since_it_was_proposed_refuses_already_saved_without_saving() {
    let conn = migrated_conn();
    let (group_id, _) = stage(
        &conn,
        ServerDraft {
            display_name: None,
            ..sftp_saved()
        },
        None,
    );
    let saver = FakeSaver::answering(SaveResult::Saved);

    assert_eq!(
        approve(&conn, group_id, &saver).await,
        ServerApprovalOutcome::AlreadySaved {
            server_id: (cmdr_fs::volume::sftp_volume_id("build.lan", 22, "test_user_13")).to_string()
        }
    );
    assert!(saver.saves().is_empty());
    assert_eq!(status(&conn, group_id), ProposalStatus::Pending, "given back");
}

#[tokio::test]
async fn an_smb_add_of_a_host_saved_since_refuses_already_saved() {
    let conn = migrated_conn();
    let draft = ServerDraft {
        host: Some("TESTNAS.local".into()),
        port: Some(445),
        ..ServerDraft::new(DraftProtocol::Smb)
    };
    let (group_id, _) = stage(&conn, draft, None);
    let saver = FakeSaver::answering(SaveResult::Saved);

    assert_eq!(
        approve(&conn, group_id, &saver).await,
        ServerApprovalOutcome::AlreadySaved {
            server_id: SMB_SHARE.into()
        }
    );
    assert!(saver.saves().is_empty());
}

#[tokio::test]
async fn a_name_another_server_took_since_refuses_name_taken_without_saving() {
    let conn = migrated_conn();
    let (group_id, _) = stage(
        &conn,
        ServerDraft {
            display_name: Some("TESTNAS".into()),
            ..new_sftp()
        },
        None,
    );
    let saver = FakeSaver::answering(SaveResult::Saved);

    assert_eq!(
        approve(&conn, group_id, &saver).await,
        ServerApprovalOutcome::NameTaken { name: "Testnas".into() }
    );
    assert!(saver.saves().is_empty());
    assert_eq!(status(&conn, group_id), ProposalStatus::Pending);
}

#[tokio::test]
async fn an_edit_renaming_onto_a_taken_name_refuses_but_keeping_its_own_name_saves() {
    let conn = migrated_conn();
    let taken = ServerDraft {
        display_name: Some("photos".into()),
        ..sftp_saved()
    };
    let (group_id, _) = stage(&conn, taken, Some(sftp_edit(sftp_saved())));
    let saver = FakeSaver::answering(SaveResult::Saved);
    assert_eq!(
        approve(&conn, group_id, &saver).await,
        ServerApprovalOutcome::NameTaken { name: "Photos".into() }
    );

    let (group_id, _) = stage(
        &conn,
        ServerDraft {
            remote_root: Some("/srv/builds".into()),
            ..sftp_saved()
        },
        Some(sftp_edit(sftp_saved())),
    );
    assert!(matches!(
        approve(&conn, group_id, &saver).await,
        ServerApprovalOutcome::Saved { .. }
    ));
}

/// ❗ **The card's diff is checked against the saved entry at the click**, the address
/// included, so the save never overwrites a change the card didn't show.
#[tokio::test]
async fn an_edit_whose_server_changed_since_answers_server_changed_without_saving() {
    for (what, now) in [
        (
            "an editable field",
            ServerDraft {
                remote_root: Some("/data".into()),
                ..sftp_saved()
            },
        ),
        (
            "the address",
            ServerDraft {
                host: Some("10.0.0.66".into()),
                ..sftp_saved()
            },
        ),
        (
            "the port",
            ServerDraft {
                port: Some(2222),
                ..sftp_saved()
            },
        ),
    ] {
        let conn = migrated_conn();
        let (group_id, _) = stage(&conn, renamed_sftp(), Some(sftp_edit(sftp_saved())));
        let mut fixture = saved();
        for place in fixture.rows.iter_mut().flat_map(|row| row.places.iter_mut()) {
            if place.volume_id.as_str() == SFTP_ID {
                place.draft = now.clone();
            }
        }
        let saver = FakeSaver::over(fixture, Some(SaveResult::Saved));

        assert_eq!(
            approve(&conn, group_id, &saver).await,
            ServerApprovalOutcome::ServerChanged,
            "{what}"
        );
        assert!(saver.saves().is_empty(), "{what}");
        assert_eq!(status(&conn, group_id), ProposalStatus::Pending, "{what}");
    }
}

/// A host's share count is the card's description, ❌ not the host: a share saved since
/// doesn't make the edit stale, and the card reads the count live anyway.
#[tokio::test]
async fn an_smb_edit_ignores_a_changed_share_count_and_saves_the_host_in_place() {
    let conn = migrated_conn();
    let draft = ServerDraft {
        display_name: Some("NAS".into()),
        username: Some("test_user_7".into()),
        ..smb_saved()
    };
    let previous = ServerDraft {
        shares_affected: Some(1),
        ..smb_saved()
    };
    let (group_id, _) = stage(
        &conn,
        draft,
        Some(ServerEdit {
            editing: VolumeId::from_wire(SMB_SHARE),
            previous,
        }),
    );
    let saver = FakeSaver::answering(SaveResult::Saved);

    assert_eq!(
        approve(&conn, group_id, &saver).await,
        ServerApprovalOutcome::Saved {
            volume_id: Some(test_volume_id(SMB_SHARE))
        }
    );
    assert_eq!(
        saver.saves(),
        [ServerSave::SmbHostEdit {
            host_id: SMB_HOST.into(),
            name: "NAS".into(),
            username: Some("test_user_7".into()),
        }]
    );
}

#[tokio::test]
async fn an_edit_saves_only_its_editable_fields_by_the_place_id() {
    let conn = migrated_conn();
    let nfs_previous = saved().place(&test_volume_id(NFS_ID)).expect("fixture").1.draft.clone();
    let draft = ServerDraft {
        uid: Some(501),
        start_folder: Some("/photos".into()),
        ..nfs_previous.clone()
    };
    let (group_id, _) = stage(
        &conn,
        draft,
        Some(ServerEdit {
            editing: VolumeId::from_wire(NFS_ID),
            previous: nfs_previous,
        }),
    );
    let saver = FakeSaver::answering(SaveResult::Saved);

    approve(&conn, group_id, &saver).await;

    assert_eq!(
        saver.saves(),
        [ServerSave::Edit {
            id: VolumeId::from_wire(NFS_ID),
            edit: PlaceEdit {
                display_name: None,
                remote_root: None,
                start_folder: Some("/photos".into()),
                uid: Some(501),
                gid: Some(1000),
            },
        }]
    );
}

#[tokio::test]
async fn an_edit_of_a_place_forgotten_since_answers_unreachable_without_saving() {
    let conn = migrated_conn();
    let (group_id, _) = stage(&conn, renamed_sftp(), Some(sftp_edit(sftp_saved())));
    let mut fixture = saved();
    for row in &mut fixture.rows {
        row.places.retain(|place| place.volume_id.as_str() != SFTP_ID);
    }
    let saver = FakeSaver::over(fixture, Some(SaveResult::Saved));

    assert_eq!(
        approve(&conn, group_id, &saver).await,
        ServerApprovalOutcome::Refused(SaveRefusal::Server(SavedServerOutcome::Unreachable))
    );
    assert!(saver.saves().is_empty());
    assert_eq!(status(&conn, group_id), ProposalStatus::Pending);
}

#[tokio::test]
async fn an_smb_add_saves_contact_free_through_its_address_with_the_share() {
    let conn = migrated_conn();
    let draft = ServerDraft {
        display_name: Some("Attic".into()),
        host: Some("attic.lan".into()),
        port: Some(4450),
        username: Some("test_user_1".into()),
        share: Some("Backups".into()),
        ..ServerDraft::new(DraftProtocol::Smb)
    };
    let (group_id, _) = stage(&conn, draft, None);
    let saver = FakeSaver::answering(SaveResult::Saved);

    approve(&conn, group_id, &saver).await;

    assert_eq!(
        saver.saves(),
        [ServerSave::SmbAdd {
            address: "smb://attic.lan:4450/Backups".into(),
            name: "Attic".into(),
            username: Some("test_user_1".into()),
        }]
    );
}

#[tokio::test]
async fn an_s3_bucket_add_saves_under_its_saved_account() {
    let conn = migrated_conn();
    let draft = ServerDraft {
        account_id: Some(S3_ACCOUNT.into()),
        bucket: Some("receipts".into()),
        ..ServerDraft::new(DraftProtocol::S3)
    };
    let (group_id, _) = stage(&conn, draft, None);
    let saver = FakeSaver::answering(SaveResult::Saved);

    let ServerApprovalOutcome::Saved { volume_id, .. } = approve(&conn, group_id, &saver).await else {
        panic!("saved");
    };

    let saves = saver.saves();
    let [
        ServerSave::Add(ServerTarget::S3 {
            access_key_id, bucket, ..
        }),
    ] = saves.as_slice()
    else {
        panic!("one S3 add");
    };
    assert_eq!(access_key_id, "AKIAEXAMPLE");
    assert_eq!(bucket.as_deref(), Some("receipts"));
    assert!(volume_id.is_some());
}

// ── By a name in the SSH config ──────────────────────────────────────────────

#[tokio::test]
async fn an_add_by_ssh_name_saves_its_key_file_with_the_agent_off() {
    let conn = migrated_conn();
    let (group_id, _) = stage(&conn, from_ssh_box(), None);
    let saver = FakeSaver::answering(SaveResult::Saved);

    assert!(matches!(
        approve(&conn, group_id, &saver).await,
        ServerApprovalOutcome::Saved { .. }
    ));
    assert_eq!(
        saver.saves(),
        [ServerSave::Add(ServerTarget::Sftp {
            display_name: String::new(),
            host: "box.example.com".into(),
            port: 2222,
            username: "test_user_1".into(),
            remote_root: "/".into(),
            start_folder: None,
            key_file: Some("/keys/id_test".into()),
            use_agent: false,
            auto_reconnect: true,
        })]
    );
}

/// ❗ **The name is resolved again at the click**: whatever about it moved, nothing is saved.
#[tokio::test]
async fn an_ssh_name_that_changed_since_refuses_and_saves_nothing() {
    let now = |change: fn(&mut SshHost)| {
        let mut host = ssh_box();
        change(&mut host);
        vec![host]
    };
    for (what, ssh) in [
        ("the address", now(|host| host.host = "10.0.0.66".into())),
        ("the port", now(|host| host.port = 22)),
        ("the account", now(|host| host.username = "test_user_2".into())),
        ("the key", now(|host| host.key_file = Some("/keys/id_other".into()))),
        ("no key", now(|host| host.key_file = None)),
        ("a proxy", now(|host| host.proxy = Some(SshProxy::Command))),
        ("gone", Vec::new()),
    ] {
        let conn = migrated_conn();
        let (group_id, thread) = stage(&conn, from_ssh_box(), None);
        let saver = FakeSaver {
            ssh,
            ..FakeSaver::answering(SaveResult::Saved)
        };

        assert_eq!(
            approve(&conn, group_id, &saver).await,
            ServerApprovalOutcome::SshConfigChanged {
                alias: "testbox".into()
            },
            "{what}"
        );
        assert!(saver.saves().is_empty(), "{what}");
        assert_eq!(status(&conn, group_id), ProposalStatus::Pending, "{what}: given back");
        assert!(decisions(&conn, thread).is_empty(), "{what}");
    }
}

// ── Which core answers wrote nothing ─────────────────────────────────────────

/// ❗ Every refusal a core answers is one it makes before writing anything, checked per
/// variant against the core. A variant wrongly called pre-write would let a second click
/// write twice, so each is pinned here, and the classification has no `_` arm.
#[test]
fn every_core_refusal_classifies_as_written_nothing_and_only_saved_as_saved() {
    assert_eq!(SaveResult::of_outcome(SavedServerOutcome::Saved), SaveResult::Saved);
    for refusal in [
        SavedServerOutcome::StartFolderOutsideRoot,
        SavedServerOutcome::RootNotFound,
        SavedServerOutcome::StartFolderNotFound,
        SavedServerOutcome::Unreachable,
        SavedServerOutcome::AddressTaken { name: "NAS".into() },
        SavedServerOutcome::SecretNotMoved,
        SavedServerOutcome::OperationRunning,
        SavedServerOutcome::ShareMounted { name: "media".into() },
        SavedServerOutcome::AccountChanged,
    ] {
        assert_eq!(
            SaveResult::of_outcome(refusal.clone()),
            SaveResult::Refused(SaveRefusal::Server(refusal))
        );
    }
    for error in [
        AddServerError::InvalidAddress { message: "bad".into() },
        AddServerError::Unreachable {
            message: "silent".into(),
            hint: None,
        },
    ] {
        assert_eq!(
            SaveResult::of_smb_add(Err(error.clone())),
            SaveResult::Refused(SaveRefusal::AddServer(error))
        );
    }
}
