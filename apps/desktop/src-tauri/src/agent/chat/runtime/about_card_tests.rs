//! A thread that opens with a "Tell me about this" card: what its first message sends, stores,
//! and indexes, and what a first turn that stored nothing leaves for the next send.

use super::test_support::*;
use super::unsent_cards::UnsentCards;
use super::*;
use crate::agent::llm::types::about_card::test_support::handed_file;

fn answer() -> Program {
    Program::Answer {
        chunks: vec!["It lists the clips.".to_string()],
        usage: AgentUsage::default(),
    }
}

/// One send the way [`ChatRuntime::send_message`] runs it, without an app.
async fn send(conn: &Connection, cards: &UnsentCards, id: i64, text: &str, program: Program) -> Vec<Vec<AgentMessage>> {
    let llm = ProgrammableLlm::new(vec![program]);
    let (tx, _rx) = unbounded_channel();
    let about = cards.for_turn(conn, id);
    let mut turn = params(id, Some(text));
    if let Some(card) = &about {
        turn.user = Some(UserTurn::TextAbout { text, card });
    }
    run_turn(&llm, &OkDispatcher, conn, &[], &turn, &tx, &CancellationToken::new()).await;
    cards.settle(conn, id);
    llm.calls_seen()
}

fn cards_in(messages: &[AgentMessage]) -> usize {
    let parts = messages.iter().flat_map(|message| &message.parts);
    parts.filter(|part| matches!(part, AgentPart::AboutCard(_))).count()
}

/// The card leads the first message, before the envelope and the words, and replays as sent.
#[tokio::test]
async fn the_card_opens_the_first_message_and_replays_unchanged() {
    let conn = migrated_conn();
    let id = conversation(&conn);
    let cards = UnsentCards::default();
    cards.hold(id, handed_file("AVF_INFO"));

    let first = send(&conn, &cards, id, "What is it for?", answer()).await;
    assert!(
        matches!(
            first[0][0].parts.as_slice(),
            [AgentPart::AboutCard(_), AgentPart::Envelope(_), AgentPart::Text(_)]
        ),
        "{:?}",
        first[0]
    );
    let second = send(&conn, &cards, id, "Can I delete it?", answer()).await;
    assert_eq!(second[0][0], first[0][0], "the prompt cache holds from the first byte");
    assert_eq!(cards_in(&second[0]), 1, "a later message carries no second copy");
}

/// ❗ A first turn that stored nothing keeps the card for the next send into its thread: ❌ never
/// a silent send without it.
#[tokio::test]
async fn a_first_turn_that_stored_nothing_leaves_the_card_for_the_retry() {
    let conn = migrated_conn();
    let id = conversation(&conn);
    let cards = UnsentCards::default();
    cards.hold(id, handed_file("AVF_INFO"));

    let refused = Program::FailsToOpen(AgentLlmError::Unavailable);
    send(&conn, &cards, id, "What is it for?", refused).await;
    let retried = send(&conn, &cards, id, "What is it for?", answer()).await;
    assert_eq!(cards_in(&retried[0]), 1);
    assert!(cards.for_turn(&conn, id).is_none(), "stored now, so it's let go");
}

#[test]
fn waiting_cards_stay_bounded() {
    let conn = migrated_conn();
    let cards = UnsentCards::default();
    for id in 0..20 {
        cards.hold(id, handed_file("AVF_INFO"));
    }
    assert!(cards.for_turn(&conn, 0).is_none());
    assert!(cards.for_turn(&conn, 19).is_some());
}

/// Searching for the item or for what the take said finds the thread.
#[tokio::test]
async fn the_items_path_and_the_take_are_searchable() {
    let conn = migrated_conn();
    let id = conversation(&conn);
    let cards = UnsentCards::default();
    cards.hold(id, handed_file("AVF_INFO"));
    send(&conn, &cards, id, "What is it for?", answer()).await;
    for wanted in ["AVF_INFO", "Sony", "for"] {
        let hits = store::search_conversations(&conn, wanted, 10, 0).expect("search");
        assert_eq!(hits.len(), 1, "{wanted}");
    }
}

#[test]
fn a_continued_threads_title_is_the_item_then_the_question() {
    let card = handed_file("AVF_INFO");
    assert_eq!(
        thread_title(Some(&card), "\n What is it for?\nAsking for a friend"),
        "AVF_INFO: What is it for?"
    );
    assert_eq!(thread_title(None, "What is it for?"), "What is it for?");
    let long = thread_title(Some(&card), &"long ".repeat(40));
    assert!(long.starts_with("AVF_INFO: long") && long.ends_with('…'));
    assert!(long.chars().count() <= 61, "cut like any other title: {long}");
}
