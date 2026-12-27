//! Searching a session: starting a search, its worker and watchdog, and handing over what it finds.

#[cfg(not(target_family = "wasm"))]
use super::super::FileViewerBackend;
use super::super::byte_seek::ByteSeekBackend;
use super::super::encoding::FileEncoding;
#[cfg(target_family = "wasm")]
use super::super::row_walk::SearchScan;
use super::super::search_matcher::{Matcher, SearchMode};
use super::super::session_store::{SearchHits, SearchState, SearchStatus};
use super::super::source::OpenedFile;
use super::super::{MAX_SEARCH_MATCHES, SearchMatch, Viewer, ViewerError, worker};
#[cfg(test)]
use super::test_gate;
use cmdr_fs::ignore_poison::IgnorePoison;
use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
/// Result from polling search progress.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SearchPollResult {
    pub status: SearchStatus,
    /// Only matches discovered since the caller's `since_index`. The caller accumulates
    /// these locally, so each poll transfers only the delta.
    pub new_matches: Vec<SearchMatch>,
    /// Authoritative total match count (including matches the caller already has).
    pub total_match_count: usize,
    pub total_bytes: u64,
    pub bytes_scanned: u64,
    /// True when the match list was capped at MAX_SEARCH_MATCHES. The search kept scanning
    /// (for progress) but stopped storing new matches.
    pub match_limit_reached: bool,
}

/// Spawns the worker thread that drives a single search. Factored out for clarity;
/// the worker's final status write must be under the same mutex critical section as
/// the watchdog's so a watchdog-set `Cancelled` is sticky (see step 1.4 of the
/// viewer-search plan).
#[cfg(not(target_family = "wasm"))]
fn spawn_search_worker(
    file: OpenedFile,
    encoding: FileEncoding,
    matcher: Matcher,
    cancel: Arc<AtomicBool>,
    matches: Arc<Mutex<Vec<SearchMatch>>>,
    bytes_scanned: Arc<Mutex<u64>>,
    status: Arc<Mutex<SearchStatus>>,
) {
    // The watchdog observes the worker via the shared `cancel` flag + `status`
    // mutex; we spawn it inside the worker thread so closing the session before
    // the worker starts doesn't leak a watchdog.
    let watchdog_cancel = cancel.clone();
    let watchdog_status = status.clone();

    worker::spawn(move || {
        let watchdog_handle = worker::spawn(move || run_search_watchdog(watchdog_cancel, watchdog_status));

        // Use ByteSeekBackend for streaming search (low memory, works on any file)
        let backend = match ByteSeekBackend::open_source(&file, encoding) {
            Ok(b) => b,
            Err(_) => {
                finalize_search_status(&status, &cancel, /*errored=*/ true);
                watchdog_handle.join();
                return;
            }
        };

        // Test-only gate: park before the scan, so a test's cancel can't arrive
        // after a small file was already searched. No-op unless a test armed it.
        #[cfg(test)]
        test_gate::SEARCH_PRE_SCAN.wait_if_armed();
        let result = backend.search(&matcher, &cancel, &matches, &bytes_scanned);

        finalize_search_status(&status, &cancel, /*errored=*/ result.is_err());
        // Joining the watchdog is best-effort; it exits as soon as it sees a
        // non-Running status (which finalize_search_status just wrote).
        watchdog_handle.join();
    });
}

/// How long one slice of a browser search may hold the page before it yields.
#[cfg(target_family = "wasm")]
const SEARCH_SLICE: Duration = Duration::from_millis(8);

/// How many bytes a browser search scans between two clock reads.
#[cfg(target_family = "wasm")]
const SEARCH_STEP_BYTES: u64 = 256 * 1024;

/// The browser's search: a slice at a time on the page's event loop, yielding a macrotask
/// between slices so the page paints, takes input, and fires timers, and a cancel lands
/// between rows. `search_poll` reads the same progress and matches as on desktop. No
/// watchdog: nothing here can run past a cancel for longer than one row.
#[cfg(target_family = "wasm")]
fn spawn_search_worker(
    file: OpenedFile,
    encoding: FileEncoding,
    matcher: Matcher,
    cancel: Arc<AtomicBool>,
    matches: Arc<Mutex<Vec<SearchMatch>>>,
    bytes_scanned: Arc<Mutex<u64>>,
    status: Arc<Mutex<SearchStatus>>,
) {
    let search = ByteSeekBackend::open_source(&file, encoding).and_then(|backend| backend.row_search());
    let Ok(mut search) = search else {
        finalize_search_status(&status, &cancel, /*errored=*/ true);
        return;
    };
    worker::spawn_slices(move || {
        let scan = SearchScan {
            matcher: &matcher,
            cancel: &cancel,
            results: &matches,
            progress: &bytes_scanned,
        };
        let started = cmdr_fs::rt::now();
        while cmdr_fs::rt::since(started) < SEARCH_SLICE {
            match search.step(&scan, SEARCH_STEP_BYTES) {
                Ok(None) => {}
                Ok(Some(_)) => {
                    finalize_search_status(&status, &cancel, /*errored=*/ false);
                    return false;
                }
                Err(_) => {
                    finalize_search_status(&status, &cancel, /*errored=*/ true);
                    return false;
                }
            }
        }
        true
    });
}

