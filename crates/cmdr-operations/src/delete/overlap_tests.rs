//! A volume delete with several files on their way at once. ❗ Whatever stops it, nothing goes that a
//! delete of one file at a time would have left alone, beyond what was on its way already, and each
//! file that did go is counted and in the history.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use cmdr_fs::ignore_poison::IgnorePoison;
use cmdr_fs::testing::wait_until_async;
use cmdr_fs::volume::{InMemoryVolume, VolumeError};

use super::overlap_test_support::{Comes, Rig, Server, WAIT, names};
use crate::types::WriteOperationError;

const FILES: [&str; 8] = [
    "/docs/0.txt",
    "/docs/1.txt",
    "/docs/2.txt",
    "/docs/3.txt",
    "/docs/4.txt",
    "/docs/5.txt",
    "/docs/6.txt",
    "/docs/7.txt",
];

fn refused(path: &str) -> VolumeError {
    VolumeError::PermissionDenied {
        path: path.to_owned(),
        raw_os_error: None,
    }
}

fn in_use(path: &str) -> VolumeError {
    VolumeError::FileInUse(path.to_owned())
}

/// `n` go at once and never more, and the folder waits for the last of them.
#[tokio::test]
async fn as_many_go_at_once_as_the_server_takes() {
    let rig = Rig::on(Server::with(&FILES, 4).await.holding());
    let delete = rig.start(&["/docs"]);
    rig.server.has_sent(4).await;
    rig.server.let_all_go();
    let run = delete.await.expect("ran");

    assert!(run.result.is_ok(), "{:?}", run.result);
    assert_eq!(rig.server.most_at_once.load(Ordering::SeqCst), 4);
    let sent = rig.server.sent();
    assert_eq!(sent.len(), FILES.len() + 1, "each once: {sent:?}");
    assert_eq!(
        sent.last().map(String::as_str),
        Some("/docs"),
        "folders after all files"
    );
    assert_eq!(run.history, names(&FILES));
    assert_eq!(run.counted, FILES.len());
}

/// The others carry on around the slow one, each as soon as any has answered.
#[tokio::test]
async fn a_slow_answer_holds_up_only_its_own_file() {
    let rig = Rig::on(Server::with(&FILES, 3).await.holding());
    let delete = rig.start(&["/docs"]);
    for file in &FILES[1..] {
        rig.server.let_go(file);
    }
    rig.server.has_sent(FILES.len()).await;
    wait_until_async(WAIT, "the others to go", || {
        rig.state.endings.removed() == FILES.len() - 1
    })
    .await;
    assert_eq!(rig.server.left_of(&FILES).await, [FILES[0]], "only the slow one is out");
    assert!(
        !rig.server.sent().contains(&"/docs".to_owned()),
        "the folder waits for it"
    );
    rig.server.let_all_go();
    let run = delete.await.expect("ran");

    assert!(run.result.is_ok(), "{:?}", run.result);
    assert_eq!(run.history, names(&FILES));
}

/// The round trips really overlap: eight files, four at once, take two of them, and the folder one
/// more. On tokio's own clock, so it's exact.
#[tokio::test(start_paused = true)]
async fn the_round_trips_overlap() {
    let round_trip = Duration::from_millis(30);
    let rig = Rig::on(Server::with(&FILES, 4).await.far_away(round_trip));
    let started = tokio::time::Instant::now();
    let run = rig.delete(&["/docs"]).await;

    assert!(run.result.is_ok(), "{:?}", run.result);
    assert_eq!(started.elapsed(), round_trip * 3);
}

