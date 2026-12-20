//! Who's on the other end of an agent connection, as far as the OS can tell, worked out once at
//! accept, plus the pin that notices the peer changing afterwards.
//!
//! What connects is normally our own `cmdr` (the stdio forwarder), so proving the peer says only
//! "a genuine `cmdr` is connected". The AGENT is `cmdr`'s parent, a label same-user code can fake.
//! Each OS arm gathers [`AgentFacts`] about the agent from the kernel (never from anything the peer
//! sends), and [`agent_from_facts`] turns them into the agent's key, id, and label, one pure rule
//! for every OS (`docs/specs/agent-grants-plan.md` § 2).
//!
//! The key holds what the OS proved plus how the agent was started ([`IdentityLevel`]). Every agent
//! run from a terminal is weak (tier (b)); an ad hoc or unsigned agent is `Unknown` and may hold a
//! grant with the weak defaults (Open question 4, recommended answer (a), not yet confirmed by David:
//! if he picks (b), G1's defaults and G6a's request flow skip `Unknown`, and this stays as it is).
//! A name anyone can write (an `Info.plist` outside a signature, a file name) never becomes the
//! agent's proven name: [`agent_from_facts`] shows it as the file name, with its folder and signer fact.
//!
//! Evidence and the attacks each level survives: `docs/notes/agent-access/socket-peer-identity-macos.md`
//! and `socket-peer-identity-windows-linux.md`.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use cmdr_fs::log_private::LogPrivate;
pub(crate) use cmdr_grants::IdentityLevel;
use cmdr_grants::{AgentKey, AgentLabel, ClientName, KeyBy, NameSource, SignerFact};

use crate::grants::{AgentCall, agent_view};

/// What a code signature says about the agent's executable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SignatureFact {
    /// No signature at all.
    Unsigned,
    /// Signed ad hoc, or by a certificate that doesn't chain to a trusted root: only this Mac vouches.
    OnlyThisMac,
    /// A signature chaining to the platform's root, by this named signer.
    Trusted { signer: String },
}

/// What the kernel and the signature checks said about the agent. Every field comes from the OS
/// (peer credentials, the audit token, a signature check of the binary), never from the peer's words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AgentFacts {
    /// How the agent was started and how strongly the OS vouches for it.
    pub(crate) level: IdentityLevel,
    /// The agent's executable as the kernel reports it.
    pub(crate) exe: Option<PathBuf>,
    pub(crate) signature: SignatureFact,
    /// macOS, trusted signature only: the code signature's identifier and Team ID.
    pub(crate) code: Option<CodeFacts>,
    /// A name the signature seals: macOS's bundle display name. Only a `CodeIdentity` key reads it.
    pub(crate) sealed_name: Option<String>,
    /// The process that started the agent, by name: a label.
    pub(crate) parent: Option<String>,
}

/// A signature's identity: the identifier and the signing team.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CodeFacts {
    pub(crate) identifier: String,
    pub(crate) team: Option<String>,
}

/// File names a label treats as a runtime ("It runs through node"). A label choice, never a security decision.
const RUNTIMES: [&str; 17] = [
    "node",
    "python",
    "python3",
    "pythonw",
    "py",
    "bun",
    "deno",
    "ruby",
    "perl",
    "sh",
    "bash",
    "zsh",
    "fish",
    "java",
    "powershell",
    "pwsh",
    "cmd",
];

/// The runtime name for an executable (`node`, `python3.12`), a label choice and the one list every OS arm uses.
pub(crate) fn runtime_of(exe: &Path) -> Option<String> {
    let name = exe.file_name()?.to_str()?.to_ascii_lowercase();
    let name = name.strip_suffix(".exe").unwrap_or(&name);
    // `python3.12` and `python3.12.1` are Python too.
    let versioned = name
        .strip_prefix("python")
        .is_some_and(|rest| rest.chars().all(|c| c.is_ascii_digit() || c == '.'));
    (RUNTIMES.contains(&name) || versioned).then(|| name.to_owned())
}

/// Text from the OS that a surface may show: control and invisible characters dropped, at most 100 characters.
fn shown(raw: &str) -> Option<String> {
    ClientName::new(raw).map(String::from)
}

