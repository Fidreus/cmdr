use super::*;
use crate::tools::agent_path::Refusal as PathRefusal;
use crate::tools::ask::{AskAnswer, refusal_for};
use crate::tools::policy::Refusal as PolicyRefusal;
use cmdr_fs::app_path::{AppPathBuf, NotAnAppPath, PathFlavor};
use cmdr_fs::typed_path::TypedPathRefusal;

fn listed(token: &str) -> bool {
    ALL.iter().any(|listed| listed.as_str() == token)
}

#[test]
fn the_list_is_sorted_and_unique() {
    for pair in ALL.windows(2) {
        assert!(
            pair[0].as_str() < pair[1].as_str(),
            "`{}` must sort strictly before `{}`",
            pair[0].as_str(),
            pair[1].as_str()
        );
    }
}

#[test]
fn the_admission_refusals_are_listed() {
    for refusal in [
        PolicyRefusal::InBackground,
        PolicyRefusal::DevOnly("a reason"),
        PolicyRefusal::DirectModeOff,
    ] {
        assert!(
            listed(refusal.token().as_str()),
            "`{}` isn't in the token list",
            refusal.token()
        );
    }
}

#[test]
fn the_path_doors_refusals_are_listed() {
    let resolved = AppPathBuf::parse("/x", PathFlavor::Posix).expect("a valid path");
    for refusal in [
        PathRefusal::Typed(TypedPathRefusal::Empty),
        PathRefusal::Typed(TypedPathRefusal::NoBase),
        PathRefusal::Typed(TypedPathRefusal::NotAPath(NotAnAppPath::Empty)),
        PathRefusal::Typed(TypedPathRefusal::NotAName),
        PathRefusal::Typed(TypedPathRefusal::OffRoot),
        PathRefusal::LeadsOffVolume { resolved },
        PathRefusal::AmbiguousName,
    ] {
        assert!(
            listed(refusal.token().as_str()),
            "`{}` isn't in the token list",
            refusal.token()
        );
    }
}

#[test]
fn the_ask_gates_refusals_are_listed() {
    for answer in [
        AskAnswer::Declined,
        AskAnswer::Expired,
        AskAnswer::Cancelled,
        AskAnswer::NoWindow,
    ] {
        let error = refusal_for(answer);
        let token = error
            .data
            .as_ref()
            .and_then(|data| data["refusal"].as_str())
            .expect("a token");
        assert!(listed(token), "`{token}` isn't in the token list");
    }
    for error in [
        crate::tools::ask::no_window(),
        crate::tools::ask::changed_while_asking(),
    ] {
        let token = error
            .data
            .as_ref()
            .and_then(|data| data["refusal"].as_str())
            .expect("a token");
        assert!(listed(token), "`{token}` isn't in the token list");
    }
}

/// The crate's typed job tools list their own tokens; every one of them is in the one list.
#[test]
fn the_typed_tools_refusals_are_listed() {
    for token in cmdr_agent_tools::refusal_tokens() {
        assert!(listed(&token), "`{token}` isn't in the token list");
    }
}
