//! Reading a theme file safely: a regular file, at most [`MAX_BYTES`], UTF-8, read through one
//! handle (so what's checked is what's read). A read that looks caught mid-save (a Windows
//! sharing violation, an empty or half-written file, a file renamed away for a moment) is tried
//! once more after [`RETRY_AFTER`] before its problem counts.

use std::fs::File;
use std::io::{self, Read};
use std::path::Path;
use std::time::Duration;

use cmdr_fs::os_error::OsErrorClass;
use cmdr_theme::{ParsedTheme, ThemeProblemKind, parse_theme};

/// The largest theme file read. The biggest real theme (every key, both modes, comments) is a few
/// KB; this is far past that and still small enough to read on any thread. A round decimal
/// amount, so the too-large problem reads "256 kB" (the frontend names it in its own SI base).
pub const MAX_BYTES: u32 = 256_000;

/// How long to wait before the one retry of a read that looked caught mid-save: the watcher's
/// debounce, the time an editor's save burst takes to land.
pub const RETRY_AFTER: Duration = super::watch::DEBOUNCE;

/// A read that didn't produce a theme, and whether it may be a save still landing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadFailure {
    pub problem: ThemeProblemKind,
    pub transient: bool,
}

impl ReadFailure {
    const fn settled(problem: ThemeProblemKind) -> Self {
        Self {
            problem,
            transient: false,
        }
    }

    const fn transient(problem: ThemeProblemKind) -> Self {
        Self {
            problem,
            transient: true,
        }
    }
}

/// Reads and parses `path`, retrying once after [`RETRY_AFTER`] when the first read looked
/// caught mid-save. Blocking: call it off the main thread.
pub fn read_theme(path: &Path) -> Result<ParsedTheme, ThemeProblemKind> {
    read_with_retry(|| read_theme_once(path), || std::thread::sleep(RETRY_AFTER))
}

/// The retry rule, over any reader: a transient failure, or a parse with a syntax problem (a
/// file cut off mid-write reads as broken TOML), gets one more read after `wait`.
pub fn read_with_retry(
    mut read: impl FnMut() -> Result<ParsedTheme, ReadFailure>,
    wait: impl FnOnce(),
) -> Result<ParsedTheme, ThemeProblemKind> {
    let first = read();
    let looks_mid_save = match &first {
        Ok(parsed) => has_syntax_problem(parsed),
        Err(failure) => failure.transient,
    };
    let outcome = if looks_mid_save {
        wait();
        read()
    } else {
        first
    };
    outcome.map_err(|failure| failure.problem)
}

fn has_syntax_problem(parsed: &ParsedTheme) -> bool {
    parsed
        .problems
        .iter()
        .any(|problem| problem.kind == ThemeProblemKind::SyntaxProblem)
}

/// One read and parse of `path`.
pub fn read_theme_once(path: &Path) -> Result<ParsedTheme, ReadFailure> {
    read_source(path).map(|source| parse_theme(&source))
}

/// The file's text, checked: a regular file, at most [`MAX_BYTES`], not blank, UTF-8 (a leading
/// byte order mark dropped, as Windows editors write one and TOML doesn't take it).
pub fn read_source(path: &Path) -> Result<String, ReadFailure> {
    let file = File::open(path).map_err(|e| open_failure(&e))?;
    let metadata = file.metadata().map_err(|e| open_failure(&e))?;
    if !metadata.is_file() {
        return Err(ReadFailure::settled(ThemeProblemKind::NotAFile));
    }
    let too_large = || ReadFailure::settled(ThemeProblemKind::TooLarge { max_bytes: MAX_BYTES });
    if metadata.len() > u64::from(MAX_BYTES) {
        return Err(too_large());
    }
    let mut bytes = Vec::new();
    file.take(u64::from(MAX_BYTES) + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| open_failure(&e))?;
    if bytes.len() > MAX_BYTES as usize {
        return Err(too_large());
    }
    let text = String::from_utf8(bytes)
        // A multibyte character cut by a write still landing reads as not UTF-8.
        .map_err(|_| ReadFailure::transient(ThemeProblemKind::NotText))?;
    let text = match text.strip_prefix('\u{feff}') {
        Some(rest) => rest.to_owned(),
        None => text,
    };
    if text.trim().is_empty() {
        // An editor that truncates before it writes leaves this for a moment.
        return Err(ReadFailure::transient(ThemeProblemKind::EmptyFile));
    }
    Ok(text)
}

