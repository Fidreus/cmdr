//! Search over a session's original bytes, for the Hex and Binary views (#300).
//!
//! The text search (`search_matcher.rs`, `row_walk.rs`) matches decoded ROWS; this one
//! matches the file's bytes, so `50 4B 03 04` finds every zip local header whatever the
//! encoding, and a match is a byte offset. It keeps the text search's model: ONE search per
//! session in `session.search` (either kind), a background job `byte_search_poll` reads the
//! delta of, `search_cancel` to stop it, and the same watchdog and sticky `Cancelled`.
//!
//! The scan streams the file in 1 MiB reads through the session's held handle, so memory
//! stays bounded on a multi-GB file. Each read keeps the previous read's last
//! `needle.len() - 1` bytes in front of it, so a match straddling two reads is found exactly
//! once. `DETAILS.md` § "Byte search".

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use cmdr_fs::ignore_poison::IgnorePoison;
use memchr::memmem::Finder;
use serde::{Deserialize, Serialize};

use super::encoding::{FileEncoding, encode_char};
use super::session::finalize_search_status;
#[cfg(not(target_family = "wasm"))]
use super::session::run_search_watchdog;
use super::session_store::{SearchHits, SearchState, SearchStatus};
use super::source::SharedSource;
use super::{Viewer, ViewerError, worker};

/// The most offsets a byte search keeps. Higher than the text search's
/// `MAX_SEARCH_MATCHES`: an offset is eight bytes, and a binary repeats its signatures (a
/// zip's local headers) far more often than text repeats a query. Past it the search
/// stops, and the poll says so (`match_limit_reached`).
pub(crate) const MAX_BYTE_SEARCH_MATCHES: usize = 100_000;

/// The longest pattern a query may become. Far past any signature anyone types, and it
/// bounds the bytes each read carries over.
pub(crate) const MAX_PATTERN_BYTES: usize = 1024;

/// How much one read takes in. Also the cancel granularity: one read is milliseconds on a
/// local disk.
const SCAN_CHUNK_BYTES: usize = 1 << 20;

/// What to find in the original bytes.
#[derive(Debug, Clone, Deserialize, specta::Type)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum ByteQuery {
    /// Hex digit pairs, whitespace anywhere between them: `50 4B 03 04` or `504B0304`.
    Hex { digits: String },
    /// Text, matched as the bytes it takes in the session's encoding. Off case-sensitive,
    /// an ASCII letter matches either case; no other letter folds.
    Text { text: String, case_sensitive: bool },
}

/// Why a query can't become a byte pattern. Typed so the frontend words it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum ByteQueryProblem {
    /// Nothing to find (a hex query of only spaces, or empty text).
    Empty,
    /// A hex query with a digit left over: every byte takes two.
    OddDigitCount,
    /// A hex query holding something other than a hex digit or whitespace.
    NotHexDigit { character: String },
    /// A character the session's encoding can't write, so no byte run could match it.
    Unencodable { character: String, encoding: FileEncoding },
    /// The pattern would be longer than `max_bytes`.
    TooLong { max_bytes: usize },
}

/// How `byte_search_start` answered.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum ByteSearchStart {
    /// The search runs; every match is `pattern_length` bytes long.
    Started { pattern_length: usize },
    /// The query can't be searched for. No search runs (any earlier one was canceled).
    Refused { problem: ByteQueryProblem },
}

/// A byte search's progress, from `byte_search_poll`.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ByteSearchPoll {
    pub status: SearchStatus,
    /// The byte offsets of the matches found since the caller's `since_index`, ascending.
    pub new_offsets: Vec<u64>,
    /// Every match found so far, including the ones the caller already has.
    pub total_match_count: usize,
    pub total_bytes: u64,
    pub bytes_scanned: u64,
    /// True once the search kept `MAX_BYTE_SEARCH_MATCHES` offsets and stopped.
    pub match_limit_reached: bool,
}

/// A query as bytes, plus which of them match either case.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Needle {
    bytes: Vec<u8>,
    /// Per byte: true where it's an ASCII letter of a case-insensitive text query. In UTF-16
    /// that's the letter's own byte only, never the `00` beside it.
    folds: Vec<bool>,
}