/// Writes the worker's final status under the same lock the watchdog uses, so
/// `SearchStatus::Cancelled` is sticky. If the watchdog already wrote
/// `Cancelled`, this is a no-op; otherwise we promote `Running` to one of
/// `Cancelled`, `Done`, or leave-in-place when an error path already wrote.
pub(crate) fn finalize_search_status(status: &Arc<Mutex<SearchStatus>>, cancel: &Arc<AtomicBool>, errored: bool) {
    let mut guard = status.lock_ignore_poison();
    *guard = match &*guard {
        // Watchdog won the race: keep the Cancelled verdict.
        SearchStatus::Cancelled => SearchStatus::Cancelled,
        // Invalid-query write happens on the caller's thread before the worker
        // is even spawned; the worker never runs in that case. Defensive in
        // case future refactors interleave them.
        SearchStatus::InvalidQuery { .. } => return,
        // Normal completion: pick Cancelled (the cooperative path) or Done.
        _ => {
            if cancel.load(Ordering::Relaxed) {
                SearchStatus::Cancelled
            } else if errored {
                // Failures (file vanished mid-scan, IO error) map to Done with no
                // matches: the user already saw whatever the worker reported, and
                // a transient IO error isn't worth its own surface today.
                SearchStatus::Done
            } else {
                SearchStatus::Done
            }
        }
    };
}

/// How often the search watchdog checks the worker's status and `cancel` flag.
#[cfg(not(target_family = "wasm"))]
pub(crate) const SEARCH_WATCHDOG_POLL: Duration = Duration::from_millis(250);

/// How long the watchdog lets a worker ignore a set `cancel` flag before it
/// writes `Cancelled` itself.
#[cfg(not(target_family = "wasm"))]
pub(crate) const SEARCH_WATCHDOG_BUDGET: Duration = Duration::from_secs(1);

/// Watchdog: polls the worker's `cancel` flag and forces the search status to
/// `Cancelled` if the worker hasn't observed the flag within 1 s. Exits as soon
/// as the worker writes a non-Running status (i.e. it finished naturally or got
/// cancelled cooperatively).
///
/// The poll + budget pair keeps user-visible cancellation under 1.25 s (plus
/// scheduling delay) in the worst case even for runaway-regex paths where the
/// inner `iter.next()` call doesn't observe the per-match cancel.
#[cfg(not(target_family = "wasm"))]
pub(crate) fn run_search_watchdog(cancel: Arc<AtomicBool>, status: Arc<Mutex<SearchStatus>>) {
    let mut cancel_seen_at: Option<cmdr_fs::rt::Instant> = None;
    loop {
        std::thread::sleep(SEARCH_WATCHDOG_POLL);
        // Cheap check first; bail out if the worker is done.
        let still_running = matches!(*status.lock_ignore_poison(), SearchStatus::Running);
        if !still_running {
            return;
        }
        if cancel.load(Ordering::Relaxed) {
            let started = *cancel_seen_at.get_or_insert_with(cmdr_fs::rt::now);
            if cmdr_fs::rt::since(started) >= SEARCH_WATCHDOG_BUDGET {
                let mut guard = status.lock_ignore_poison();
                if matches!(*guard, SearchStatus::Running) {
                    *guard = SearchStatus::Cancelled;
                }
                return;
            }
        }
    }
}

