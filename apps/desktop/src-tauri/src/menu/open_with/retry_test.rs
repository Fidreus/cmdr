//! Tests for parking a password-held "Open with" launch. The copy its retry re-runs is
//! `file_viewer/open_with_extract_test.rs`'s.

use std::path::PathBuf;

use std::collections::VecDeque;

use super::{MAX_PARKED, ParkedLaunch, park, park_in, take, take_from};

fn launch(name: &str) -> ParkedLaunch {
    ParkedLaunch {
        rows: vec![PathBuf::from(format!("/tmp/test_bundle.zip/{name}"))],
        app_path: PathBuf::from("/Applications/Test App.app"),
    }
}

#[test]
fn a_parked_launch_comes_back_once() {
    let parked = launch("once.pdf");
    let id = park(parked.clone());

    assert_eq!(take(&id), Some(parked));
    assert_eq!(take(&id), None, "a retry takes its launch for good");
}

#[test]
fn an_unknown_id_takes_nothing() {
    assert_eq!(take("not-a-parked-id"), None);
}

#[test]
fn the_oldest_launch_goes_once_the_store_is_full() {
    let mut store = VecDeque::new();
    let first = park_in(&mut store, launch("first.pdf"));
    let rest: Vec<String> = (0..MAX_PARKED)
        .map(|i| park_in(&mut store, launch(&format!("{i}.pdf"))))
        .collect();

    assert_eq!(store.len(), MAX_PARKED);
    assert_eq!(take_from(&mut store, &first), None, "pushed out by newer launches");
    let newest = rest.last().expect("parked some");
    assert_eq!(
        take_from(&mut store, newest),
        Some(launch(&format!("{}.pdf", MAX_PARKED - 1)))
    );
}
