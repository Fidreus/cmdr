//! Whatever a server answers to several deletes at once, and wherever a Cancel or a Pause falls: what
//! went is what the history says, the counts agree, and nothing goes once the run is stopped.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use cmdr_fs::volume::VolumeError;
use proptest::prelude::*;

use super::overlap_test_support::{Comes, Rig, Server, names};
use crate::types::WriteOperationError;

/// What becomes of one file's first deletes.
#[derive(Debug, Clone, Copy)]
enum Fate {
    Goes,
    Refused,
    /// In use this many times.
    InUse(usize),
    /// Somebody else takes it before the delete.
    GoneAlready,
    NoAnswer {
        went: bool,
    },
    Dropped {
        went: bool,
    },
}

fn fate() -> impl Strategy<Value = Fate> {
    prop_oneof![
        8 => Just(Fate::Goes),
        1 => Just(Fate::Refused),
        1 => (1usize..3).prop_map(Fate::InUse),
        1 => Just(Fate::GoneAlready),
        2 => any::<bool>().prop_map(|went| Fate::NoAnswer { went }),
        1 => any::<bool>().prop_map(|went| Fate::Dropped { went }),
    ]
}

#[derive(Debug, Clone, Copy)]
enum Person {
    LetsItRun,
    /// As the delete with this number reaches the server.
    CancelsAt(usize),
    PausesAt(usize),
}

fn person() -> impl Strategy<Value = Person> {
    prop_oneof![
        Just(Person::LetsItRun),
        (0usize..14).prop_map(Person::CancelsAt),
        (0usize..14).prop_map(Person::PausesAt),
    ]
}

async fn holds_up(fates: &[Fate], at_once: usize, person: Person) {
    let files: Vec<String> = (0..fates.len()).map(|n| format!("/docs/{n:02}")).collect();
    let paths: Vec<&str> = files.iter().map(String::as_str).collect();
    let mut server = Server::with(&paths, at_once).await;
    let mut gone_already = Vec::new();
    for (fate, file) in fates.iter().zip(&paths) {
        server = match *fate {
            Fate::Goes => server,
            Fate::Refused => server.comes(
                file,
                Comes::To(VolumeError::PermissionDenied {
                    path: (*file).to_owned(),
                    raw_os_error: None,
                }),
            ),
            Fate::InUse(times) => (0..times).fold(server, |server, _| {
                server.comes(file, Comes::To(VolumeError::FileInUse((*file).to_owned())))
            }),
            Fate::GoneAlready => {
                gone_already.push((*file).to_owned());
                server
            }
            Fate::NoAnswer { went } => server.comes(file, Comes::ToNoAnswer { went }),
            Fate::Dropped { went } => server.comes(file, Comes::ToADrop { went }),
        };
    }
    server.come_back();
    let rig = Rig::on(server);
    let sent_at_the_cancel = Arc::new(AtomicUsize::new(usize::MAX));
    match person {
        Person::LetsItRun => {}
        Person::CancelsAt(number) => {
            let (at, noted) = (Arc::clone(&rig), Arc::clone(&sent_at_the_cancel));
            rig.server.at_delete(number, move || {
                at.cancel();
                noted.store(at.server.sent().len(), Ordering::SeqCst);
            });
        }
        Person::PausesAt(number) => {
            let at = Arc::clone(&rig);
            rig.server.at_delete(number, move || {
                at.pause();
                tokio::spawn(async move { at.resume() });
            });
        }
    }
    for file in &gone_already {
        // Listed by the walk, and gone right as the folder's deletes start.
        rig.server.vanishes_at_its_delete(file);
    }

    let run = rig.delete(&["/docs"]).await;

    let left = rig.server.left_of(&paths).await;
    let gone = paths.iter().filter(|file| !left.contains(&(**file).to_owned()));
    let (theirs, ours): (Vec<&str>, Vec<&str>) = gone.copied().partition(|file| rig.server.vanished(file));
    let context = format!("{fates:?} at {at_once}, {person:?}: {:?}", run.result);
    // Somebody else took it, and our delete of it was never answered: gone is all anyone can say, and
    // that reads as ours (`outage.rs`).
    let as_ours: Vec<&str> = theirs
        .iter()
        .copied()
        .filter(|file| {
            rig.server.left_unanswered(file) && names(&[*file]).iter().all(|name| run.history.contains(name))
        })
        .collect();
    let ours: Vec<&str> = ours.into_iter().chain(as_ours.iter().copied()).collect();
    let theirs: Vec<&str> = theirs.into_iter().filter(|file| !as_ours.contains(file)).collect();
    if rig.server.is_up() {
        assert_eq!(run.history, names(&ours), "the history is what went: {context}");
        assert_eq!(run.counted, ours.len() + theirs.len(), "{context}");
    } else {
        // It ended with the server out of reach, so nobody could say of those it cut off.
        assert!(run.result.is_err(), "{context}");
        assert!(run.history.iter().all(|name| names(&ours).contains(name)), "{context}");
        assert!(run.counted <= ours.len() + theirs.len(), "{context}");
    }
    assert!(
        run.counted + rig.state.endings.deletes_unanswered() >= ours.len() + theirs.len(),
        "one that's gone and isn't counted is said to be open: {context}"
    );
    assert!(rig.server.most_at_once.load(Ordering::SeqCst) <= at_once, "{context}");
    let sent = rig.server.sent();
    assert!(
        sent.len() <= sent_at_the_cancel.load(Ordering::SeqCst),
        "nothing goes after a Cancel: {context}"
    );
    if let Some(refused) = rig.server.sent_at_the_first_refusal() {
        assert_eq!(sent.len(), refused, "nothing goes after a refusal: {context}");
    }
    match &run.result {
        Ok(()) => assert!(left.is_empty(), "{context}: {left:?}"),
        Err(WriteOperationError::PermissionDenied { path, .. } | WriteOperationError::FileInUse { path }) => {
            assert!(left.contains(path), "the file it names is still there: {context}");
        }
        Err(WriteOperationError::Cancelled { .. }) => {
            assert!(matches!(person, Person::CancelsAt(_)), "{context}");
        }
        Err(other) => panic!("{other:?}: {context}"),
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 64, ..ProptestConfig::default() })]

    #[test]
    fn what_went_is_what_the_history_says(
        fates in proptest::collection::vec(fate(), 1..12),
        at_once in 1usize..7,
        person in person(),
    ) {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("a runtime");
        runtime.block_on(holds_up(&fates, at_once, person));
    }
}