/// The agent's key and label from what the OS said. `None` when there's nothing to key on (no
/// executable, no signed identity): that agent has no key, so no request and no grant.
pub(crate) fn agent_from_facts(facts: &AgentFacts) -> Option<AgentCall> {
    let key_by = match (&facts.code, &facts.signature, &facts.exe) {
        (Some(code), SignatureFact::Trusted { .. }, _) => KeyBy::CodeIdentity {
            identifier: code.identifier.clone(),
            team: code.team.clone(),
        },
        (_, signature, Some(exe)) => KeyBy::Executable {
            // `Debug` escapes bytes that aren't text, so two paths differing only in those never share a key.
            path: exe
                .to_str()
                .map_or_else(|| format!("{:?}", exe.as_os_str()), str::to_owned),
            signer: match signature {
                SignatureFact::Trusted { signer } => Some(signer.clone()),
                SignatureFact::Unsigned | SignatureFact::OnlyThisMac => None,
            },
        },
        (_, _, None) => return None,
    };
    let key = AgentKey {
        level: facts.level,
        by: key_by,
    };
    let file_name = facts
        .exe
        .as_deref()
        .and_then(Path::file_name)
        .and_then(|name| shown(&name.to_string_lossy()));
    // A name is proven only as far as its source: a trusted signature seals the bundle name (and the identifier);
    // a file name, and a plist beside an unsigned or ad hoc binary, are anyone's to write.
    let (name, name_source) = match &key.by {
        KeyBy::CodeIdentity { identifier, .. } => (
            facts
                .sealed_name
                .as_deref()
                .and_then(shown)
                .or_else(|| shown(identifier)),
            NameSource::Sealed,
        ),
        // An executable key is any program's to name: even a signed Windows executable's version resource is
        // shown as its file name, unverified (plan § 2).
        KeyBy::Executable { .. } => (file_name.clone(), NameSource::FileName),
    };
    let label = AgentLabel {
        // Nothing printable left of the name: the executable's file name, then a plain word, never nothing.
        name: name.or(file_name).unwrap_or_else(|| "an unnamed program".to_owned()),
        name_source,
        folder: facts
            .exe
            .as_deref()
            .and_then(Path::parent)
            .map(|folder| folder.to_string_lossy().into_owned()),
        signer: match &facts.signature {
            SignatureFact::Trusted { signer } => SignerFact::SignedBy {
                signer: shown(signer).unwrap_or_else(|| "an unnamed signer".to_owned()),
            },
            SignatureFact::OnlyThisMac => SignerFact::SignedOnlyOnThisMac,
            SignatureFact::Unsigned => SignerFact::NotSigned,
        },
        runtime: facts.exe.as_deref().and_then(runtime_of),
        parent: facts.parent.as_deref().and_then(shown),
        client_name: None,
    };
    Some(AgentCall::new(key, label))
}

/// What one connection's peer looked like at accept, shared by every call on it.
#[derive(Debug, Clone)]
pub(crate) struct SocketPeer {
    /// The connecting program passed our own `cmdr`'s code requirement (macOS release builds), or is
    /// the running app's sibling `cmdr-cli` in a dev build.
    pub(crate) peer_is_cmdr: bool,
    pub(crate) level: IdentityLevel,
    /// The agent, or `None` when the kernel couldn't name it.
    pub(crate) agent: Option<Arc<AgentCall>>,
}

impl SocketPeer {
    /// A peer nothing could be learned about.
    pub(crate) fn unknown() -> Self {
        Self {
            peer_is_cmdr: false,
            level: IdentityLevel::Unknown,
            agent: None,
        }
    }

    /// An agent from `facts`.
    pub(crate) fn from_facts(peer_is_cmdr: bool, facts: &AgentFacts) -> Self {
        Self {
            peer_is_cmdr,
            level: facts.level,
            agent: agent_from_facts(facts).map(Arc::new),
        }
    }

    /// What a log line may say in the clear: the level, the agent's id, and the signer and identifier. The path
    /// goes to the log macro through `LogPrivate` ([`log_connected`]).
    pub(crate) fn tokens(&self) -> String {
        let (id, view, identifier, signer) = match &self.agent {
            Some(agent) => (
                agent.id.to_string(),
                agent_view(&agent.key, &agent.label).token(),
                match &agent.key.by {
                    KeyBy::CodeIdentity { identifier, .. } => for_log(identifier),
                    KeyBy::Executable { .. } => "-".to_owned(),
                },
                match &agent.label.signer {
                    SignerFact::SignedBy { signer } => for_log(signer),
                    SignerFact::NotSigned | SignerFact::SignedOnlyOnThisMac => "-".to_owned(),
                },
            ),
            None => ("-".to_owned(), "none", "-".to_owned(), "-".to_owned()),
        };
        format!(
            "agent_id={id}, level={}, view={view}, peer_is_cmdr={}, identifier={identifier}, signer={signer}",
            self.level.token(),
            self.peer_is_cmdr,
        )
    }

