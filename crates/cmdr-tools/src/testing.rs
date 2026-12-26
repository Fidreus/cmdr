//! What the app's tool cells (`apps/desktop/src-tauri/src/tool_cells/`) and its test binary reach that a build of the
//! app doesn't. Compiled only with the `testing` feature, which the app turns on through a dev-dependency.
//!
//! The modules mirror the crate's own, so a cell names a thing by the path it has here.

use std::sync::OnceLock;

use crate::from_app::FromApp;

pub use crate::*;

/// The app's own answers, for a test binary, which runs no launch.
static ANSWERS: OnceLock<fn() -> FromApp> = OnceLock::new();

/// Has the first tool that asks for the app get `answers`. Called before any test runs.
pub fn answer_with(answers: fn() -> FromApp) {
    let _ = ANSWERS.set(answers);
}

/// The answers handed over, if any were.
pub(crate) fn answers() -> Option<fn() -> FromApp> {
    ANSWERS.get().copied()
}

pub mod actions {
    pub use crate::actions::*;
    pub mod async_tools {
        pub use crate::actions::async_tools::*;
    }
    pub mod image_facts {
        pub use crate::actions::image_facts::*;
    }
    pub mod image_look {
        pub use crate::actions::image_look::*;
    }
    pub mod compare {
        pub use crate::actions::compare::*;
    }
    pub mod file_ops {
        pub use crate::actions::file_ops::*;
    }
    pub mod find_copies {
        pub use crate::actions::find_copies::*;
        pub mod answer {
            pub use crate::actions::find_copies::answer::*;
        }
        pub mod distinct {
            pub use crate::actions::find_copies::distinct::*;
        }
    }
    pub mod multi_rename {
        pub use crate::actions::multi_rename::*;
        pub mod granted {
            pub use crate::actions::multi_rename::granted::*;
        }
    }
    pub mod same_file {
        pub use crate::actions::same_file::*;
    }
    pub mod sync {
        pub use crate::actions::sync::*;
    }
}

/// What only the tools' own dispatch may do to a call, for a cell that runs one of its steps by hand: in a shipped
/// build, no code outside this crate can say a person agreed.
pub trait DispatchSteps: Sized {
    /// The same call, with what a person agreed to.
    fn having_asked(self, asked: Option<ask::AskFacts>) -> Self;
    /// The same call, held to the pane it was judged on.
    fn holding(self, held: Option<crate::policy::HeldPane>) -> Self;
    /// Whether the pane is still where it was judged.
    ///
    /// # Errors
    ///
    /// `paneMoved`.
    fn refuse_if_the_pane_moved(&self, folder: &str, paths: &[String]) -> Result<(), ToolError>;
}

impl DispatchSteps for ToolCtx {
    fn having_asked(self, asked: Option<ask::AskFacts>) -> Self {
        ToolCtx::having_asked(self, asked)
    }

    fn holding(self, held: Option<crate::policy::HeldPane>) -> Self {
        ToolCtx::holding(self, held)
    }

    fn refuse_if_the_pane_moved(&self, folder: &str, paths: &[String]) -> Result<(), ToolError> {
        ToolCtx::refuse_if_the_pane_moved(self, folder, paths)
    }
}

pub mod ask {
    use std::future::Future;

    use cmdr_operation_log::types::Initiator;
    use tauri::{AppHandle, Runtime};
    use tokio_util::sync::CancellationToken;

    pub use crate::ask::*;

    /// Runs a tool's plan and, when it says so, the question.
    ///
    /// # Errors
    ///
    /// What the plan refused, or how the question ended without a yes.
    pub async fn gate<R, Plan, Planned>(
        app: &AppHandle<R>,
        started_by: Initiator,
        cancel: &CancellationToken,
        plan: Plan,
    ) -> Result<Option<AskFacts>, crate::ToolError>
    where
        R: Runtime,
        Plan: Fn() -> Planned,
        Planned: Future<Output = AskPlan>,
    {
        crate::ask::gate(app, started_by, cancel, plan).await
    }
}
pub mod policy {
    pub use crate::policy::*;

    /// Tells the security log of an outside client's read.
    pub fn note_content_read(caller: Caller, name: &str, access: crate::Access) {
        crate::policy::note_content_read(caller, name, access);
    }
}
pub mod sensitive {
    pub use crate::sensitive::never::AppNeverGrantable;
    pub use crate::sensitive::*;
}
pub mod agent_path {
    pub use crate::agent_path::*;

    /// The path fields of a tool's params.
    pub fn fields(tool: &str) -> &'static [Field] {
        crate::agent_path::fields(tool)
    }

    pub mod scoped {
        pub use crate::agent_path::scoped::*;
    }
}
pub mod ask_plans {
    pub use crate::ask_plans::*;
}
pub mod granted {
    pub use crate::granted::*;
    pub mod window {
        pub use crate::granted::window::*;
    }
}
pub mod hosted {
    use std::sync::Arc;

