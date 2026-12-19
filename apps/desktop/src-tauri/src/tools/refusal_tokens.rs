//! Every refusal token the agent door speaks, once: [`ALL`] is the list, and each constant's doc is
//! the token's one meaning, wherever it rides.
//!
//! A token means one thing across every door and every tool (`docs/specs/typed-core-plan.md`
//! § 1). Where it rides today is in its doc: most are `data.refusal`; the rest are `data.reason`
//! or `data.outcome` and move to `data.refusal` in TC1b. The cell below checks that [`ALL`] is
//! sorted and unique, and that every token a typed set produces is listed: [`policy::Refusal`],
//! the path door's, the ask gate's, and the crate's own typed tools'.

/// One refusal token, as it rides the wire.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(transparent)]
pub(crate) struct RefusalToken(&'static str);

impl RefusalToken {
    /// The token's wire spelling.
    pub(crate) const fn as_str(self) -> &'static str {
        self.0
    }

    /// The listed token spelled `wire`, for a token the window relayed (a round trip's answer, a
    /// dialog's refusal), or [`SOMETHING_ELSE`] when the window sent one this list doesn't know:
    /// an unknown spelling never reaches a model as a token that means nothing.
    pub(crate) fn from_wire(wire: &str) -> Self {
        ALL.iter()
            .copied()
            .find(|token| token.as_str() == wire)
            .unwrap_or(SOMETHING_ELSE)
    }
}

impl PartialEq<&str> for RefusalToken {
    fn eq(&self, other: &&str) -> bool {
        self.0 == *other
    }
}

impl std::fmt::Display for RefusalToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}

/// `dialogOpen` (rides `data.refusal`): A dialog is open, so nothing new can start; `blockingDialog` names it.
pub(crate) const DIALOG_OPEN: RefusalToken = RefusalToken("dialogOpen");

/// `invalidSpec` (rides `data.refusal`): The text of a spec (a search pattern, a rename plan) doesn't parse; its `message` says where.
pub(crate) const INVALID_SPEC: RefusalToken = RefusalToken("invalidSpec");

/// `somethingElse` (rides `data.refusal`): The window refused with a token this list doesn't know.
pub(crate) const SOMETHING_ELSE: RefusalToken = RefusalToken("somethingElse");

/// `ambiguousVolumeName` (rides `data.refusal`): A volume name matches more than one volume; `matchingVolumeIds` lists them.
pub(crate) const AMBIGUOUS_VOLUME_NAME: RefusalToken = RefusalToken("ambiguousVolumeName");

/// `alreadyEditing` (rides `data.refusal` today): A rename editor is already open on the item.
pub(crate) const ALREADY_EDITING: RefusalToken = RefusalToken("alreadyEditing");

/// `alreadyRolledBack` (rides `data.refusal` today): The operation was fully reversed already, so there's nothing to undo.
pub(crate) const ALREADY_ROLLED_BACK: RefusalToken = RefusalToken("alreadyRolledBack");

/// `alreadyRollingBack` (rides `data.refusal` today): The operation is being rolled back right now.
pub(crate) const ALREADY_ROLLING_BACK: RefusalToken = RefusalToken("alreadyRollingBack");

/// `ambiguousName` (rides `data.reason` today): A name shown with U+FFFD placeholders matches more than one real name, so the text can't say which is meant.
pub(crate) const AMBIGUOUS_NAME: RefusalToken = RefusalToken("ambiguousName");

/// `busy` (rides `data.outcome` today): An eject was refused because the volume is in use.
pub(crate) const BUSY: RefusalToken = RefusalToken("busy");

/// `cancelled` (rides `data.refusal` today): Stop took the question or the call down before a person answered.
pub(crate) const CANCELLED: RefusalToken = RefusalToken("cancelled");

/// `cantReverse` (rides `data.refusal` today): The operation's changes can't be reversed.
pub(crate) const CANT_REVERSE: RefusalToken = RefusalToken("cantReverse");

/// `changedWhileAsking` (rides `data.refusal` today): What a person said yes to no longer describes what's there, so nothing ran.
pub(crate) const CHANGED_WHILE_ASKING: RefusalToken = RefusalToken("changedWhileAsking");

/// `cloudAiNotAllowed` (rides `data.reason` today): Cloud AI is off in the settings, and only a person can switch it on.
pub(crate) const CLOUD_AI_NOT_ALLOWED: RefusalToken = RefusalToken("cloudAiNotAllowed");