/// ❗ With a limit of one, it's the delete it always was: one request at a time in the walk's order,
/// with nothing asked in between, and each source said to be done right after its own.
#[tokio::test]
async fn one_at_a_time_goes_in_the_walks_order_and_asks_nothing() {
    let rig = Rig::on(Server::with(&FILES, 1).await);
    let sources = [FILES[3], FILES[0], FILES[5]];
    let rig_at_first = Arc::clone(&rig.server);
    rig.server.at_delete(0, move || rig_at_first.forget_questions());
    let run = rig.delete(&sources).await;

    assert!(run.result.is_ok(), "{:?}", run.result);
    assert_eq!(rig.server.most_at_once.load(Ordering::SeqCst), 1);
    assert_eq!(rig.server.sent(), sources);
    assert_eq!(rig.server.asked(), Vec::<String>::new());
    let done: Vec<String> = run
        .sink
        .source_items_done
        .lock_ignore_poison()
        .iter()
        .map(|event| event.source_path.clone())
        .collect();
    assert_eq!(done, sources);
}

/// Each source is done once, after its last entry, however the answers come in.
#[tokio::test]
async fn each_source_is_done_once_after_its_last_file() {
    let files = ["/a/1", "/a/2", "/b/3", "/b/4", "/c"];
    let rig = Rig::on(Server::with(&files, 4).await.holding());
    let delete = rig.start(&["/a", "/b", "/c"]);
    for file in ["/b/4", "/c", "/a/2", "/b/3"] {
        rig.server.let_go(file);
    }
    wait_until_async(WAIT, "all but one to go", || rig.state.endings.removed() == 4).await;
    rig.server.let_all_go();
    let run = delete.await.expect("ran");

    assert!(run.result.is_ok(), "{:?}", run.result);
    let mut done: Vec<(String, bool)> = run
        .sink
        .source_items_done
        .lock_ignore_poison()
        .iter()
        .map(|event| (event.source_path.clone(), event.source_removed))
        .collect();
    done.sort();
    assert_eq!(done, ["/a", "/b", "/c"].map(|source| (source.to_owned(), true)));
}

/// A Cancel sends nothing more. What was on its way finishes, and is counted and in the history.
#[tokio::test]
async fn a_cancel_sends_nothing_more_and_counts_what_was_on_its_way() {
    let rig = Rig::on(Server::with(&FILES, 4).await.holding());
    let delete = rig.start(&["/docs"]);
    rig.server.has_sent(4).await;
    rig.cancel();
    rig.server.let_all_go();
    let run = delete.await.expect("ran");

    assert!(run.was_cancelled(), "{:?}", run.result);
    assert_eq!(rig.server.sent(), FILES[..4]);
    assert_eq!(run.history, names(&FILES[..4]));
    assert_eq!(run.counted, 4);
    let cancelled = run.sink.cancelled.lock_ignore_poison();
    assert_eq!(cancelled[0].files_processed, 4, "the person hears of all four");
}

/// A Pause sends nothing more. What was on its way finishes while it's paused, and a Resume carries
/// on, asking about the folder first.
#[tokio::test]
async fn a_pause_sends_nothing_more_until_the_resume() {
    let rig = Rig::on(Server::with(&FILES, 4).await.holding());
    let delete = rig.start(&["/docs"]);
    rig.server.has_sent(4).await;
    rig.pause();
    rig.server.let_all_go();
    wait_until_async(WAIT, "the four to be counted", || rig.state.endings.removed() == 4).await;
    // Each of the next four stands at the boundary by the time all four are counted.
    assert_eq!(rig.server.sent().len(), 4);
    rig.server.forget_questions();
    rig.resume();
    let run = delete.await.expect("ran");

    assert!(run.result.is_ok(), "{:?}", run.result);
    assert_eq!(rig.server.asked(), ["/docs"], "once for all of them");
    assert_eq!(run.history, names(&FILES));
}

/// The Cancel comes once a file has its go-ahead from the boundary, while the folder on its way is
/// asked about: it still doesn't go.
#[tokio::test]
async fn a_cancel_while_a_new_file_is_asked_about_keeps_it() {
    let rig = Rig::on(Server::with(&FILES, 4).await.holding());
    let delete = rig.start(&["/docs"]);
    rig.server.has_sent(4).await;
    rig.pause();
    rig.server.let_all_go();
    wait_until_async(WAIT, "the four to be counted", || rig.state.endings.removed() == 4).await;
    let person = Arc::clone(&rig);
    rig.server.when_asked_about("/docs", move || person.cancel());
    rig.resume();
    let run = delete.await.expect("ran");

    assert!(run.was_cancelled(), "{:?}", run.result);
    assert_eq!(rig.server.sent(), FILES[..4]);
    assert_eq!(run.history, names(&FILES[..4]));
}

