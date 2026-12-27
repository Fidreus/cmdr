//! The destination-check gate: one check per destination, a ceiling over all of them, and a
//! slot that frees only when its check really ends.

use super::*;
use cmdr_fs::testing::test_volume_id;

fn exists(destination: &str) -> CheckKey {
    CheckKey::Exists {
        volume_id: test_volume_id("checks-test"),
        destination: destination.into(),
    }
}

#[test]
fn a_destination_still_being_checked_is_not_checked_again() {
    static BUDGET: BlockingBudget = BlockingBudget::new(8);
    static GATE: CheckGate = CheckGate::new(&BUDGET);

    let running = GATE
        .admit(exists("/Volumes/dead/Invoices"))
        .expect("the first read starts it");

    assert_eq!(
        GATE.admit(exists("/Volumes/dead/Invoices")).err(),
        Some(NotStarted::AlreadyRunning)
    );
    assert!(
        GATE.admit(CheckKey::Landing {
            destination: "/Volumes/dead/Invoices".into()
        })
        .is_ok(),
        "the other kind of check asks something else, so it may run beside it"
    );
    drop(running);
    assert!(
        GATE.admit(exists("/Volumes/dead/Invoices")).is_ok(),
        "once the stuck check ends, the next read checks again"
    );
}

#[test]
fn past_the_ceiling_a_read_answers_at_once() {
    static BUDGET: BlockingBudget = BlockingBudget::new(2);
    static GATE: CheckGate = CheckGate::new(&BUDGET);

    let _first = GATE.admit(exists("/Volumes/a/x")).expect("within the budget");
    let second = GATE.admit(exists("/Volumes/b/x")).expect("within the budget");

    assert_eq!(GATE.admit(exists("/Volumes/c/x")).err(), Some(NotStarted::BudgetSpent));
    assert_eq!(GATE.running(), 2, "a refused check leaves nothing behind");
    drop(second);
    assert!(
        GATE.admit(exists("/Volumes/c/x")).is_ok(),
        "a freed slot takes the next one"
    );
}