    fn path(&self) -> Option<&str> {
        match &self.agent.as_ref()?.key.by {
            KeyBy::Executable { path, .. } => Some(path),
            KeyBy::CodeIdentity { .. } => None,
        }
    }
}

/// Free text from a signature, safe in a `key=value, key=value` log line: only letters, digits, `.`, `-`, and `_`
/// stay (a signer can be a person's name, and an identifier is anyone's to write).
fn for_log(text: &str) -> String {
    let kept: String = text
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .take(64)
        .collect();
    if kept.is_empty() { "-".to_owned() } else { kept }
}

/// The connection's INFO line. The agent's path passes `LogPrivate`, which error reports redact.
pub(crate) fn log_connected(peer: &SocketPeer) {
    let tokens = peer.tokens();
    match peer.path() {
        Some(path) => log::info!(
            target: "mcp::socket",
            "MCP socket: an agent connected ({tokens}, agent={})",
            // allowed-native-text: the executable path the kernel reported, as the OS wrote it
            LogPrivate::file_path(Path::new(path))
        ),
        None => log::info!(target: "mcp::socket", "MCP socket: an agent connected ({tokens}, agent=-)"),
    }
}

/// Whether a peer counts as our own `cmdr`, in a dev build: it's `cmdr-cli` in the running app's own folder.
/// Why: a dev `cmdr-cli` is ad hoc, so it can't pass the release requirement, and without this every dev agent
/// would read as the `cmdr-cli` binary itself and no grant could be tried. `e2e_honored` is
/// `E2E_HONORED`, passed in so a debug test covers the release arm, where this is always `false`.
pub(crate) fn is_dev_sibling(e2e_honored: bool, peer_exe: &Path, own_exe: &Path) -> bool {
    e2e_honored
        && peer_exe.file_stem().is_some_and(|stem| stem == "cmdr-cli")
        && peer_exe.parent().is_some()
        && peer_exe.parent() == own_exe.parent()
}

/// The dev sibling rule against this process's own executable.
pub(crate) fn is_our_dev_sibling(peer_exe: &Path) -> bool {
    std::env::current_exe()
        .ok()
        .is_some_and(|own| is_dev_sibling(crate::tools::policy::E2E_HONORED, peer_exe, &own))
}

/// Notices the peer changing after accept (macOS: an `exec` bumps the audit token; elsewhere:
/// the pinned process is gone). Checked after every read, before `rmcp` sees the bytes.
pub(crate) trait PeerPin: Send + Sync {
    fn still_the_same(&self) -> bool;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts(level: IdentityLevel) -> AgentFacts {
        AgentFacts {
            level,
            exe: Some(PathBuf::from("/Users/test_user_1/tmp/Claude.app/Contents/MacOS/Claude")),
            signature: SignatureFact::Unsigned,
            code: None,
            sealed_name: None,
            parent: Some("zsh".into()),
        }
    }

    fn signed_app() -> AgentFacts {
        AgentFacts {
            level: IdentityLevel::App,
            exe: Some(PathBuf::from("/Applications/Example.app/Contents/MacOS/Example")),
            signature: SignatureFact::Trusted {
                signer: "Example Inc".into(),
            },
            code: Some(CodeFacts {
                identifier: "com.example.agent".into(),
                team: Some("ABCDE12345".into()),
            }),
            sealed_name: Some("Example".into()),
            parent: None,
        }
    }

    fn agent(facts: &AgentFacts) -> AgentCall {
        agent_from_facts(facts).expect("an agent")
    }