/// A refusal stops new deletes. The ones on their way still count, and the message names the first
/// refused file in the walk's order, whichever the server got to first.
#[tokio::test]
async fn a_refusal_ends_it_and_the_first_in_order_is_named() {
    let server = Server::with(&FILES, 4)
        .await
        .holding()
        .comes(FILES[1], Comes::To(refused(FILES[1])))
        .comes(FILES[3], Comes::To(refused(FILES[3])));
    let rig = Rig::on(server);
    let delete = rig.start(&["/docs"]);
    rig.server.has_sent(4).await;
    rig.server.let_go(FILES[3]);
    // It has to have met the refusal by the time the others answer.
    rig.server.let_go(FILES[0]);
    wait_until_async(WAIT, "a neighbor to go", || rig.state.endings.removed() == 1).await;
    rig.server.let_all_go();
    let run = delete.await.expect("ran");

    assert!(
        matches!(&run.result, Err(WriteOperationError::PermissionDenied { path, .. }) if path == FILES[1]),
        "{:?}",
        run.result
    );
    assert_eq!(rig.server.sent(), FILES[..4], "nothing went after the refusal");
    assert_eq!(run.history, names(&[FILES[0], FILES[2]]));
    assert_eq!(run.counted, 2);
}

/// The person stopped it, so that's what it says, whatever a file on its way came to.
#[tokio::test]
async fn a_cancel_wins_over_a_refusal_that_comes_in_after_it() {
    let server = Server::with(&FILES, 4)
        .await
        .holding()
        .comes(FILES[1], Comes::To(refused(FILES[1])));
    let rig = Rig::on(server);
    let delete = rig.start(&["/docs"]);
    rig.server.has_sent(4).await;
    rig.cancel();
    // The next file meets the Cancel once this one has made room for it.
    rig.server.let_go(FILES[0]);
    wait_until_async(WAIT, "the first to go", || rig.state.endings.removed() == 1).await;
    rig.server.let_all_go();
    let run = delete.await.expect("ran");

    assert!(run.was_cancelled(), "{:?}", run.result);
    assert_eq!(run.history, names(&[FILES[0], FILES[2], FILES[3]]));
}

/// A server that locks as it deletes calls the others in use. Each gets one more turn, by itself.
#[tokio::test]
async fn a_server_busy_with_a_neighbor_is_asked_again_with_nothing_beside_it() {
    let rig = Rig::on(Server::with(&FILES, 4).await.one_at_a_time());
    let run = rig.delete(&["/docs"]).await;

    assert!(run.result.is_ok(), "{:?}", run.result);
    assert_eq!(run.history, names(&FILES));
    assert_eq!(run.counted, FILES.len());
}

/// One that somebody really has open is named after its turn alone, and that's its last.
#[tokio::test]
async fn a_file_in_use_gets_one_more_turn_and_no_third() {
    let mut server = Server::with(&FILES, 4).await;
    for _ in 0..5 {
        server = server.comes(FILES[1], Comes::To(in_use(FILES[1])));
    }
    let rig = Rig::on(server);
    let run = rig.delete(&["/docs"]).await;

    assert!(
        matches!(&run.result, Err(WriteOperationError::FileInUse { path }) if path == FILES[1]),
        "{:?}",
        run.result
    );
    let turns = rig.server.sent().iter().filter(|sent| *sent == FILES[1]).count();
    assert_eq!(turns, 2);
    let gone: Vec<&str> = FILES.into_iter().filter(|file| *file != FILES[1]).collect();
    let left = rig.server.left_of(&gone).await;
    let went: Vec<&str> = gone
        .into_iter()
        .filter(|file| !left.contains(&(*file).to_owned()))
        .collect();
    assert_eq!(run.history, names(&went));
}

