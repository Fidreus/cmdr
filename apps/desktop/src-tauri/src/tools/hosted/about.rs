//! The app's answer to the agent tools' `About` seam: the card's own host
//! (`crate::about::lookup`), the one gathering path "Tell me about this" takes.

use std::future::Future;
use std::pin::Pin;

use cmdr_agent_tools::place::{LocationInput, LocationMissResult};
use cmdr_agent_tools::{About, AboutLookup};
use tokio_util::sync::CancellationToken;

use crate::about::Started;
use crate::about::lookup::look_up;

/// The app's card lookup.
pub(super) struct AppAbout;

impl About for AppAbout {
    fn look_up<'a>(
        &'a self,
        place: LocationInput,
        user_started: bool,
        cancel: &'a CancellationToken,
    ) -> Pin<Box<dyn Future<Output = Result<AboutLookup, Box<LocationMissResult>>> + Send + 'a>> {
        Box::pin(look_up(place.path, place.volume_id, started(user_started), cancel))
    }
}

/// Who started the lookup. An outside client reaches `about_item` only in direct mode
/// (`admit`), a developer or a test at the keyboard, and counts as a person.
fn started(user_started: bool) -> Started {
    if user_started {
        Started::ByPerson
    } else {
        Started::ByCmdr
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::types::TurnOrigin;
    use crate::tools::hosted::call_ctx;
    use crate::tools::{Caller, ToolCtx};

    fn started_for(caller: Caller) -> Started {
        started(
            call_ctx(&ToolCtx {
                caller,
                cancel: CancellationToken::new(),
                conversation_id: None,
                asked: None,
            })
            .started,
        )
    }

    #[test]
    fn only_a_turn_cmdr_started_counts_as_cmdrs() {
        assert_eq!(
            started_for(Caller::Agent {
                origin: TurnOrigin::Text
            }),
            Started::ByPerson
        );
        assert_eq!(
            started_for(Caller::Agent {
                origin: TurnOrigin::Resume
            }),
            Started::ByPerson
        );
        assert_eq!(
            started_for(Caller::Agent {
                origin: TurnOrigin::Wake
            }),
            Started::ByCmdr
        );
        assert_eq!(
            started_for(Caller::Agent {
                origin: TurnOrigin::Outcomes
            }),
            Started::ByCmdr
        );
        assert_eq!(started_for(Caller::External { direct: true }), Started::ByPerson);
    }
}