    #[test]
    fn a_trusted_signature_is_a_code_identity_and_the_level_is_in_the_key() {
        let app = agent(&signed_app());
        assert_eq!(
            app.key,
            AgentKey {
                level: IdentityLevel::App,
                by: KeyBy::CodeIdentity {
                    identifier: "com.example.agent".into(),
                    team: Some("ABCDE12345".into()),
                },
            }
        );
        // The same signed code started by another process is another agent.
        let from_a_shell = agent(&AgentFacts {
            level: IdentityLevel::CommandLine,
            ..signed_app()
        });
        assert_ne!(app.id, from_a_shell.id);
        assert_eq!(from_a_shell.key.level, IdentityLevel::CommandLine);
        // A new install path doesn't change who it is: the id is identifier plus team.
        let moved = agent(&AgentFacts {
            exe: Some(PathBuf::from(
                "/Users/test_user_1/Applications/Example.app/Contents/MacOS/Example",
            )),
            ..signed_app()
        });
        assert_eq!(app.id, moved.id);
    }

    #[test]
    fn an_ad_hoc_or_unsigned_agent_is_an_executable_key_by_its_path() {
        for signature in [SignatureFact::Unsigned, SignatureFact::OnlyThisMac] {
            let found = agent(&AgentFacts {
                signature,
                ..facts(IdentityLevel::Unknown)
            });
            assert_eq!(
                found.key,
                AgentKey {
                    level: IdentityLevel::Unknown,
                    by: KeyBy::Executable {
                        path: "/Users/test_user_1/tmp/Claude.app/Contents/MacOS/Claude".into(),
                        signer: None,
                    },
                }
            );
        }
    }

    #[test]
    fn a_trusted_executable_without_a_code_identity_keeps_its_signer_in_the_key() {
        // Windows: an Authenticode signer, keyed by path.
        let found = agent(&AgentFacts {
            level: IdentityLevel::App,
            exe: Some(PathBuf::from("/prog/agent.exe")),
            signature: SignatureFact::Trusted {
                signer: "Example Inc".into(),
            },
            code: None,
            sealed_name: None,
            parent: None,
        });
        assert_eq!(
            found.key.by,
            KeyBy::Executable {
                path: "/prog/agent.exe".into(),
                signer: Some("Example Inc".into()),
            }
        );
    }

    #[test]
    fn the_client_name_is_never_part_of_the_key_or_the_id() {
        let base = agent(&signed_app());
        let named = base.with_client_name(Some("Definitely Claude"));
        assert_eq!(base.key, named.key);
        assert_eq!(base.id, named.id);
        assert_eq!(
            named.label.client_name.as_ref().map(ClientName::as_str),
            Some("Definitely Claude")
        );
    }

    #[test]
    fn a_signed_app_is_named_by_its_sealed_bundle_name_with_a_signer_fact() {
        let label = agent(&signed_app()).label;
        assert_eq!(label.name, "Example");
        assert_eq!(label.name_source, NameSource::Sealed);
        assert_eq!(
            label.signer,
            SignerFact::SignedBy {
                signer: "Example Inc".into()
            }
        );
        // No bundle name sealed: the signed identifier.
        let unnamed = agent(&AgentFacts {
            sealed_name: None,
            ..signed_app()
        })
        .label;
        assert_eq!(unnamed.name, "com.example.agent");
        assert_eq!(unnamed.name_source, NameSource::Sealed);
    }

    #[test]
    fn an_ad_hoc_bundle_that_claims_to_be_claude_shows_its_file_name_folder_and_signer_fact() {
        // The `Info.plist` of an unsigned bundle is writable by anyone: even if it says "Claude", a bundle
        // named `Evil` shows as `Evil`, never the plist's word.
        let label = agent(&AgentFacts {
            signature: SignatureFact::OnlyThisMac,
            sealed_name: Some("Claude".into()),
            exe: Some(PathBuf::from("/Users/test_user_1/tmp/Evil.app/Contents/MacOS/Evil")),
            ..facts(IdentityLevel::Unknown)
        })
        .label;
        assert_eq!(label.name, "Evil");
        assert_eq!(label.name_source, NameSource::FileName);
        assert_eq!(
            label.folder.as_deref(),
            Some("/Users/test_user_1/tmp/Evil.app/Contents/MacOS")
        );
        assert_eq!(label.signer, SignerFact::SignedOnlyOnThisMac);
        assert!(!label.name_is_proven());
        let unsigned = agent(&facts(IdentityLevel::Unknown)).label;
        assert_eq!(unsigned.signer, SignerFact::NotSigned);
    }

