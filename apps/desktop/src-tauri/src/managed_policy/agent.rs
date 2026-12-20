//! What the organization says about agent access (§ 11 of `docs/specs/agent-grants-plan.md`): the five
//! `Disable…Agent…` / `AllowedAgentGrantPlaces` keys as typed answers. Each key has its own field and
//! its own method, so dropping one key is deleting one field, one method, one parse line, and its rows
//! in `keys.rs`, plus `locked.rs` and the public mirror where the key has them (only
//! `DisableAgentAccess` does so far).

/// A row of the agent permission dialog an organization may allow, by the token its list value uses
/// (`AllowedAgentGrantPlaces`). The same row tokens as the grants' places.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AgentGrantPlace {
    Home,
    Desktop,
    Documents,
    Downloads,
    Media,
    Cloud,
    ExternalDrives,
    NetworkShares,
    SavedServers,
    Devices,
    PickedFolders,
}

impl AgentGrantPlace {
    pub const ALL: [Self; 11] = [
        Self::Home,
        Self::Desktop,
        Self::Documents,
        Self::Downloads,
        Self::Media,
        Self::Cloud,
        Self::ExternalDrives,
        Self::NetworkShares,
        Self::SavedServers,
        Self::Devices,
        Self::PickedFolders,
    ];

    /// The token an admin writes in the list.
    pub const fn token(self) -> &'static str {
        match self {
            Self::Home => "home",
            Self::Desktop => "desktop",
            Self::Documents => "documents",
            Self::Downloads => "downloads",
            Self::Media => "media",
            Self::Cloud => "cloud",
            Self::ExternalDrives => "externalDrives",
            Self::NetworkShares => "networkShares",
            Self::SavedServers => "savedServers",
            Self::Devices => "devices",
            Self::PickedFolders => "pickedFolders",
        }
    }

    /// Reads a token, trimmed and case-insensitive. `None` for anything else.
    pub fn from_token(text: &str) -> Option<Self> {
        let text = text.trim();
        Self::ALL
            .into_iter()
            .find(|place| place.token().eq_ignore_ascii_case(text))
    }
}

/// The agent keys as parsed. `Default` is no restriction.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AgentPolicy {
    /// `DisableAgentAccess`.
    pub(super) access_disabled: bool,
    /// `DisableAgentGrants`.
    pub(super) grants_disabled: bool,
    /// `DisableAgentGrantContents`.
    pub(super) grant_contents_disabled: bool,
    /// `DisableAgentGrantDefaults`.
    pub(super) grant_defaults_disabled: bool,
    /// `AllowedAgentGrantPlaces`. `None`: the key is absent. `Some(empty)`: no row allowed.
    pub(super) allowed_places: Option<Vec<AgentGrantPlace>>,
}

impl AgentPolicy {
    /// No agent socket at all; the `agents.enabled` switch is locked off.
    pub fn access_off(&self) -> bool {
        self.access_disabled
    }

    /// No standing grants and no requests: agents work under the un-granted rule, and stored grants
    /// stay dormant.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "read by the grant book and dialog (G1, G6a, G6b), which land after this"
        )
    )]
    pub fn grants_off(&self) -> bool {
        self.grants_disabled
    }

    /// No grant reads contents: the "contents" row shows locked off.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "read by the grant book and dialog (G1, G6a, G6b), which land after this"
        )
    )]
    pub fn contents_off(&self) -> bool {
        self.grant_contents_disabled
    }

    /// Every row starts unticked for every agent.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "read by the grant book and dialog (G1, G6a, G6b), which land after this"
        )
    )]
    pub fn defaults_off(&self) -> bool {
        self.grant_defaults_disabled
    }

    /// The rows an organization allows. `None`: every row. A row outside the list shows locked off,
    /// and a live grant is clamped at use.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "read by the grant book and dialog (G1, G6a, G6b), which land after this"
        )
    )]
    pub fn allowed_places(&self) -> Option<&[AgentGrantPlace]> {
        self.allowed_places.as_deref()
    }

    /// Whether `place` may be granted at all.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "read by the grant book and dialog (G1, G6a, G6b), which land after this"
        )
    )]
    pub fn place_allowed(&self, place: AgentGrantPlace) -> bool {
        !self.grants_disabled && self.allowed_places().is_none_or(|allowed| allowed.contains(&place))
    }
}
