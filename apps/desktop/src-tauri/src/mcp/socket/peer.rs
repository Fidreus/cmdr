//! Who's on the other end of an agent connection, as far as the OS can tell, worked out once at
//! accept, plus the pin that notices the peer changing afterwards.
//!
//! What connects is normally our own `cmdr` (the stdio forwarder), so proving the peer says only
//! "a genuine `cmdr` is connected". The AGENT is `cmdr`'s parent, a label same-user code can fake.
//! So each connection gets an [`IdentityLevel`] (signed app, command line, unknown) for the grant
//! dialog to state honestly. Grants themselves are getcmdr/cmdr#1994: until then the level is
//! recorded and logged, and every socket caller gets today's off-direct-mode rule.
//!
//! Evidence and the attacks each level survives: `docs/notes/agent-access/socket-peer-identity-macos.md`
//! and `socket-peer-identity-windows-linux.md`.

use std::path::PathBuf;

use cmdr_fs::log_private::LogPrivate;

/// How much a grant could trust the agent's name (getcmdr/cmdr#1994 shows it in the dialog).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum IdentityLevel {
    /// A signed app the OS vouches for: on macOS Apple-anchored with a Team ID, hardened runtime,
    /// none of the entitlements that let same-user code inside it, and launched by LaunchServices;
    /// on Windows a trusted Authenticode signer that isn't a shell or an interpreter.
    App,
    /// A shell, an interpreter, a terminal, or a weakly hardened CLI: anything run there counts as
    /// this agent. Every Linux peer is at most this: Linux has no code signatures.
    CommandLine,
    /// Unsigned, ad hoc, gone, or unreadable. No standing grant.
    Unknown,
}

impl IdentityLevel {
    pub(crate) fn token(self) -> &'static str {
        match self {
            IdentityLevel::App => "app",
            IdentityLevel::CommandLine => "commandLine",
            IdentityLevel::Unknown => "unknown",
        }
    }
}

/// The agent behind a connection: `cmdr`'s parent when the peer is our `cmdr`, else the peer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AgentLabel {
    pub(crate) path: Option<PathBuf>,
    /// macOS: the code-signing identifier. Elsewhere `None`.
    pub(crate) identifier: Option<String>,
    /// macOS: the Team ID. Windows: the trusted Authenticode signer's name.
    pub(crate) signer: Option<String>,
}

/// What a connection's peer looked like at accept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PeerIdentity {
    /// The connecting program passed our own `cmdr`'s code requirement (macOS release builds).
    pub(crate) peer_is_cmdr: bool,
    pub(crate) level: IdentityLevel,
    pub(crate) agent: AgentLabel,
}

impl PeerIdentity {
    /// A peer nothing could be learned about.
    pub(crate) fn unknown() -> Self {
        Self {
            peer_is_cmdr: false,
            level: IdentityLevel::Unknown,
            agent: AgentLabel {
                path: None,
                identifier: None,
                signer: None,
            },
        }
    }

    /// What a log line may say in the clear: the level, the signer, and the identifier. The path
    /// goes to the log macro through `LogPrivate` ([`log_connected`]).
    pub(crate) fn tokens(&self) -> String {
        format!(
            "level={}, peer_is_cmdr={}, identifier={}, signer={}",
            self.level.token(),
            self.peer_is_cmdr,
            self.agent.identifier.as_deref().unwrap_or("-"),
            self.agent.signer.as_deref().unwrap_or("-"),
        )
    }
}

/// The connection's INFO line. The agent's path passes `LogPrivate`, which error reports redact.
pub(crate) fn log_connected(identity: &PeerIdentity) {
    let tokens = identity.tokens();
    match &identity.agent.path {
        Some(path) => log::info!(
            target: "mcp::socket",
            "MCP socket: an agent connected ({tokens}, agent={})",
            LogPrivate::file_path(path)
        ),
        None => log::info!(target: "mcp::socket", "MCP socket: an agent connected ({tokens}, agent=-)"),
    }
}

/// Notices the peer changing after accept (macOS: an `exec` bumps the audit token; elsewhere:
/// the pinned process is gone). Checked after every read, before `rmcp` sees the bytes.
pub(crate) trait PeerPin: Send + Sync {
    fn still_the_same(&self) -> bool;
}

/// The facts the level is decided from, so the rule is one pure function every OS shares.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SigningFacts {
    /// The signature is valid and chains to an authority the OS trusts (Apple's, or a trusted
    /// Authenticode root).
    pub(crate) trusted_signature: bool,
    /// A named publisher: a Team ID on macOS, a signer name on Windows.
    pub(crate) named_publisher: bool,
    /// macOS: hardened runtime, and none of `get-task-allow`, `allow-dyld-environment-variables`,
    /// `disable-library-validation`. Windows: not a shell or an interpreter.
    pub(crate) resists_injection: bool,
    /// macOS: started by launchd (LaunchServices), not from a shell. Windows: always `true`.
    pub(crate) launched_as_an_app: bool,
}

pub(crate) fn level_from(facts: SigningFacts) -> IdentityLevel {
    if !facts.trusted_signature {
        return IdentityLevel::Unknown;
    }
    if facts.named_publisher && facts.resists_injection && facts.launched_as_an_app {
        IdentityLevel::App
    } else {
        IdentityLevel::CommandLine
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const APP: SigningFacts = SigningFacts {
        trusted_signature: true,
        named_publisher: true,
        resists_injection: true,
        launched_as_an_app: true,
    };

    #[test]
    fn only_a_hardened_named_app_launched_as_one_is_an_app() {
        assert_eq!(level_from(APP), IdentityLevel::App);
        let from_a_shell = SigningFacts {
            launched_as_an_app: false,
            ..APP
        };
        assert_eq!(level_from(from_a_shell), IdentityLevel::CommandLine);
        let node_like = SigningFacts {
            resists_injection: false,
            ..APP
        };
        assert_eq!(level_from(node_like), IdentityLevel::CommandLine);
        let platform_binary = SigningFacts {
            named_publisher: false,
            ..APP
        };
        assert_eq!(level_from(platform_binary), IdentityLevel::CommandLine);
    }

    #[test]
    fn no_trusted_signature_is_unknown_whatever_else_holds() {
        let ad_hoc = SigningFacts {
            trusted_signature: false,
            ..APP
        };
        assert_eq!(level_from(ad_hoc), IdentityLevel::Unknown);
    }

    #[test]
    fn the_summary_carries_the_level_and_the_signer() {
        let identity = PeerIdentity {
            peer_is_cmdr: true,
            level: IdentityLevel::App,
            agent: AgentLabel {
                path: Some(PathBuf::from("/Applications/Agent.app/Contents/MacOS/Agent")),
                identifier: Some("com.example.agent".to_string()),
                signer: Some("ABCDE12345".to_string()),
            },
        };
        let line = identity.tokens();
        assert!(
            line.contains("level=app") && line.contains("signer=ABCDE12345"),
            "{line}"
        );
        assert!(
            !line.contains("Agent.app"),
            "the path stays out of the clear text: {line}"
        );
        assert!(PeerIdentity::unknown().tokens().contains("level=unknown"));
    }
}
