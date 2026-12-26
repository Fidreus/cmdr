//! What the app's assistant cells (`apps/desktop/src-tauri/src/agent_cells/`) and its test binary reach that a build
//! of the app doesn't. Compiled only with the `testing` feature, which the app turns on through a dev-dependency.

use std::sync::OnceLock;

use crate::from_app::FromApp;

/// The app's own answers, for a test binary, which runs no launch.
static ANSWERS: OnceLock<fn() -> FromApp> = OnceLock::new();

/// Has the first question the assistant asks the app get `answers`. Called before any test runs.
pub fn answer_with(answers: fn() -> FromApp) {
    let _ = ANSWERS.set(answers);
}

/// The answers handed over, if any were.
pub(crate) fn answers() -> Option<fn() -> FromApp> {
    ANSWERS.get().copied()
}

/// Opens `main.db` the way a launch does: an unreadable one is set aside.
///
/// # Errors
///
/// What the store refused.
pub fn open_main_db(path: &std::path::Path) -> Result<cmdr_main_db::AgentStore, cmdr_main_db::AgentStoreError> {
    crate::store::open_main_db(path)
}

/// Whole scripted turns: a model that says what a cell wrote for it, over a store of its own.
pub mod turns {
    pub use crate::chat::runtime::test_support::*;
}

/// The scripted model, for a caller of the seam that isn't a chat.
pub mod fake {
    pub use crate::llm::fake::{FakeAgentLlm, Hold, Pace, ScriptedTurn};
}

/// A chat's system string, as every turn sends it.
pub fn system_prompt() -> std::borrow::Cow<'static, str> {
    crate::chat::system_prompt::system_prompt()
}

/// A tool's answer as the prompt carries it, `None` when it goes out whole.
pub fn compact(call: &crate::llm::types::AgentToolCall, content: &serde_json::Value) -> Option<serde_json::Value> {
    crate::compact::compact(call, content)
}

/// What preflight makes of a group's sources.
pub mod preflight {
    use cmdr_fs::app_path::AppPathBuf;
    use cmdr_fs::volume::Volume;

    use crate::suggestion_answers::bridge::{self, NothingLeft};

    /// Why no source of the batch can run, `None` while one can.
    pub async fn nothing_left(volume: &dyn Volume, sources: &[AppPathBuf]) -> Option<NothingLeft> {
        bridge::capture_expected_sources(volume, sources).await.nothing_left()
    }
}

/// The wake loop's channel, where the app's tap ends, and the inbox behind it.
pub mod wake {
    use std::sync::mpsc::Receiver;

    pub use crate::wake::channel::{FolderActivity, WakeMessage};
    pub use crate::wake::inbox::Inbox;
    pub use crate::wake::interest::{DEFAULT_HOT_DELAY, FolderImportance, MAX_WARM_DELAY};
    pub use crate::wake::readiness::WakeReadiness;

    /// How coarsely the app floors the tap's batch instants.
    pub const WAKE_WINDOW: std::time::Duration = crate::wake::WAKE_WINDOW;

    /// The receiving end, handed out once per process.
    pub fn take_receiver() -> Option<Receiver<WakeMessage>> {
        crate::wake::channel::take_receiver()
    }
}
