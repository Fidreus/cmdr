//! What this crate's own cells stand on. The assistant hears of an app with a write engine over the local disk and
//! nothing else: Ask Cmdr off, no AI service, no notes. A cell that needs more than that needs the running app, and
//! lives there (`apps/desktop/src-tauri/src/agent_cells/`).

use std::cell::RefCell;
use std::sync::OnceLock;

use cmdr_fs::app_path::app_text::read_on_volume;
use cmdr_main_db::types::ProposalVerb;
use cmdr_operations::testing::TestOperations;
use cmdr_operations::{Operations, WriteOperationError};

pub(crate) use cmdr_fs::testing::{TestDir, wait_until_async};

use crate::activity::wire::{ActivityContentTool, ActivitySource, SecurityActivity};
use crate::from_app::{Counts, FromApp, Security, SecurityLine, Writes, nothing};

/// This process's write engine, with the local disk as `root`.
pub(crate) fn engine() -> &'static Operations {
    static ENGINE: OnceLock<TestOperations> = OnceLock::new();
    ENGINE.get_or_init(|| {
        let engine = TestOperations::new();
        engine.register_local_root();
        engine
    })
}

/// What the assistant hears of in a cell here.
pub(crate) fn app() -> FromApp {
    let base = nothing();
    FromApp {
        writes: Writes {
            engine: || Ok(engine()),
            start_paths: |texts| {
                let refused = |text: &str| WriteOperationError::IoError {
                    path: text.to_string(),
                    message: "not an app path".into(),
                };
                let read = |text: &&str| read_on_volume(text).map_err(|_| refused(text));
                texts.iter().map(read).collect()
            },
        },
        counts: Counts {
            suggestion_approved: |verb, count| count_group("approved", verb, count),
            suggestion_rejected: |verb, count| count_group("rejected", verb, count),
            // The app's own scale (`analytics::item_count_bucket`), down to the sizes a cell counts.
            bucket: |count| match count {
                0 => "0",
                1 => "1",
                2..=10 => "2-10",
                _ => "11+",
            },
            ..base.counts
        },
        security: Security {
            read_line: read_security_line,
            ..base.security
        },
        ..base
    }
}

/// The security log's lines as a cell writes them: `<ms> consent` or `<ms> read`. Anything else is a line the app
/// has no word for.
fn read_security_line(line: &str) -> Option<SecurityLine> {
    let (at, what) = line.split_once(' ')?;
    let (source, event) = match what {
        "consent" => (ActivitySource::Person, SecurityActivity::CloudAiConsentGiven),
        "read" => (
            ActivitySource::OutsideClient { client_name: None },
            SecurityActivity::McpContentRead {
                tool: ActivityContentTool::InspectFile,
            },
        ),
        _ => return None,
    };
    let at_ms = at.parse().ok()?;
    Some(SecurityLine { at_ms, source, event })
}

thread_local! {
    /// What this thread counted, by name. Per thread, so side-by-side cells never read each other's.
    static COUNTED: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
}

fn count_group(what: &'static str, _: ProposalVerb, _: u64) {
    COUNTED.with(|counted| counted.borrow_mut().push(what));
}

/// Takes what the calling thread counted so far: `proposed`, `approved`, or `rejected` per group. It connects
/// proposing first, as the app does at launch, so clear with it before what you count.
pub(crate) fn take_counted() -> Vec<&'static str> {
    cmdr_suggested_ops::connect(cmdr_suggested_ops::SuggestionHost {
        group_proposed: |verb, count| count_group("proposed", verb, count as u64),
        pending_moved: Box::new(|_| {}),
    });
    COUNTED.with(|counted| std::mem::take(&mut *counted.borrow_mut()))
}

/// A record a test caught.
pub(crate) struct CapturedLog {
    pub(crate) level: log::Level,
    pub(crate) target: String,
}

/// Runs `f` and returns what it returned plus every record THIS thread wrote meanwhile.
pub(crate) fn capture_logs<R>(f: impl FnOnce() -> R) -> (R, Vec<CapturedLog>) {
    thread_local! {
        static CAPTURED: RefCell<Vec<CapturedLog>> = const { RefCell::new(Vec::new()) };
    }
    struct ThreadCapture;
    impl log::Log for ThreadCapture {
        fn enabled(&self, _: &log::Metadata<'_>) -> bool {
            true
        }
        fn log(&self, record: &log::Record<'_>) {
            let caught = CapturedLog {
                level: record.level(),
                target: record.target().to_string(),
            };
            CAPTURED.with(|captured| captured.borrow_mut().push(caught));
        }
        fn flush(&self) {}
    }
    static INSTALLED: OnceLock<bool> = OnceLock::new();
    assert!(
        *INSTALLED.get_or_init(|| {
            log::set_max_level(log::LevelFilter::Trace);
            log::set_logger(&ThreadCapture).is_ok()
        }),
        "another logger owns this test process"
    );
    CAPTURED.with(|captured| captured.borrow_mut().clear());
    let result = f();
    (
        result,
        CAPTURED.with(|captured| std::mem::take(&mut *captured.borrow_mut())),
    )
}