impl Needle {
    pub(crate) fn parse(query: &ByteQuery, encoding: FileEncoding) -> Result<Self, ByteQueryProblem> {
        let needle = match query {
            ByteQuery::Hex { digits } => Self::hex(digits)?,
            ByteQuery::Text { text, case_sensitive } => Self::text(text, *case_sensitive, encoding)?,
        };
        if needle.bytes.is_empty() {
            return Err(ByteQueryProblem::Empty);
        }
        if needle.bytes.len() > MAX_PATTERN_BYTES {
            return Err(ByteQueryProblem::TooLong {
                max_bytes: MAX_PATTERN_BYTES,
            });
        }
        Ok(needle)
    }

    fn hex(digits: &str) -> Result<Self, ByteQueryProblem> {
        let mut nibbles = Vec::new();
        for c in digits.chars().filter(|c| !c.is_whitespace()) {
            let nibble = c.to_digit(16).ok_or_else(|| ByteQueryProblem::NotHexDigit {
                character: c.to_string(),
            })?;
            nibbles.push(nibble as u8);
        }
        if nibbles.len() % 2 == 1 {
            return Err(ByteQueryProblem::OddDigitCount);
        }
        let bytes: Vec<u8> = nibbles
            .as_chunks::<2>()
            .0
            .iter()
            .map(|[high, low]| (high << 4) | low)
            .collect();
        Ok(Self {
            folds: vec![false; bytes.len()],
            bytes,
        })
    }

    fn text(text: &str, case_sensitive: bool, encoding: FileEncoding) -> Result<Self, ByteQueryProblem> {
        let mut bytes = Vec::new();
        let mut folds = Vec::new();
        for c in text.chars() {
            let encoded = encode_char(c, encoding).ok_or_else(|| ByteQueryProblem::Unencodable {
                character: c.to_string(),
                encoding,
            })?;
            let letter = (!case_sensitive && c.is_ascii_alphabetic()).then_some(c as u8);
            folds.extend(encoded.iter().map(|&byte| Some(byte) == letter));
            bytes.extend(encoded);
        }
        Ok(Self { bytes, folds })
    }

    pub(crate) fn len(&self) -> usize {
        self.bytes.len()
    }

    fn folds_any(&self) -> bool {
        self.folds.contains(&true)
    }

    /// Whether `candidate` (as long as the needle) is a match, honoring which bytes fold.
    fn matches(&self, candidate: &[u8]) -> bool {
        self.bytes
            .iter()
            .zip(&self.folds)
            .zip(candidate)
            .all(|((&want, &folds), &got)| {
                if folds {
                    want.eq_ignore_ascii_case(&got)
                } else {
                    want == got
                }
            })
    }
}

/// Whether a scan has more to read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ScanStep {
    More,
    Finished,
}

/// A streaming scan of one file for one needle, a read at a time. Non-overlapping, like
/// the text search: after a match, the next one starts past its end.
pub(crate) struct ByteScan {
    source: SharedSource,
    total_bytes: u64,
    needle: Needle,
    /// Over the needle, ASCII-lowercased whole when any byte folds: the scan finds
    /// candidates in a lowercased copy, and `Needle::matches` confirms each on the real bytes.
    finder: Finder<'static>,
    /// The last read's tail (`needle.len() - 1` bytes) and then this read's bytes.
    window: Vec<u8>,
    /// The lowercased copy of `window`, when the needle folds.
    folded: Vec<u8>,
    /// The file offset the next read starts at: everything before it was searched.
    next_read: u64,
    /// No match may start before this: the end of the last match.
    resume_at: u64,
}

impl ByteScan {
    pub(crate) fn new(source: SharedSource, total_bytes: u64, needle: Needle) -> Self {
        let pattern = if needle.folds_any() {
            needle.bytes.to_ascii_lowercase()
        } else {
            needle.bytes.clone()
        };
        Self {
            source,
            total_bytes,
            finder: Finder::new(&pattern).into_owned(),
            needle,
            window: Vec::new(),
            folded: Vec::new(),
            next_read: 0,
            resume_at: 0,
        }
    }

    /// The bytes searched so far.
    pub(crate) fn scanned(&self) -> u64 {
        self.next_read
    }