/// By that second turn somebody may have saved the file, which is what had it in use. The person hears
/// that, ❌ not of a connection that never dropped.
#[tokio::test]
async fn a_file_saved_while_it_was_in_use_stays() {
    let server = Server::with(&FILES, 4)
        .await
        .holding()
        .comes(FILES[1], Comes::To(in_use(FILES[1])));
    let rig = Rig::on(server);
    let delete = rig.start(&["/docs"]);
    rig.server.has_sent(4).await;
    rig.server.let_go(FILES[1]);
    rig.server.let_go(FILES[2]);
    wait_until_async(WAIT, "a neighbor to go", || rig.state.endings.removed() == 1).await;
    rig.server.take_away(FILES[1]).await;
    rig.server.put(FILES[1], b"a longer one").await;
    rig.server.let_all_go();
    let run = delete.await.expect("ran");

    assert!(
        matches!(&run.result, Err(WriteOperationError::FileInUse { path }) if path == FILES[1]),
        "{:?}",
        run.result
    );
    assert!(rig.server.holds(FILES[1]).await, "the new version stays");
}

/// ❗ And a save of the same length is a new version just the same.
#[tokio::test]
async fn a_file_saved_at_the_same_length_while_it_was_in_use_stays() {
    let server = Server::with(&FILES, 4)
        .await
        .holding()
        .comes(FILES[1], Comes::To(in_use(FILES[1])));
    let rig = Rig::on(server);
    let delete = rig.start(&["/docs"]);
    rig.server.has_sent(4).await;
    rig.server.let_go(FILES[1]);
    rig.server.let_go(FILES[2]);
    wait_until_async(WAIT, "a neighbor to go", || rig.state.endings.removed() == 1).await;
    rig.server.save_over(FILES[1], b"five");
    rig.server.let_all_go();
    let run = delete.await.expect("ran");

    assert!(
        matches!(&run.result, Err(WriteOperationError::FileInUse { path }) if path == FILES[1]),
        "{:?}",
        run.result
    );
    assert!(rig.server.holds(FILES[1]).await, "the new version stays");
}

/// Any other refusal is about the file itself, so asking once more would only ask twice.
#[tokio::test]
async fn a_file_we_may_not_delete_gets_no_second_turn() {
    let server = Server::with(&FILES, 4)
        .await
        .comes(FILES[1], Comes::To(refused(FILES[1])));
    let rig = Rig::on(server);
    let run = rig.delete(&["/docs"]).await;

    assert!(matches!(&run.result, Err(WriteOperationError::PermissionDenied { path, .. }) if path == FILES[1]));
    let turns = rig.server.sent().iter().filter(|sent| *sent == FILES[1]).count();
    assert_eq!(turns, 1);
}

/// One somebody else took first is done, and it isn't this delete's to claim.
#[tokio::test]
async fn a_file_that_is_gone_already_counts_and_stays_out_of_the_history() {
    let rig = Rig::on(Server::with(&FILES, 4).await.holding());
    let delete = rig.start(&["/docs"]);
    rig.server.has_sent(4).await;
    rig.server.take_away(FILES[2]).await;
    rig.server.let_all_go();
    let run = delete.await.expect("ran");

    assert!(run.result.is_ok(), "{:?}", run.result);
    assert_eq!(run.counted, FILES.len());
    let ours: Vec<&str> = FILES.into_iter().filter(|file| *file != FILES[2]).collect();
    assert_eq!(run.history, names(&ours));
}