impl Viewer {
    /// Starts a background search in the given session.
    /// Any previous search is cancelled first.
    ///
    /// Builds a `Matcher` from `query` + `mode`. On `MatcherBuildError` the session's
    /// search status is set to `InvalidQuery { message }` synchronously (no worker is
    /// spawned); the FE picks this up via `search_poll`. Returning `Ok(())` mirrors
    /// the existing IPC shape: callers don't need to disambiguate "started a worker"
    /// from "marked the query as invalid" because both lead to the same `search_poll`
    /// flow.
    pub fn search_start(&self, session_id: &str, query: String, mode: SearchMode) -> Result<(), ViewerError> {
        // First, cancel any existing search
        self.search_cancel(session_id)?;

        let cancel = Arc::new(AtomicBool::new(false));
        let matches: Arc<Mutex<Vec<SearchMatch>>> = Arc::new(Mutex::new(Vec::new()));
        let bytes_scanned: Arc<Mutex<u64>> = Arc::new(Mutex::new(0));

        // Build the matcher up front: an invalid query short-circuits without spawning
        // a worker thread.
        let matcher = match Matcher::build(&query, mode) {
            Ok(m) => m,
            Err(err) => {
                // `MatcherBuildError`'s Display impl owns the user-facing copy; we just
                // forward it through. Keeps the wording in one place.
                let message = err.to_string();
                let status: Arc<Mutex<SearchStatus>> = Arc::new(Mutex::new(SearchStatus::InvalidQuery { message }));
                let search_state = SearchState {
                    cancel: cancel.clone(),
                    hits: SearchHits::Rows(matches.clone()),
                    bytes_scanned: bytes_scanned.clone(),
                    status,
                };
                let mut sessions = self.sessions();
                let session = sessions
                    .get_mut(session_id)
                    .ok_or_else(|| ViewerError::SessionNotFound {
                        session_id: session_id.to_string(),
                    })?;
                session.search = Some(search_state);
                return Ok(());
            }
        };

        let status: Arc<Mutex<SearchStatus>> = Arc::new(Mutex::new(SearchStatus::Running));

        let search_state = SearchState {
            cancel: cancel.clone(),
            hits: SearchHits::Rows(matches.clone()),
            bytes_scanned: bytes_scanned.clone(),
            status: status.clone(),
        };

        // The search walks the session's own open file, in the session's encoding, and matches each
        // row as the session shows it.
        let (file, encoding, matcher) = {
            let mut sessions = self.sessions();
            let session = sessions
                .get_mut(session_id)
                .ok_or_else(|| ViewerError::SessionNotFound {
                    session_id: session_id.to_string(),
                })?;
            let file = session.file_at_backend_size()?;
            let encoding = *session.encoding.lock_ignore_poison();
            session.search = Some(search_state);
            (file, encoding, matcher.viewing(session.rows))
        };

        spawn_search_worker(file, encoding, matcher, cancel, matches, bytes_scanned, status);
        Ok(())
    }

    /// Polls search progress for a session.
    ///
    /// `since_index` is the number of matches the caller already has. Only matches after
    /// that index are returned, so each poll transfers only the delta.
    pub fn search_poll(&self, session_id: &str, since_index: usize) -> Result<SearchPollResult, ViewerError> {
        let sessions = self.sessions();
        let session = sessions.get(session_id).ok_or_else(|| ViewerError::SessionNotFound {
            session_id: session_id.to_string(),
        })?;

        let total_bytes = session.load_backend().total_bytes();

        // No search, or the Hex and Binary views' byte search (`byte_search_poll` reads that):
        // nothing for the text view.
        match &session.search {
            None
            | Some(SearchState {
                hits: SearchHits::Bytes(_),
                ..
            }) => Ok(SearchPollResult {
                status: SearchStatus::Idle,
                new_matches: Vec::new(),
                total_match_count: 0,
                total_bytes,
                bytes_scanned: 0,
                match_limit_reached: false,
            }),
            Some(
                search @ SearchState {
                    hits: SearchHits::Rows(matches),
                    ..
                },
            ) => {
                let status = search.status.lock_ignore_poison().clone();
                let matches = matches.lock_ignore_poison();
                let total_match_count = matches.len();
                let new_matches = if since_index < matches.len() {
                    matches[since_index..].to_vec()
                } else {
                    Vec::new()
                };
                drop(matches);
                let bytes_scanned = *search.bytes_scanned.lock_ignore_poison();
                let match_limit_reached = total_match_count >= MAX_SEARCH_MATCHES;

                Ok(SearchPollResult {
                    status,
                    new_matches,
                    total_match_count,
                    total_bytes,
                    bytes_scanned,
                    match_limit_reached,
                })
            }
        }
    }

    /// Cancels an ongoing search.
    ///
    /// Sets the cancel flag and leaves the `SearchState` in place so the spawned
    /// search thread can write the final `SearchStatus::Cancelled` and so
    /// subsequent `search_poll` calls surface that transition to the FE. The
    /// `SearchState` is replaced atomically the next time `search_start` is called
    /// (which itself begins by calling this function, then installs a fresh state).
    pub fn search_cancel(&self, session_id: &str) -> Result<(), ViewerError> {
        let mut sessions = self.sessions();
        let session = sessions
            .get_mut(session_id)
            .ok_or_else(|| ViewerError::SessionNotFound {
                session_id: session_id.to_string(),
            })?;

        if let Some(search) = &session.search {
            search.cancel.store(true, Ordering::Relaxed);
        }

        Ok(())
    }
}