    /// Reads up to `chunk` more bytes and appends the offsets of the matches they complete
    /// to `found`, ascending.
    pub(crate) fn step(&mut self, chunk: usize, found: &mut Vec<u64>) -> Result<ScanStep, ViewerError> {
        if self.next_read >= self.total_bytes {
            return Ok(ScanStep::Finished);
        }
        let carried = self.window.len();
        let want = chunk.min(usize::try_from(self.total_bytes - self.next_read).unwrap_or(usize::MAX));
        self.window.resize(carried + want, 0);
        let read = self.source.read_at(self.next_read, &mut self.window[carried..])?;
        self.window.truncate(carried + read);
        let window_start = self.next_read - carried as u64;
        self.next_read += read as u64;

        self.find_in_window(window_start, found);

        // Keep what a match starting in this read's tail could still need.
        let keep = (self.needle.len() - 1).min(self.window.len());
        self.window.drain(..self.window.len() - keep);
        // A short read means the file shrank under us: what's left is searched.
        if read == 0 || self.next_read >= self.total_bytes {
            Ok(ScanStep::Finished)
        } else {
            Ok(ScanStep::More)
        }
    }

    fn find_in_window(&mut self, window_start: u64, found: &mut Vec<u64>) {
        let folds = self.needle.folds_any();
        if folds {
            self.folded.clear();
            self.folded.extend(self.window.iter().map(u8::to_ascii_lowercase));
        }
        let haystack: &[u8] = if folds { &self.folded } else { &self.window };
        let len = self.needle.len();
        let mut from = usize::try_from(self.resume_at.saturating_sub(window_start)).unwrap_or(usize::MAX);
        while let Some(at) = haystack.get(from..).and_then(|rest| self.finder.find(rest)) {
            let start = from + at;
            if folds && !self.needle.matches(&self.window[start..start + len]) {
                from = start + 1;
                continue;
            }
            found.push(window_start + start as u64);
            from = start + len;
            self.resume_at = window_start + from as u64;
        }
    }
}

/// One step of a running search: stop on a cancel, else read on, keep the new offsets (up
/// to the limit), and report the bytes scanned. `Ok(true)` while there's more to do.
fn advance(
    scan: &mut ByteScan,
    cancel: &AtomicBool,
    offsets: &Mutex<Vec<u64>>,
    scanned: &Mutex<u64>,
) -> Result<bool, ViewerError> {
    if cancel.load(Ordering::Relaxed) {
        return Ok(false);
    }
    let mut fresh = Vec::new();
    let step = scan.step(SCAN_CHUNK_BYTES, &mut fresh)?;
    let full = {
        let mut kept = offsets.lock_ignore_poison();
        fresh.truncate(MAX_BYTE_SEARCH_MATCHES - kept.len());
        kept.append(&mut fresh);
        kept.len() >= MAX_BYTE_SEARCH_MATCHES
    };
    *scanned.lock_ignore_poison() = scan.scanned();
    Ok(step == ScanStep::More && !full)
}

/// The shared pieces of one running byte search.
struct Running {
    cancel: Arc<AtomicBool>,
    offsets: Arc<Mutex<Vec<u64>>>,
    scanned: Arc<Mutex<u64>>,
    status: Arc<Mutex<SearchStatus>>,
}

/// Runs the scan on its own thread, with the text search's watchdog beside it, so a read
/// stuck on a dead mount still turns a cancel into `Cancelled` within about a second.
#[cfg(not(target_family = "wasm"))]
fn spawn_byte_search(mut scan: ByteScan, run: Running) {
    worker::spawn(move || {
        let (cancel, status) = (run.cancel.clone(), run.status.clone());
        let watchdog = worker::spawn(move || run_search_watchdog(cancel, status));
        #[cfg(test)]
        super::session::test_gate::SEARCH_PRE_SCAN.wait_if_armed();
        let result = loop {
            match advance(&mut scan, &run.cancel, &run.offsets, &run.scanned) {
                Ok(true) => {}
                Ok(false) => break Ok(()),
                Err(error) => break Err(error),
            }
        };
        finalize_search_status(&run.status, &run.cancel, result.is_err());
        watchdog.join();
    });
}

