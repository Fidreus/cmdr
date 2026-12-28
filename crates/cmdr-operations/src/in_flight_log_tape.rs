//! The ledger's log on a tape ([`LogTape`]): what the writer thread would have on disk at any
//! moment, for the crash points of the generated sequences (`fuzzing/crash/`).
//!
//! The thread writes a line at some moment after it was queued, so at a crash the last lines may or
//! may not be there. A real thread leaves which of the two to the scheduler; the tape holds both.
//! Whatever a caller waits for is written, with all that was queued before it, as on the thread.

use std::sync::{Arc, Mutex};

use cmdr_fs::ignore_poison::IgnorePoison;

use super::Op;

/// A log with no thread and no file: the ops, in order, and which of them somebody waited for.
// DEFAULT-OK: a log with nothing in it and nothing queued.
#[derive(Clone, Default)]
pub(crate) struct LogTape(Arc<Mutex<Taped>>);

// DEFAULT-OK: see `LogTape`.
#[derive(Default)]
struct Taped {
    /// The log up to the last op somebody waited for.
    written: Vec<u8>,
    /// What was queued since, which the thread may not have got to.
    queued: Vec<Queued>,
}

enum Queued {
    Line(Vec<u8>),
    Rewrite(Vec<u8>),
}

/// The log's file, had the app died at this moment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LogOnDisk {
    /// The writer got through its queue.
    pub(crate) whole: Vec<u8>,
    /// It didn't start on what nobody waited for.
    pub(crate) without_the_queue: Vec<u8>,
}

impl LogTape {
    /// What the file holds if the app dies now.
    pub(crate) fn on_disk(&self) -> LogOnDisk {
        let taped = self.0.lock_ignore_poison();
        LogOnDisk {
            whole: taped.drained(),
            without_the_queue: taped.written.clone(),
        }
    }

    /// The claim that starts this log over leaves `contents` in it.
    pub(crate) fn start_over(&self, contents: Vec<u8>) {
        *self.0.lock_ignore_poison() = Taped {
            written: contents,
            queued: Vec::new(),
        };
    }

    pub(super) fn take(&self, op: Op) {
        let mut taped = self.0.lock_ignore_poison();
        let waiting: Box<dyn FnOnce() + Send> = match op {
            Op::Append { line, written: None } => return taped.queued.push(Queued::Line(line)),
            Op::Rewrite(contents) => return taped.queued.push(Queued::Rewrite(contents)),
            Op::Append {
                line,
                written: Some(written),
            } => {
                taped.queued.push(Queued::Line(line));
                Box::new(move || written(true))
            }
            Op::Barrier(then) => then,
        };
        taped.written = taped.drained();
        taped.queued.clear();
        // Released first: who waits may queue the next line at once.
        drop(taped);
        waiting();
    }
}

impl Taped {
    fn drained(&self) -> Vec<u8> {
        self.queued.iter().fold(self.written.clone(), |mut log, op| match op {
            Queued::Line(line) => {
                log.extend_from_slice(line);
                log
            }
            Queued::Rewrite(contents) => contents.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::LogWriter;
    use super::*;

    fn text(bytes: &[u8]) -> &str {
        std::str::from_utf8(bytes).expect("text")
    }

    /// Only what somebody waited for, and what was queued before it, is sure to be on disk.
    #[test]
    fn a_crash_may_cost_the_lines_nobody_waited_for() {
        let tape = LogTape::default();
        let log = LogWriter::on_tape(tape.clone());
        log.append(b"A{temp}\n".to_vec());
        assert_eq!(text(&tape.on_disk().without_the_queue), "");
        assert_eq!(text(&tape.on_disk().whole), "A{temp}\n");

        let (told, was_told) = std::sync::mpsc::channel();
        assert!(log.append_then(b"A{aside}\n".to_vec(), move |written| {
            told.send(written).expect("the test listens");
        }));
        assert_eq!(was_told.try_recv(), Ok(true), "told before the caller goes on");
        log.append(b"a{temp}\n".to_vec());
        assert_eq!(text(&tape.on_disk().without_the_queue), "A{temp}\nA{aside}\n");
        assert_eq!(text(&tape.on_disk().whole), "A{temp}\nA{aside}\na{temp}\n");

        log.rewrite(b"A{aside}\n".to_vec());
        assert_eq!(text(&tape.on_disk().without_the_queue), "A{temp}\nA{aside}\n");
        assert_eq!(text(&tape.on_disk().whole), "A{aside}\n");
    }

    /// The tape stands for the writer thread: the same ops leave the same file.
    #[test]
    fn the_tape_holds_what_the_writer_thread_writes() {
        let dir = cmdr_fs::testing::TestDir::new("log-tape");
        let path = dir.join("ledger.log");
        let tape = LogTape::default();
        let on_tape = LogWriter::on_tape(tape.clone());
        let on_disk =
            LogWriter::spawn(super::super::open_emptied(&path).expect("opens"), path.clone()).expect("spawns");
        for log in [&on_tape, &on_disk] {
            log.append(b"A{one}\n".to_vec());
            log.append_then(b"A{two}\n".to_vec(), |_| {});
            log.rewrite(b"A{two}\n".to_vec());
            log.append(b"A{three}\n".to_vec());
        }
        drop(on_disk);
        assert_eq!(
            text(&tape.on_disk().whole),
            std::fs::read_to_string(&path).expect("the log reads")
        );
    }
}