/// What a failed open or read means for the person.
fn open_failure(error: &io::Error) -> ReadFailure {
    match error.kind() {
        // Renamed away by a save that's about to put a new file in its place (vim).
        io::ErrorKind::NotFound => ReadFailure::transient(ThemeProblemKind::FileMissing),
        // Windows refuses a file another process holds open for writing (a sharing or lock
        // violation), which is what a save in progress looks like there.
        _ if OsErrorClass::of_io(error) == Some(OsErrorClass::InUseByAnotherApp) => {
            ReadFailure::transient(ThemeProblemKind::Unreadable)
        }
        _ => ReadFailure::settled(ThemeProblemKind::Unreadable),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TestDir;
    use std::cell::Cell;

    fn write(dir: &TestDir, name: &str, bytes: &[u8]) -> std::path::PathBuf {
        let path = dir.join(name);
        std::fs::write(&path, bytes).expect("write the file");
        path
    }

    #[test]
    fn a_good_file_parses() {
        let dir = TestDir::new("themes-read");
        let path = write(&dir, "blue.toml", b"accent = \"#4b8fe0\"\n");
        let parsed = read_theme(&path).expect("reads");
        assert!(parsed.problems.is_empty());
        assert!(parsed.top.contains_key("accent"));
    }

    #[test]
    fn a_byte_order_mark_is_dropped_so_line_one_still_parses() {
        let dir = TestDir::new("themes-read-bom");
        let path = write(&dir, "bom.toml", "\u{feff}accent = \"#4b8fe0\"\n".as_bytes());
        let parsed = read_theme_once(&path).expect("reads");
        assert!(parsed.problems.is_empty(), "{:?}", parsed.problems);
    }

    #[test]
    fn the_size_cap_holds_at_the_byte() {
        let dir = TestDir::new("themes-read-cap");
        let mut at_cap = b"# ".to_vec();
        at_cap.resize(MAX_BYTES as usize - 1, b'x');
        at_cap.push(b'\n');
        let path = write(&dir, "at-cap.toml", &at_cap);
        assert!(read_source(&path).is_ok());
        at_cap.push(b'\n');
        let path = write(&dir, "past-cap.toml", &at_cap);
        assert_eq!(
            read_source(&path),
            Err(ReadFailure::settled(ThemeProblemKind::TooLarge {
                max_bytes: MAX_BYTES
            }))
        );
    }

    #[test]
    fn blank_binary_folder_and_missing_each_get_their_problem() {
        let dir = TestDir::new("themes-read-bad");
        let empty = write(&dir, "empty.toml", b"");
        assert_eq!(
            read_source(&empty).map_err(|f| f.problem),
            Err(ThemeProblemKind::EmptyFile)
        );
        let blank = write(&dir, "blank.toml", b" \n\t\n");
        assert_eq!(
            read_source(&blank).map_err(|f| f.problem),
            Err(ThemeProblemKind::EmptyFile)
        );
        let binary = write(&dir, "binary.toml", &[0x61, 0xff, 0xfe, 0x00]);
        assert_eq!(
            read_source(&binary).map_err(|f| f.problem),
            Err(ThemeProblemKind::NotText)
        );
        let missing = dir.join("missing.toml");
        assert_eq!(
            read_source(&missing).map_err(|f| f.problem),
            Err(ThemeProblemKind::FileMissing)
        );
        // Unix opens a folder; Windows refuses it. Either way it's no theme.
        let folder = dir.join("folder.toml");
        std::fs::create_dir(&folder).expect("create a folder");
        assert!(matches!(
            read_source(&folder).map_err(|f| f.problem),
            Err(ThemeProblemKind::NotAFile | ThemeProblemKind::Unreadable)
        ));
    }

    #[test]
    fn a_read_caught_mid_save_is_tried_once_more_after_the_wait() {
        let reads = Cell::new(0);
        let waited = Cell::new(false);
        let outcome = read_with_retry(
            || {
                reads.set(reads.get() + 1);
                if reads.get() == 1 {
                    Err(ReadFailure::transient(ThemeProblemKind::EmptyFile))
                } else {
                    Ok(parse_theme("accent = \"#4b8fe0\""))
                }
            },
            || waited.set(true),
        );
        assert!(outcome.is_ok());
        assert_eq!(reads.get(), 2);
        assert!(waited.get());
    }

    #[test]
    fn a_half_written_file_is_retried_and_a_still_broken_one_reports() {
        let reads = Cell::new(0);
        let outcome = read_with_retry(
            || {
                reads.set(reads.get() + 1);
                Ok(parse_theme("accent = \"#4b8f"))
            },
            || {},
        );
        assert_eq!(reads.get(), 2);
        let parsed = outcome.expect("a parse, with its problems");
        assert!(has_syntax_problem(&parsed));

        let reads = Cell::new(0);
        let outcome = read_with_retry(
            || {
                reads.set(reads.get() + 1);
                Err(ReadFailure::transient(ThemeProblemKind::Unreadable))
            },
            || {},
        );
        assert_eq!(outcome.map(|_| ()), Err(ThemeProblemKind::Unreadable));
        assert_eq!(reads.get(), 2);
    }

    #[test]
    fn a_settled_failure_or_a_clean_parse_reads_once() {
        let reads = Cell::new(0);
        let outcome = read_with_retry(
            || {
                reads.set(reads.get() + 1);
                Err(ReadFailure::settled(ThemeProblemKind::NotAFile))
            },
            || panic!("no wait for a settled failure"),
        );
        assert_eq!(outcome.map(|_| ()), Err(ThemeProblemKind::NotAFile));
        assert_eq!(reads.get(), 1);

        // A bad value isn't a save in progress: no retry.
        let reads = Cell::new(0);
        let outcome = read_with_retry(
            || {
                reads.set(reads.get() + 1);
                Ok(parse_theme("accent = \"#zzz\""))
            },
            || panic!("no wait for a value problem"),
        );
        assert!(outcome.is_ok());
        assert_eq!(reads.get(), 1);
    }
}