/// How long one slice of a browser byte search may hold the page before it yields.
#[cfg(target_family = "wasm")]
const SEARCH_SLICE: std::time::Duration = std::time::Duration::from_millis(8);

/// The browser's byte search: reads a slice at a time on the page's event loop, as its text
/// search does (`DETAILS.md` § "The browser build").
#[cfg(target_family = "wasm")]
fn spawn_byte_search(mut scan: ByteScan, run: Running) {
    worker::spawn_slices(move || {
        let started = cmdr_fs::rt::now();
        while cmdr_fs::rt::since(started) < SEARCH_SLICE {
            match advance(&mut scan, &run.cancel, &run.offsets, &run.scanned) {
                Ok(true) => {}
                Ok(false) => {
                    finalize_search_status(&run.status, &run.cancel, false);
                    return false;
                }
                Err(_) => {
                    finalize_search_status(&run.status, &run.cancel, true);
                    return false;
                }
            }
        }
        true
    });
}

impl Viewer {
    /// Starts a background search of the session's original bytes, canceling the session's
    /// earlier search of either kind. Text is matched as the bytes it takes in the session's
    /// encoding. A query that can't be searched for is `Refused`, typed, with no search left
    /// running; poll a started one with `byte_search_poll` and stop it with `search_cancel`.
    pub fn byte_search_start(&self, session_id: &str, query: ByteQuery) -> Result<ByteSearchStart, ViewerError> {
        self.search_cancel(session_id)?;
        let mut sessions = self.sessions();
        let session = sessions
            .get_mut(session_id)
            .ok_or_else(|| ViewerError::SessionNotFound {
                session_id: session_id.to_string(),
            })?;
        let encoding = *session.encoding.lock_ignore_poison();
        let needle = match Needle::parse(&query, encoding) {
            Ok(needle) => needle,
            Err(problem) => return Ok(ByteSearchStart::Refused { problem }),
        };
        // The bytes the Hex and Binary views show (`get_bytes` reads the same).
        let file = session.file_at_backend_size()?;
        let pattern_length = needle.len();
        let run = Running {
            cancel: Arc::new(AtomicBool::new(false)),
            offsets: Arc::new(Mutex::new(Vec::new())),
            scanned: Arc::new(Mutex::new(0)),
            status: Arc::new(Mutex::new(SearchStatus::Running)),
        };
        session.search = Some(SearchState {
            cancel: run.cancel.clone(),
            hits: SearchHits::Bytes(run.offsets.clone()),
            bytes_scanned: run.scanned.clone(),
            status: run.status.clone(),
        });
        drop(sessions);
        spawn_byte_search(ByteScan::new(file.source, file.total_bytes, needle), run);
        Ok(ByteSearchStart::Started { pattern_length })
    }

    /// A byte search's progress: its status and the offsets found since `since_index`, so
    /// each poll carries only the delta. `Idle` when the session runs no byte search.
    pub fn byte_search_poll(&self, session_id: &str, since_index: usize) -> Result<ByteSearchPoll, ViewerError> {
        let sessions = self.sessions();
        let session = sessions.get(session_id).ok_or_else(|| ViewerError::SessionNotFound {
            session_id: session_id.to_string(),
        })?;
        let total_bytes = session.load_backend().total_bytes();
        let Some(
            search @ SearchState {
                hits: SearchHits::Bytes(offsets),
                ..
            },
        ) = &session.search
        else {
            return Ok(ByteSearchPoll {
                status: SearchStatus::Idle,
                new_offsets: Vec::new(),
                total_match_count: 0,
                total_bytes,
                bytes_scanned: 0,
                match_limit_reached: false,
            });
        };
        let status = search.status.lock_ignore_poison().clone();
        let offsets = offsets.lock_ignore_poison();
        let total_match_count = offsets.len();
        let new_offsets = offsets.get(since_index..).map(<[u64]>::to_vec).unwrap_or_default();
        drop(offsets);
        Ok(ByteSearchPoll {
            status,
            new_offsets,
            total_match_count,
            total_bytes,
            bytes_scanned: *search.bytes_scanned.lock_ignore_poison(),
            match_limit_reached: total_match_count >= MAX_BYTE_SEARCH_MATCHES,
        })
    }
}