/// `declined` (rides `data.refusal` today): The person said no.
pub(crate) const DECLINED: RefusalToken = RefusalToken("declined");

/// `devOnly` (rides `data.refusal` today): The tool never runs for the agent: a person answers it in Cmdr.
pub(crate) const DEV_ONLY: RefusalToken = RefusalToken("devOnly");

/// `deviceDisconnectRefused` (rides `data.outcome` today): An eject: the device wouldn't disconnect.
pub(crate) const DEVICE_DISCONNECT_REFUSED: RefusalToken = RefusalToken("deviceDisconnectRefused");

/// `different_container` (rides `data.outcome` today): `unlock`: the password prompt that's up asks about another archive than the one named.
pub(crate) const DIFFERENT_CONTAINER: RefusalToken = RefusalToken("different_container");

/// `directModeOff` (rides `data.reason` today): An outside client needs direct mode for this tool.
pub(crate) const DIRECT_MODE_OFF: RefusalToken = RefusalToken("directModeOff");

/// `expired` (rides `data.refusal` today): Nobody answered the question in time.
pub(crate) const EXPIRED: RefusalToken = RefusalToken("expired");

/// `folderStalled` (rides `data.reason` today): A pane's folder stopped answering mid-read.
pub(crate) const FOLDER_STALLED: RefusalToken = RefusalToken("folderStalled");

/// `heldBeforeEject` (rides `data.outcome` today): An eject: something holds the volume open.
pub(crate) const HELD_BEFORE_EJECT: RefusalToken = RefusalToken("heldBeforeEject");

/// `invalidParams` (rides `data.refusal`, from the typed job tools): A typed tool's request didn't decode, or a check past decoding failed. `field`, `got` (absent when the field was), and `takes` say which and what it takes; the model gets the tool's schema back.
pub(crate) const INVALID_PARAMS: RefusalToken = RefusalToken("invalidParams");

/// `invalidValue` (rides `data.refusal` today): A setting's value isn't one the setting takes.
pub(crate) const INVALID_VALUE: RefusalToken = RefusalToken("invalidValue");

/// `isARollback` (rides `data.refusal` today): The operation is itself a rollback, and a rollback is never rolled back.
pub(crate) const IS_A_ROLLBACK: RefusalToken = RefusalToken("isARollback");

/// `managedByOrganization` (rides `data.refusal` today): The organization's policy sets this setting, so nobody can change it here. (Also rides `data.reason` from `set_setting`'s direct path.)
pub(crate) const MANAGED_BY_ORGANIZATION: RefusalToken = RefusalToken("managedByOrganization");

/// `nameNotJoinable` (rides `data.reason` today): A proposed rename's name can't be joined to its folder.
pub(crate) const NAME_NOT_JOINABLE: RefusalToken = RefusalToken("nameNotJoinable");

/// `nameRefused` (rides `data.refusal` today): A dialog took the confirm but refused the name, and stays open.
pub(crate) const NAME_REFUSED: RefusalToken = RefusalToken("nameRefused");

/// `needsAdministrator` (rides `data.outcome` today): An eject needs an administrator's password.
pub(crate) const NEEDS_ADMINISTRATOR: RefusalToken = RefusalToken("needsAdministrator");

/// `needsMoveDialog` (rides `data.refusal` today): The rename copies too much to start unasked, so it moved on to the Move dialog.
pub(crate) const NEEDS_MOVE_DIALOG: RefusalToken = RefusalToken("needsMoveDialog");

/// `noSelection` (rides `data.refusal` today): The tool acts on a pane's selection, and the pane has none.
pub(crate) const NO_SELECTION: RefusalToken = RefusalToken("noSelection");

/// `noWindow` (rides `data.refusal` today): Cmdr has no window to ask in or act on right now.
pub(crate) const NO_WINDOW: RefusalToken = RefusalToken("noWindow");

/// `no_password_prompt` (rides `data.outcome` today): `unlock`: no password prompt is up.
pub(crate) const NO_PASSWORD_PROMPT: RefusalToken = RefusalToken("no_password_prompt");

/// `no_pending_conflict` (rides `data.outcome` today): `resolve_conflict`: the operation isn't waiting on a name clash.
pub(crate) const NO_PENDING_CONFLICT: RefusalToken = RefusalToken("no_pending_conflict");