/// The connection drops with four on their way, two of which the server had done. All four are
/// settled once it's back, before anything new goes, and one of them does the dialing for all.
#[tokio::test]
async fn a_drop_settles_everything_that_was_on_its_way_before_anything_new_goes() {
    let rig = Rig::on(Server::with(&FILES, 4).await.holding());
    let delete = rig.start(&["/docs"]);
    rig.server.has_sent(4).await;
    rig.server.take_away(FILES[0]).await;
    rig.server.take_away(FILES[3]).await;
    rig.server.forget_questions();
    rig.server.drop_connection();
    rig.waits_for_the_server().await;
    rig.server.let_all_go();
    rig.server.come_back();
    let run = delete.await.expect("ran");

    assert!(run.result.is_ok(), "{:?}", run.result);
    assert_eq!(rig.server.dials.load(Ordering::SeqCst), 1, "one asks for all four");
    let mut again = rig.server.sent()[4..6].to_vec();
    again.sort();
    assert_eq!(again, [FILES[1], FILES[2]], "the two it hadn't done go first");
    assert_eq!(rig.server.asked()[0], "/docs", "the folder before anything in it");
    assert_eq!(run.history, names(&FILES), "the two it had done included");
    assert_eq!(run.counted, FILES.len());
}

/// ❗ A folder on the way is a link by the time the server is back. Every file on its way asks, so
/// none of them goes to what the link leads to.
#[tokio::test]
async fn a_folder_that_became_a_link_during_the_drop_keeps_what_it_leads_to() {
    let mine = [
        "/docs/sub/0",
        "/docs/sub/1",
        "/docs/sub/2",
        "/docs/sub/3",
        "/docs/sub/4",
    ];
    let theirs = ["/other/0", "/other/1", "/other/2", "/other/3", "/other/4"];
    let all: Vec<&str> = mine.into_iter().chain(theirs).collect();
    let rig = Rig::on(Server::with(&all, 4).await.holding());
    let delete = rig.start(&["/docs"]);
    rig.server.has_sent(4).await;
    rig.server.drop_connection();
    rig.waits_for_the_server().await;
    rig.server.swap_for_a_link("/docs/sub", "/other").await;
    rig.server.let_all_go();
    rig.server.come_back();
    let run = delete.await.expect("ran");

    assert!(
        matches!(&run.result, Err(WriteOperationError::ChangedWhileDisconnected { path, .. }) if path == "/docs/sub"),
        "{:?}",
        run.result
    );
    assert_eq!(rig.server.left_of(&theirs).await, theirs);
    assert_eq!(rig.server.sent().len(), 4, "nothing went again");
    assert_eq!(run.history, Vec::<String>::new());
}

/// ❗ And when the link leads to a folder without those names, "nothing there" says nothing about the
/// files: they're still in the folder that moved, so the history can't claim any of them.
#[tokio::test]
async fn files_whose_folder_became_a_link_to_another_one_are_not_claimed() {
    let mine = ["/docs/sub/0", "/docs/sub/1", "/docs/sub/2", "/docs/sub/3"];
    let all: Vec<&str> = mine.into_iter().chain(["/other/unrelated"]).collect();
    let rig = Rig::on(Server::with(&all, 4).await.holding());
    let delete = rig.start(&["/docs"]);
    rig.server.has_sent(4).await;
    rig.server.drop_connection();
    rig.waits_for_the_server().await;
    rig.server.swap_for_a_link("/docs/sub", "/other").await;
    rig.server.let_all_go();
    rig.server.come_back();
    let run = delete.await.expect("ran");

    assert!(
        matches!(&run.result, Err(WriteOperationError::ChangedWhileDisconnected { path, .. }) if path == "/docs/sub"),
        "{:?}",
        run.result
    );
    assert_eq!((run.history, run.counted), (Vec::new(), 0));
}

