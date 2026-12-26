//! "Allow cloud AI" withdrawn while a chat runs.

use cmdr_agent::chat::cancel::{register_cancel, stops_seen};
use cmdr_agent::testing::turns::*;

/// Withdrawing "Allow cloud AI" ends a turn that's running: through the effects the app connects, the
/// real registry, and the real turn, which here waits on a tool that would never answer.
#[tokio::test]
async fn withdrawing_cloud_ai_ends_a_running_turn() {
    let _data = crate::test_support::isolate_secrets();
    let app = tauri::test::mock_app();
    tauri_specta::Builder::<tauri::test::MockRuntime>::new()
        .events(tauri_specta::collect_events![
            crate::ai::cloud_consent::CloudAiConsentChanged
        ])
        .mount_events(app.handle());
    crate::ai::effects::connect(crate::ai_effects::all());
    let conn = migrated_conn();
    let id = conversation(&conn);
    let llm = ProgrammableLlm::new(vec![Program::Tools {
        calls: vec![(ToolId::Search, json!({}))],
        usage: AgentUsage::default(),
    }]);
    let dispatcher = HeldDispatcher::forever();
    let registration = register_cancel(id, stops_seen());
    let token = registration.token();
    let (tx, _rx) = unbounded_channel();
    let turn_params = params(id, Some("go"));

    let turn = run_turn(&llm, &dispatcher, &conn, &[], &turn_params, &tx, &token);
    let withdrawal = async {
        dispatcher.reached.notified().await;
        let _no_store_here = crate::ai::cloud_consent::withdraw_for_test(app.handle()).await;
        token.is_cancelled()
    };
    let (result, stopped_when_answered) =
        tokio::time::timeout(Duration::from_secs(5), async { tokio::join!(turn, withdrawal) })
            .await
            .expect("the withdrawal must end the turn");

    assert!(
        stopped_when_answered,
        "the turn's Stop had tripped before the click was answered"
    );
    assert_eq!(result, TurnResult::Cancelled);
    assert_eq!(llm.calls_seen().len(), 1, "and no further call went out");
}