/// `no_quit_pending` (rides `data.outcome` today): `quit`: no quit is waiting to be confirmed.
pub(crate) const NO_QUIT_PENDING: RefusalToken = RefusalToken("no_quit_pending");

/// `notAnSmbVolume` (rides `data.outcome` today): An eject: the volume isn't an SMB share.
pub(crate) const NOT_AN_SMB_VOLUME: RefusalToken = RefusalToken("notAnSmbVolume");

/// `notAsking` (rides `data.refusal`, from `queue` and `queue_move_locked`): An answer to a question the operation isn't asking; `question` is `sourcesGone` or `lockedSources`.
pub(crate) const NOT_ASKING: RefusalToken = RefusalToken("notAsking");

/// `notControllable` (rides `data.refusal`, from `queue` and `queue_move_locked`): The id isn't a queued, running, or paused operation (it may be journaled or a retained failure).
pub(crate) const NOT_CONTROLLABLE: RefusalToken = RefusalToken("notControllable");

/// `notEjectable` (rides `data.outcome` today): An eject: the volume can't be ejected.
pub(crate) const NOT_EJECTABLE: RefusalToken = RefusalToken("notEjectable");

/// `notPaused` (rides `data.refusal`, from `queue`): `resume` found an operation that isn't paused (queued, or already over).
pub(crate) const NOT_PAUSED: RefusalToken = RefusalToken("notPaused");

/// `notResponding` (rides `data.outcome` today): An eject: the volume stopped responding.
pub(crate) const NOT_RESPONDING: RefusalToken = RefusalToken("notResponding");

/// `notRollbackable` (rides `data.refusal` today): The operation can't be rolled back (its detail says why).
pub(crate) const NOT_ROLLBACKABLE: RefusalToken = RefusalToken("notRollbackable");

/// `notRunning` (rides `data.refusal`, from `queue`): `pause` found an operation that isn't running (queued, or already over).
pub(crate) const NOT_RUNNING: RefusalToken = RefusalToken("notRunning");

/// `notSettableOverMcp` (rides `data.refusal` today): The setting can't be changed through the agent door.
pub(crate) const NOT_SETTABLE_OVER_MCP: RefusalToken = RefusalToken("notSettableOverMcp");

/// `notStarted` (rides `data.refusal` today): A dialog took the confirm but started nothing, and stays open.
pub(crate) const NOT_STARTED: RefusalToken = RefusalToken("notStarted");

/// `not_locked` (rides `data.outcome` today): `unlock`: the archive isn't locked.
pub(crate) const NOT_LOCKED: RefusalToken = RefusalToken("not_locked");

/// `nothingReady` (rides `data.reason` today): A proposal has no rename that's ready.
pub(crate) const NOTHING_READY: RefusalToken = RefusalToken("nothingReady");

/// `onboardingNeedsPerson` (rides `data.refusal` today): The onboarding wizard holds the AI setup, so a person opens it themselves.
pub(crate) const ONBOARDING_NEEDS_PERSON: RefusalToken = RefusalToken("onboardingNeedsPerson");

/// `onlyOffOverMcp` (rides `data.refusal` today): The setting can only be switched off through the agent door.
pub(crate) const ONLY_OFF_OVER_MCP: RefusalToken = RefusalToken("onlyOffOverMcp");

/// `onlyTab` (rides `data.reason` today): `tab move`: the pane's only tab stays.
pub(crate) const ONLY_TAB: RefusalToken = RefusalToken("onlyTab");

/// `osDeclined` (rides `data.outcome` today): An eject: the OS declined.
pub(crate) const OS_DECLINED: RefusalToken = RefusalToken("osDeclined");

/// `pathEmpty` (rides `data.reason` today): A path field was empty.
pub(crate) const PATH_EMPTY: RefusalToken = RefusalToken("pathEmpty");

/// `pathLeadsOffVolume` (rides `data.reason` today): A write's place leads through a link onto another volume.
pub(crate) const PATH_LEADS_OFF_VOLUME: RefusalToken = RefusalToken("pathLeadsOffVolume");

/// `pathNotAPath` (rides `data.reason` today): A path field's text names no place.
pub(crate) const PATH_NOT_A_PATH: RefusalToken = RefusalToken("pathNotAPath");

/// `pathOffRoot` (rides `data.reason` today): A `..` climbs above its volume's root.
pub(crate) const PATH_OFF_ROOT: RefusalToken = RefusalToken("pathOffRoot");