/// Somebody saves another file under one of the names while the server is out of reach.
#[tokio::test]
async fn a_file_put_there_during_the_drop_stays_and_is_named() {
    let rig = Rig::on(Server::with(&FILES, 4).await.holding());
    let delete = rig.start(&["/docs"]);
    rig.server.has_sent(4).await;
    for file in &FILES[..4] {
        rig.server.take_away(file).await;
    }
    rig.server.drop_connection();
    rig.waits_for_the_server().await;
    rig.server.put(FILES[2], b"somebody else's").await;
    rig.server.let_all_go();
    rig.server.come_back();
    let run = delete.await.expect("ran");

    assert!(
        matches!(&run.result, Err(WriteOperationError::ChangedWhileDisconnected { path, .. }) if path == FILES[2]),
        "{:?}",
        run.result
    );
    assert!(rig.server.holds(FILES[2]).await);
    assert_eq!(rig.server.sent().len(), 4, "nothing goes after it");
    assert_eq!(
        run.history,
        names(&[FILES[0], FILES[1], FILES[3]]),
        "the server had done those, whoever ended the run"
    );
}

/// ❗ The same length says nothing about whose file it is: a typo put right keeps it.
#[tokio::test]
async fn a_file_of_the_same_length_put_there_during_the_drop_stays() {
    let rig = Rig::on(Server::with(&FILES, 4).await.holding());
    let delete = rig.start(&["/docs"]);
    rig.server.has_sent(4).await;
    rig.server.drop_connection();
    rig.waits_for_the_server().await;
    rig.server.save_over(FILES[2], b"five");
    rig.server.let_all_go();
    rig.server.come_back();
    let run = delete.await.expect("ran");

    assert!(
        matches!(&run.result, Err(WriteOperationError::ChangedWhileDisconnected { path, .. }) if path == FILES[2]),
        "{:?}",
        run.result
    );
    assert!(rig.server.holds(FILES[2]).await);
}

/// A server that hangs up on so many at once still gets all of them deleted: fewer go at once from
/// then on, and what a drop cut off goes again one at a time.
#[tokio::test]
async fn a_server_that_hangs_up_on_so_many_at_once_gets_fewer() {
    let files: Vec<String> = (0..60).map(|n| format!("/docs/{n:02}")).collect();
    let files: Vec<&str> = files.iter().map(String::as_str).collect();
    let server = Server::with(&files, 16).await.carrying(3);
    server.come_back();
    let rig = Rig::on(server);
    let run = rig.delete(&["/docs"]).await;

    assert!(run.result.is_ok(), "{:?}", run.result);
    assert_eq!(run.history, names(&files));
    let dials = rig.server.dials.load(Ordering::SeqCst);
    assert_eq!(dials, 3, "16, 8, and 4 were too many, and 2 aren't");
}

/// A Cancel during the drop: nothing goes again, though the server comes right back.
#[tokio::test]
async fn a_cancel_during_the_drop_sends_nothing_again() {
    let rig = Rig::on(Server::with(&FILES, 4).await.holding());
    let delete = rig.start(&["/docs"]);
    rig.server.has_sent(4).await;
    rig.server.drop_connection();
    rig.waits_for_the_server().await;
    rig.cancel();
    rig.server.let_all_go();
    rig.server.come_back();
    let run = delete.await.expect("ran");

    assert!(run.was_cancelled(), "{:?}", run.result);
    assert_eq!(rig.server.sent().len(), 4);
    assert_eq!(rig.server.left_of(&FILES).await, FILES);
    assert_eq!((run.history, run.counted), (Vec::new(), 0));
    let cancelled = run.sink.cancelled.lock_ignore_poison();
    assert_eq!(
        cancelled[0].rollback.deletes_unanswered, 4,
        "nobody can say of these whether they went"
    );
}

/// ❗ A server that takes the deletes and says nothing more holds up a Cancel for seconds, ❌ never
/// until its backend gives up on it (ten minutes on WebDAV). On tokio's own clock.
#[tokio::test(start_paused = true)]
async fn a_cancel_on_a_silent_server_ends_soon_and_says_what_it_does_not_know() {
    let rig = Rig::on(Server::with(&FILES, 4).await.holding());
    let delete = rig.start(&["/docs"]);
    rig.server.has_sent(4).await;
    rig.server.fall_silent();
    let started = tokio::time::Instant::now();
    rig.cancel();
    let run = delete.await.expect("ran");

    assert!(run.was_cancelled(), "{:?}", run.result);
    assert!(
        started.elapsed() < Duration::from_secs(21),
        "it took {:?}",
        started.elapsed()
    );
    assert_eq!((run.history, run.counted), (Vec::new(), 0));
    let cancelled = run.sink.cancelled.lock_ignore_poison();
    assert_eq!(cancelled[0].rollback.deletes_unanswered, 4);
}

