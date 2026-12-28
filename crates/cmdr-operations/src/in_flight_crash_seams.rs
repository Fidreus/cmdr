//! What the crash points of the generated sequences (`fuzzing/crash/`) need of the ledger: its log
//! on a tape, a data folder as a crash left it, and what a log still claims. The claim and the
//! sweep themselves are production's.

use std::io::Write;
use std::path::Path;

pub(crate) use super::log_writer::{LogOnDisk, LogTape};
use super::records::{ItemHome, Record, TrackedItem};
use super::{ItemKind, STORE_FILENAME, claim, log_writer};
use crate::Operations;
use cmdr_fs::app_path::Namer;

/// One thing a log says is on a volume.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Recorded {
    /// The volume's id.
    pub(crate) volume: String,
    pub(crate) path: String,
    /// Bytes on their way in, which nothing but a sweep needs.
    pub(crate) is_temp: bool,
}

/// What a ledger file holding `contents` still claims.
pub(crate) fn recorded_in(contents: &[u8]) -> Vec<Recorded> {
    let text = std::str::from_utf8(contents).expect("a ledger's lines are text");
    claim::replay(text)
        .into_iter()
        .map(|record| match record {
            Record::Tracked(
                ref item @ TrackedItem {
                    home: ItemHome::VolumeSpace { ref volume_id },
                    ..
                },
            ) => Recorded {
                volume: volume_id.as_str().to_owned(),
                path: item
                    .path
                    .in_volume(Namer::HOST)
                    .expect("a volume's record holds its path")
                    .wire()
                    .into_owned(),
                is_temp: matches!(item.kind, ItemKind::Temp),
            },
            other => panic!("the harness has volumes only, and the ledger holds {other:?}"),
        })
        .collect()
}

/// Puts a ledger file holding `contents` in `data_dir`, as the crash left it.
pub(crate) fn write_ledger_folder(data_dir: &Path, contents: &[u8]) {
    // allowed-std-join: the harness's own scratch folder
    let written = cmdr_fs::disk::create(data_dir.join(STORE_FILENAME)).and_then(|mut file| file.write_all(contents));
    written.expect("the ledger file writes");
}

impl Operations {
    /// Keeps this engine's ledger on `tape`, as an engine that claimed an empty one keeps its file.
    pub(crate) fn keep_ledger_on(&self, tape: LogTape) {
        let mut store = self.stores().ledger().store();
        store.keeps_a_log = true;
        store.log = Some(log_writer::LogWriter::on_tape(tape));
    }

    /// From its claim on, this engine's log goes to `tape`: the file is read and emptied as ever.
    pub(crate) fn claim_onto(&self, tape: LogTape) {
        self.stores().ledger().store().tape = Some(tape);
    }

    /// What this engine's ledger claims now.
    pub(crate) fn still_recorded(&self) -> Vec<Recorded> {
        let recorded = self.stores().ledger().store().recorded.clone();
        let lines: Vec<u8> = recorded
            .iter()
            .filter_map(|record| super::encode_line(record.add_op(), record))
            .flatten()
            .collect();
        recorded_in(&lines)
    }
}