    use cmdr_agent_tools::{CallCtx, Host};
    use tauri::{AppHandle, Runtime};

    pub use crate::hosted::*;

    /// A call as the path-addressed tools see it.
    pub fn call_ctx(ctx: &crate::ToolCtx) -> CallCtx {
        crate::hosted::call_ctx(ctx)
    }

    pub mod content_gate {
        pub use crate::hosted::content_gate::*;
    }

    /// The host an app's tools run on.
    pub fn host<R: Runtime>(app: &AppHandle<R>) -> Arc<Host> {
        crate::hosted::host(app)
    }

    pub mod index_reads {
        pub use crate::hosted::index_reads::*;
    }
    pub mod operation_credit {
        pub use crate::hosted::operation_credit::*;
    }
    pub mod settled_ops {
        pub use crate::hosted::settled_ops::*;
    }
}
pub mod read {
    pub use crate::read::*;
    pub mod inspect {
        pub use crate::read::inspect::*;
        pub mod archive {
            pub use crate::read::inspect::archive::*;
        }
        pub mod archive_entries {
            pub use crate::read::inspect::archive_entries::*;
        }
        pub mod exif {
            pub use crate::read::inspect::exif::*;
        }
        pub mod find {
            pub use crate::read::inspect::find::*;
        }
        pub mod fixture {
            pub use crate::read::inspect::fixture::*;
        }
        pub mod held {
            pub use crate::read::inspect::held::*;
        }
        pub mod one_pass {
            pub use crate::read::inspect::one_pass::*;
        }
        pub mod params {
            pub use crate::read::inspect::params::*;
        }
        pub mod photo_dates {
            pub use crate::read::inspect::photo_dates::*;
        }
        pub mod place {
            pub use crate::read::inspect::place::*;
        }
        pub mod runner {
            pub use crate::read::inspect::runner::*;
        }
        pub mod text {
            pub use crate::read::inspect::text::*;
        }
        pub mod spreadsheet {
            pub use crate::read::inspect::spreadsheet::*;
        }
    }
}
pub mod registry {
    pub use crate::registry::*;
}
pub mod table {
    pub use crate::table::*;
}

/// Every tool this OS has, in table order.
pub fn table_tools() -> Vec<Tool> {
    crate::table::table_tools()
}
pub mod resources {
    pub use crate::resources::*;

    /// The `recentErrors` section of `cmdr://state`.
    pub fn build_recent_errors_yaml(errors: &[cmdr_ui_state::listing_errors::RecentListingError]) -> String {
        crate::resources::build_recent_errors_yaml(errors)
    }

    pub mod volumes {
        use cmdr_fs::deadline::{BlockingBudget, Deadline};
        use cmdr_fs::volume::LocationInfo;

        pub use crate::resources::volumes::*;

        /// The `volumes` section of `cmdr://state`.
        pub fn build_volumes_yaml(volumes: &[VolumeSummary]) -> String {
            crate::resources::volumes::build_volumes_yaml(volumes)
        }

        /// What kind of volume a mount is.
        pub fn kind_for_location(fs_type: Option<&str>, has_session: bool) -> VolumeKind {
            crate::resources::volumes::kind_for_location(fs_type, has_session)
        }

        /// An index's status, in the section's word.
        pub fn index_status_token(status: &cmdr_index::VolumeIndexStatus) -> &'static str {
            crate::resources::volumes::index_status_token(status)
        }

        /// The section's rows for these volumes.
        pub async fn snapshot_volumes_from(locations: &[LocationInfo]) -> Vec<VolumeSummary> {
            crate::resources::volumes::snapshot_volumes_from(locations).await
        }

        /// Runs every read, giving up on the ones that outlast `deadline`.
        pub async fn read_all_within<T: Send + 'static, F: FnOnce() -> T + Send + 'static>(
            deadline: &Deadline,
            budget: &'static BlockingBudget,
            reads: impl IntoIterator<Item = F>,
        ) -> Vec<Option<T>> {
            crate::resources::volumes::read_all_within(deadline, budget, reads).await
        }

        /// Every volume as the switcher lists them, and whether that gave up waiting.
        pub async fn current_listing() -> (Vec<LocationInfo>, bool) {
            crate::resources::volumes::current_listing().await
        }
    }
    pub mod indexing {
        pub use crate::resources::indexing::*;
    }
    pub mod logs {
        pub use crate::resources::logs::*;
    }
    pub mod read_tool {
        pub use crate::resources::read_tool::*;
    }
}
pub mod suggestions {
    pub use crate::suggestions::*;
    pub mod list {
        pub use crate::suggestions::list::*;
    }
}