/// Files that haven't gone yet don't hold up a Cancel at all, though the server never says what their
/// folder is.
#[tokio::test(start_paused = true)]
async fn a_cancel_while_the_server_never_says_what_the_folder_is_ends_at_once() {
    let rig = Rig::on(Server::with(&FILES, 4).await.holding());
    let delete = rig.start(&["/docs"]);
    rig.server.has_sent(4).await;
    rig.pause();
    rig.server.let_all_go();
    wait_until_async(WAIT, "the four to be counted", || rig.state.endings.removed() == 4).await;
    rig.server.forget_questions();
    rig.server.fall_silent();
    rig.resume();
    wait_until_async(WAIT, "the question", || !rig.server.asked().is_empty()).await;
    let started = tokio::time::Instant::now();
    rig.cancel();
    let run = delete.await.expect("ran");

    assert!(run.was_cancelled(), "{:?}", run.result);
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "it took {:?}",
        started.elapsed()
    );
    assert_eq!(rig.server.sent(), FILES[..4]);
    let cancelled = run.sink.cancelled.lock_ignore_poison();
    assert_eq!(cancelled[0].rollback.deletes_unanswered, 0, "none of them was sent");
}

/// One the server is still busy deleting for a neighbor (SMB takes a file's `._` twin along) is asked
/// about again, ❌ never the end of the delete.
#[tokio::test]
async fn a_file_a_neighbor_is_taking_along_gets_one_more_turn() {
    let pending = VolumeError::DeletePending(FILES[1].to_owned());
    let server = Server::with(&FILES, 4).await.comes(FILES[1], Comes::To(pending));
    let rig = Rig::on(server);
    let run = rig.delete(&["/docs"]).await;

    assert!(run.result.is_ok(), "{:?}", run.result);
    assert_eq!(run.history, names(&FILES));
}

/// A Cancel while a file is asked about once more: it doesn't go, and the ones the server had done
/// are still counted.
#[tokio::test]
async fn a_cancel_while_they_are_asked_about_again_sends_none_and_counts_what_went() {
    let rig = Rig::on(Server::with(&FILES, 4).await.holding());
    let delete = rig.start(&["/docs"]);
    rig.server.has_sent(4).await;
    rig.server.take_away(FILES[0]).await;
    rig.server.drop_connection();
    rig.waits_for_the_server().await;
    let person = Arc::clone(&rig);
    rig.server.when_asked_about("/docs", move || person.cancel());
    rig.server.let_all_go();
    rig.server.come_back();
    let run = delete.await.expect("ran");

    assert!(run.was_cancelled(), "{:?}", run.result);
    assert_eq!(rig.server.sent().len(), 4, "none went again");
    assert_eq!(run.history, names(&[FILES[0]]));
    assert_eq!(run.counted, 1);
}