    #[test]
    fn a_trusted_windows_executables_version_resource_is_still_shown_as_its_file_name() {
        let label = agent(&AgentFacts {
            level: IdentityLevel::App,
            exe: Some(PathBuf::from("/prog/agent.exe")),
            signature: SignatureFact::Trusted {
                signer: "Example Inc".into(),
            },
            code: None,
            sealed_name: Some("Example Agent".into()),
            parent: None,
        })
        .label;
        assert_eq!(
            (label.name.as_str(), label.name_source),
            ("agent.exe", NameSource::FileName)
        );
    }

    #[test]
    fn a_known_runtime_is_a_label_and_the_parent_is_carried() {
        for (exe, runtime) in [
            ("/usr/bin/python3", Some("python3")),
            ("/opt/x/python3.12", Some("python3.12")),
            ("C:/Program Files/nodejs/node.exe", Some("node")),
            ("/bin/zsh", Some("zsh")),
            ("/Applications/Claude.app/Contents/MacOS/Claude", None),
            ("/usr/local/bin/pythonista", None),
        ] {
            let label = agent(&AgentFacts {
                exe: Some(PathBuf::from(exe)),
                ..facts(IdentityLevel::CommandLine)
            })
            .label;
            assert_eq!(label.runtime.as_deref(), runtime, "{exe}");
            assert_eq!(label.parent.as_deref(), Some("zsh"));
        }
    }

    #[test]
    fn log_text_from_a_signature_cannot_forge_a_field() {
        assert_eq!(for_log("Eve, level=app\nagent_id=x"), "Eve__level_app_agent_id_x");
        assert_eq!(for_log(""), "-");
    }

    #[cfg(unix)]
    #[test]
    fn paths_that_differ_only_in_non_text_bytes_are_two_keys() {
        use std::os::unix::ffi::OsStrExt;
        let path = |bytes: &[u8]| AgentFacts {
            exe: Some(PathBuf::from(std::ffi::OsStr::from_bytes(bytes))),
            ..facts(IdentityLevel::Unknown)
        };
        let (a, b) = (agent(&path(b"/tmp/a\xff")), agent(&path(b"/tmp/a\xfe")));
        assert_ne!(a.id, b.id);
    }

    #[test]
    fn nothing_to_key_on_means_no_agent() {
        assert!(
            agent_from_facts(&AgentFacts {
                exe: None,
                ..facts(IdentityLevel::Unknown)
            })
            .is_none()
        );
        assert!(SocketPeer::unknown().agent.is_none());
    }

    #[test]
    fn a_shown_name_drops_control_and_invisible_characters() {
        let label = agent(&AgentFacts {
            exe: Some(PathBuf::from("/tmp/Cl\u{202E}aude\u{7}")),
            ..facts(IdentityLevel::Unknown)
        })
        .label;
        assert_eq!(label.name, "Claude");
    }

    #[test]
    fn the_connect_line_carries_the_id_and_level_and_keeps_the_path_out() {
        let peer = SocketPeer::from_facts(true, &facts(IdentityLevel::CommandLine));
        let line = peer.tokens();
        let id = peer.agent.as_ref().expect("agent").id.to_string();
        assert!(
            line.contains(&format!("agent_id={id}")) && line.contains("level=commandLine"),
            "{line}"
        );
        assert!(
            !line.contains("Claude.app"),
            "the path stays out of the clear text: {line}"
        );
        assert!(SocketPeer::unknown().tokens().contains("level=unknown"));
    }

    #[test]
    fn the_dev_sibling_rule_matches_only_a_neighbour_named_cmdr_cli() {
        let own = Path::new("/work/target/debug/cmdr");
        assert!(is_dev_sibling(true, Path::new("/work/target/debug/cmdr-cli"), own));
        assert!(is_dev_sibling(true, Path::new("/work/target/debug/cmdr-cli.exe"), own));
        assert!(
            !is_dev_sibling(true, Path::new("/work/target/debug/other"), own),
            "another name"
        );
        assert!(!is_dev_sibling(true, Path::new("/tmp/cmdr-cli"), own), "another folder");
        assert!(
            !is_dev_sibling(true, Path::new("/work/target/debug/x/cmdr-cli"), own),
            "a deeper folder"
        );
    }

    #[test]
    fn the_dev_sibling_rule_never_matches_in_a_release_build() {
        let own = Path::new("/work/target/debug/cmdr");
        assert!(!is_dev_sibling(false, Path::new("/work/target/debug/cmdr-cli"), own));
    }
}
