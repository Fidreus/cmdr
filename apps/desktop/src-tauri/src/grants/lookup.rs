//! One lookup per socket call: the agent's standing and the agent itself, so the handler builds the caller and
//! the context from the same answer (`ToolCtx::for_socket`).
//!
//! Nothing keeps a grant yet, so every agent is [`Standing::Ungranted`] and the socket keeps today's rule; the
//! grant book (G6a) replaces the body of [`lookup`] and nothing else.

use std::sync::Arc;

use cmdr_grants::Standing;

use super::AgentCall;

/// What one call stands on.
#[derive(Debug, Clone)]
pub(crate) struct Lookup {
    pub(crate) standing: Standing,
    /// `None` when the kernel couldn't name the agent at all: no key, no request, no grant.
    pub(crate) agent: Option<Arc<AgentCall>>,
}

/// The standing of `agent` right now.
pub(crate) fn lookup(agent: Option<Arc<AgentCall>>) -> Lookup {
    Lookup {
        standing: Standing::Ungranted,
        agent,
    }
}

#[cfg(test)]
mod tests {
    use cmdr_grants::{AgentKey, IdentityLevel, KeyBy, NameSource, SignerFact};

    use super::*;

    #[test]
    fn every_agent_is_ungranted_until_the_book_exists() {
        let key = AgentKey {
            level: IdentityLevel::CommandLine,
            by: KeyBy::Executable {
                path: "/bin/x".into(),
                signer: None,
            },
        };
        let label = cmdr_grants::AgentLabel {
            name: "x".into(),
            name_source: NameSource::FileName,
            folder: Some("/bin".into()),
            signer: SignerFact::NotSigned,
            runtime: None,
            parent: None,
            client_name: None,
        };
        let found = lookup(Some(Arc::new(AgentCall::new(key, label))));
        assert_eq!(found.standing, Standing::Ungranted);
        assert!(found.agent.is_some());
        assert_eq!(lookup(None).standing, Standing::Ungranted);
    }
}