/// `pathRelative` (rides `data.reason` today): A relative path with no folder to start from.
pub(crate) const PATH_RELATIVE: RefusalToken = RefusalToken("pathRelative");

/// `pathUnanswered` (rides `data.reason` today): The volume couldn't say where a `..` leads.
pub(crate) const PATH_UNANSWERED: RefusalToken = RefusalToken("pathUnanswered");

/// `permanentDelete` (rides `data.refusal` today): A delete dialog would delete permanently, which never runs in the background.
pub(crate) const PERMANENT_DELETE: RefusalToken = RefusalToken("permanentDelete");

/// `protected` (rides `data.refusal` today): The text holds something Cmdr never hands to AI tools (its `reason` names the kind).
pub(crate) const PROTECTED: RefusalToken = RefusalToken("protected");

/// `refusedInBackground` (rides `data.refusal` today): The tool runs only when a person asked for the turn, and Cmdr started this one.
pub(crate) const REFUSED_IN_BACKGROUND: RefusalToken = RefusalToken("refusedInBackground");

/// `remoteNotConnected` (rides `data.outcome` today): An eject: the remote isn't connected.
pub(crate) const REMOTE_NOT_CONNECTED: RefusalToken = RefusalToken("remoteNotConnected");

/// `selection` (rides `data.refusal` today): A rollback's item selection can't run (its detail says why).
pub(crate) const SELECTION: RefusalToken = RefusalToken("selection");

/// `setByTheme` (rides `data.refusal` today): The theme sets this setting.
pub(crate) const SET_BY_THEME: RefusalToken = RefusalToken("setByTheme");

/// `settledMeanwhile` (rides `data.refusal`, from `queue` and `queue_move_locked`): The operation settled before the answer arrived.
pub(crate) const SETTLED_MEANWHILE: RefusalToken = RefusalToken("settledMeanwhile");

/// `stale_answer` (rides `data.outcome` today): `resolve_conflict`: the operation moved past that clash.
pub(crate) const STALE_ANSWER: RefusalToken = RefusalToken("stale_answer");

/// `tabLimitReached` (rides `data.reason` today): `tab move`: the target pane is at its tab limit.
pub(crate) const TAB_LIMIT_REACHED: RefusalToken = RefusalToken("tabLimitReached");

/// `tabNotFound` (rides `data.reason` today): `tab move`: the tab is gone.
pub(crate) const TAB_NOT_FOUND: RefusalToken = RefusalToken("tabNotFound");

/// `tabPinned` (rides `data.reason` today): `tab move`: a pinned tab doesn't move.
pub(crate) const TAB_PINNED: RefusalToken = RefusalToken("tabPinned");

/// `timedOut` (rides `data.outcome` today): An eject: the volume didn't answer in time.
pub(crate) const TIMED_OUT_EJECT: RefusalToken = RefusalToken("timedOut");

/// `timed_out` (rides `data.outcome` today): `unlock`: the password check ran out of time.
pub(crate) const TIMED_OUT: RefusalToken = RefusalToken("timed_out");

/// `tooMany` (rides `data.reason` today): A proposal has more renames than the cap.
pub(crate) const TOO_MANY: RefusalToken = RefusalToken("tooMany");

/// `unavailable` (rides `data.refusal`, from the typed job tools): This host didn't supply what the tool reads; `seam` names it.
pub(crate) const UNAVAILABLE: RefusalToken = RefusalToken("unavailable");

/// `unexpected` (rides `data.outcome` today): An eject: something the OS didn't explain.
pub(crate) const UNEXPECTED: RefusalToken = RefusalToken("unexpected");

/// `unknownOperation` (rides `data.refusal` today): No operation with this id in the journal (rollback's engine spelling, which `operations_get` shares, riding `data.refusal` from both). `resolve_conflict`'s snake_case twin means "not live".
pub(crate) const UNKNOWN_OPERATION: RefusalToken = RefusalToken("unknownOperation");

/// `unknownResource` (rides `data.reason` today): `read_resource` got a `cmdr://` URI it doesn't know.
pub(crate) const UNKNOWN_RESOURCE: RefusalToken = RefusalToken("unknownResource");

/// `unknownSetting` (rides `data.refusal` today): No setting has this id.
pub(crate) const UNKNOWN_SETTING: RefusalToken = RefusalToken("unknownSetting");