/// A Pause while they're asked about again: none goes until the Resume, and then each is asked about anew.
#[tokio::test]
async fn a_pause_after_the_drop_keeps_them_until_the_resume_and_asks_anew() {
    let files = ["/docs/sub/0", "/docs/sub/1", "/docs/sub/2", "/docs/sub/3"];
    let theirs = ["/other/0", "/other/1", "/other/2", "/other/3"];
    let all: Vec<&str> = files.into_iter().chain(theirs).collect();
    let rig = Rig::on(Server::with(&all, 4).await.holding());
    let delete = rig.start(&["/docs"]);
    rig.server.has_sent(4).await;
    rig.server.drop_connection();
    rig.waits_for_the_server().await;
    let person = Arc::clone(&rig);
    rig.server.when_asked_about("/docs/sub", move || person.pause());
    rig.server.let_all_go();
    rig.server.come_back();
    wait_until_async(WAIT, "the pause", || {
        rig.server.asked().contains(&"/docs/sub".to_owned())
    })
    .await;
    // Long after the answer that called it a folder.
    rig.server.swap_for_a_link("/docs/sub", "/other").await;
    rig.resume();
    let run = delete.await.expect("ran");

    assert!(
        matches!(&run.result, Err(WriteOperationError::ChangedWhileDisconnected { path, .. }) if path == "/docs/sub"),
        "{:?}",
        run.result
    );
    assert_eq!(rig.server.sent().len(), 4, "none went again");
    assert_eq!(rig.server.left_of(&theirs).await, theirs);
}

/// One file waits for an answer that never came while another is refused. The refusal ends the run, so
/// the waiting one doesn't go again; and it's counted when the server had done it.
#[tokio::test]
async fn a_refusal_ends_the_wait_of_the_others_and_none_goes_again() {
    for went in [false, true] {
        let server = Server::with(&FILES, 4)
            .await
            .holding()
            .comes(FILES[0], Comes::ToNoAnswer { went })
            .comes(FILES[2], Comes::To(refused(FILES[2])));
        let rig = Rig::on(server);
        let delete = rig.start(&["/docs"]);
        rig.server.has_sent(4).await;
        let next = Arc::clone(&rig.server);
        rig.server.when_asked_about("/docs", move || next.let_go(FILES[2]));
        rig.server.let_go(FILES[0]);
        rig.server.has_sent(4).await;
        wait_until_async(WAIT, "the refusal", || rig.server.asked().contains(&"/docs".to_owned())).await;
        rig.server.let_go(FILES[1]);
        rig.server.let_go(FILES[3]);
        let run = delete.await.expect("ran");

        assert!(
            matches!(&run.result, Err(WriteOperationError::PermissionDenied { path, .. }) if path == FILES[2]),
            "{:?}",
            run.result
        );
        let left = rig.server.left_of(&FILES).await;
        let gone: Vec<&str> = FILES
            .into_iter()
            .filter(|file| !left.contains(&(*file).to_owned()))
            .collect();
        assert_eq!(run.history, names(&gone), "went: {went}");
        assert_eq!(run.counted, gone.len());
        assert!(!rig.server.sent().contains(&FILES[4].to_owned()), "nothing new either");
    }
}

/// While one is unsettled, no new file goes: a delete of one at a time wouldn't have got to it.
#[tokio::test]
async fn nothing_new_goes_while_a_file_is_unsettled() {
    let server = Server::with(&FILES, 2)
        .await
        .holding()
        .comes(FILES[0], Comes::ToNoAnswer { went: false });
    let rig = Rig::on(server);
    let delete = rig.start(&["/docs"]);
    rig.server.has_sent(2).await;
    rig.server.let_go(FILES[0]);
    rig.server.has_sent(3).await;
    assert_eq!(
        rig.server.sent()[2],
        FILES[0],
        "it goes again before the third file goes at all"
    );
    rig.server.let_all_go();
    let run = delete.await.expect("ran");

    assert!(run.result.is_ok(), "{:?}", run.result);
    assert_eq!(run.history, names(&FILES));
}

/// An object store's batches stay one request at a time, whatever the setting says.
#[test]
fn a_backend_that_batches_keeps_one_batch_at_a_time() {
    let server = InMemoryVolume::new("Testnas").with_concurrent_deletes(16);
    assert_eq!(crate::removal::deletes_at_once(&server), 16);
    let store = InMemoryVolume::new("Bucket")
        .with_concurrent_deletes(16)
        .with_renames_by_copy();
    assert_eq!(crate::removal::deletes_at_once(&store), 1);
    assert_eq!(
        crate::removal::deletes_at_once(&InMemoryVolume::new("Phone")),
        1,
        "nobody opted in"
    );
}
