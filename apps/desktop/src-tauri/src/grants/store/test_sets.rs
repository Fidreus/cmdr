//! Grant sets for the store cells. Obviously fake agents.

use cmdr_grants::{
    AgentKey, AgentLabel, AgentRecord, Allowance, Grant, GrantSet, IdentityLevel, KeyBy, MAX_ALLOWED, MAX_DENIALS,
    NameSource, SignerFact, UnixMillis, Until,
};

fn key(name: &str) -> AgentKey {
    AgentKey {
        level: IdentityLevel::App,
        by: KeyBy::CodeIdentity {
            identifier: format!("com.example.test_agent_{name}"),
            team: Some("TEAM123456".into()),
        },
    }
}

fn label(name: &str) -> AgentLabel {
    AgentLabel {
        name: format!("Test agent {name}"),
        name_source: NameSource::Sealed,
        folder: None,
        signer: SignerFact::NotSigned,
        runtime: None,
        parent: None,
        client_name: None,
    }
}

fn allowed(name: &str) -> AgentRecord {
    AgentRecord::Allowed(Grant {
        key: key(name),
        label: label(name),
        allowance: Allowance::nothing(),
        until: Until::Forever,
        made: UnixMillis(1),
        changed: UnixMillis(2),
    })
}

pub(super) fn one_allowed(name: &str) -> GrantSet {
    let mut set = GrantSet::new();
    set.insert(allowed(name)).expect("room");
    set
}

/// The caps' worth: every `Allowed` slot and every denial slot.
pub(super) fn full_set() -> GrantSet {
    let mut set = GrantSet::new();
    for i in 0..MAX_ALLOWED {
        set.insert(allowed(&format!("allowed_{i}"))).expect("room");
    }
    for i in 0..MAX_DENIALS {
        let name = format!("denied_{i}");
        set.insert(AgentRecord::NotAllowed {
            key: key(&name),
            label: label(&name),
            since: UnixMillis(3),
        })
        .expect("room");
    }
    set
}