/// `unknown_operation` (rides `data.outcome` today): `resolve_conflict`: the id isn't a queued, running, or paused operation.
pub(crate) const UNKNOWN_OPERATION_NOT_LIVE: RefusalToken = RefusalToken("unknown_operation");

/// `unmountRefused` (rides `data.outcome` today): An eject: the unmount was refused.
pub(crate) const UNMOUNT_REFUSED: RefusalToken = RefusalToken("unmountRefused");

/// `unreachable` (rides `data.outcome` today): `unlock`: the archive couldn't be reached.
pub(crate) const UNREACHABLE: RefusalToken = RefusalToken("unreachable");

/// `volumeNotFound` (rides `data.outcome` today): An eject: no such volume.
pub(crate) const VOLUME_NOT_FOUND: RefusalToken = RefusalToken("volumeNotFound");

/// `volumeUnavailable` (rides `data.refusal` today): A volume the rollback needs isn't connected.
pub(crate) const VOLUME_UNAVAILABLE: RefusalToken = RefusalToken("volumeUnavailable");

/// `windowSilent` (rides `data.reason` today): The window didn't answer in time.
pub(crate) const WINDOW_SILENT: RefusalToken = RefusalToken("windowSilent");

/// Every token, sorted by spelling.
pub(crate) const ALL: &[RefusalToken] = &[
    ALREADY_EDITING,
    ALREADY_ROLLED_BACK,
    ALREADY_ROLLING_BACK,
    AMBIGUOUS_NAME,
    AMBIGUOUS_VOLUME_NAME,
    BUSY,
    CANCELLED,
    CANT_REVERSE,
    CHANGED_WHILE_ASKING,
    CLOUD_AI_NOT_ALLOWED,
    DECLINED,
    DEV_ONLY,
    DEVICE_DISCONNECT_REFUSED,
    DIALOG_OPEN,
    DIFFERENT_CONTAINER,
    DIRECT_MODE_OFF,
    EXPIRED,
    FOLDER_STALLED,
    HELD_BEFORE_EJECT,
    INVALID_PARAMS,
    INVALID_SPEC,
    INVALID_VALUE,
    IS_A_ROLLBACK,
    MANAGED_BY_ORGANIZATION,
    NAME_NOT_JOINABLE,
    NAME_REFUSED,
    NEEDS_ADMINISTRATOR,
    NEEDS_MOVE_DIALOG,
    NO_SELECTION,
    NO_WINDOW,
    NO_PASSWORD_PROMPT,
    NO_PENDING_CONFLICT,
    NO_QUIT_PENDING,
    NOT_AN_SMB_VOLUME,
    NOT_ASKING,
    NOT_CONTROLLABLE,
    NOT_EJECTABLE,
    NOT_PAUSED,
    NOT_RESPONDING,
    NOT_ROLLBACKABLE,
    NOT_RUNNING,
    NOT_SETTABLE_OVER_MCP,
    NOT_STARTED,
    NOT_LOCKED,
    NOTHING_READY,
    ONBOARDING_NEEDS_PERSON,
    ONLY_OFF_OVER_MCP,
    ONLY_TAB,
    OS_DECLINED,
    PATH_EMPTY,
    PATH_LEADS_OFF_VOLUME,
    PATH_NOT_A_PATH,
    PATH_OFF_ROOT,
    PATH_RELATIVE,
    PATH_UNANSWERED,
    PERMANENT_DELETE,
    PROTECTED,
    REFUSED_IN_BACKGROUND,
    REMOTE_NOT_CONNECTED,
    SELECTION,
    SET_BY_THEME,
    SETTLED_MEANWHILE,
    SOMETHING_ELSE,
    STALE_ANSWER,
    TAB_LIMIT_REACHED,
    TAB_NOT_FOUND,
    TAB_PINNED,
    TIMED_OUT_EJECT,
    TIMED_OUT,
    TOO_MANY,
    UNAVAILABLE,
    UNEXPECTED,
    UNKNOWN_OPERATION,
    UNKNOWN_RESOURCE,
    UNKNOWN_SETTING,
    UNKNOWN_OPERATION_NOT_LIVE,
    UNMOUNT_REFUSED,
    UNREACHABLE,
    VOLUME_NOT_FOUND,
    VOLUME_UNAVAILABLE,
    WINDOW_SILENT,
];

#[cfg(test)]
mod tests;
