//! What a replay of a program compares: every call, every event, and what the stores held at the
//! end, as text two equal runs spell the same, and a hash of it.

use std::borrow::Cow;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use cmdr_fs::ignore_poison::IgnorePoison;
use cmdr_fs::volume::Volume;

use crate::fuzzing::personality::SideStack;
use crate::fuzzing::scripted_volume::Call;
use crate::fuzzing::sink::EventLog;
use crate::fuzzing::world::{Sides, app};

/// The run's transcript: one line per call (side, method, paths), per event,
/// and per entry of both sides' final trees (with a hash of its bytes), every
/// uuid replaced by its first-seen ordinal, so two equal runs read the same.
pub(super) async fn transcript(calls: &[Call], log: &EventLog, sides: &Sides) -> Vec<String> {
    let mut uuids = Vec::new();
    let mut lines = Vec::new();
    for call in calls {
        let paths: Vec<Cow<str>> = call.paths.iter().map(|path| path.wire()).collect();
        lines.push(canonical(
            &format!("call {:?} {} {paths:?}", call.side, call.method),
            &mut uuids,
        ));
    }
    for event in log.events.lock_ignore_poison().iter() {
        lines.push(canonical(event, &mut uuids));
    }
    for (side, stack) in sides.all() {
        // Sorted after canonicalizing, so the order is one every run reads.
        let mut held = Vec::new();
        for (path, is_dir, size, modified, bytes) in final_state(stack).await {
            // Raw bytes, an archive's too: every name a run mints and every
            // date it stamps is the same on every run (`DETAILS.md` §
            // "Determinism"), so a rewritten or nested archive is byte-equal.
            let mut hasher = DefaultHasher::new();
            bytes.hash(&mut hasher);
            let modified = format!("{modified:?}");
            let line = format!(
                "held {side:?} {path} dir={is_dir} size={size:?} modified={modified} bytes={:x}",
                hasher.finish()
            );
            held.push(canonical(&line, &mut uuids));
        }
        held.sort();
        lines.extend(held);
    }
    lines
}

/// A hash of the transcript: equal for two runs that did the same thing.
pub(super) fn digest(transcript: &[String]) -> u64 {
    let mut hasher = DefaultHasher::new();
    transcript.hash(&mut hasher);
    hasher.finish()
}

/// Every entry the side's store holds, sorted by path: its kind, size, date,
/// and bytes (read from the store, under every wrapper, so it isn't traced).
async fn final_state(stack: &SideStack) -> Vec<(String, bool, Option<u64>, Option<u64>, Vec<u8>)> {
    let mut entries = stack.store.held_entries();
    entries.sort_by(|a, b| a.path.wire().cmp(&b.path.wire()));
    let mut state = Vec::new();
    for entry in entries {
        let bytes = if entry.is_directory {
            Vec::new()
        } else {
            read_all(stack, &entry.path.wire()).await
        };
        state.push((
            entry.path.wire().into_owned(),
            entry.is_directory,
            entry.size,
            entry.modified_at,
            bytes,
        ));
    }
    state
}

async fn read_all(stack: &SideStack, path: &str) -> Vec<u8> {
    let mut bytes = Vec::new();
    if let Ok(mut stream) = stack.store.open_read_stream(app(path)).await {
        while let Some(Ok(chunk)) = stream.next_chunk().await {
            bytes.extend_from_slice(&chunk);
        }
    }
    bytes
}

/// `text` with every uuid (8-4-4-4-12 hex) replaced by `<uuid N>`, N its
/// first-seen ordinal in `seen`: scratch names, operation ids, and preview ids
/// are fresh each run, and only their identity across one run is behavior.
pub(in crate::fuzzing) fn canonical(text: &str, seen: &mut Vec<String>) -> String {
    const SHAPE: [usize; 5] = [8, 4, 4, 4, 12];
    const LEN: usize = 36;
    let bytes = text.as_bytes();
    let is_uuid_at = |at: usize| {
        let Some(window) = bytes.get(at..at + LEN) else {
            return false;
        };
        let mut offset = 0;
        SHAPE.iter().enumerate().all(|(group, &len)| {
            let hex = window[offset..offset + len].iter().all(u8::is_ascii_hexdigit);
            offset += len;
            let dash = group == SHAPE.len() - 1 || {
                offset += 1;
                window[offset - 1] == b'-'
            };
            hex && dash
        })
    };
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while at < bytes.len() {
        if is_uuid_at(at) {
            let uuid = &text[at..at + LEN];
            let ordinal = seen.iter().position(|known| known == uuid).unwrap_or_else(|| {
                seen.push(uuid.to_owned());
                seen.len() - 1
            });
            out.push_str(&format!("<uuid {ordinal}>"));
            at += LEN;
        } else {
            let ch = text[at..].chars().next().expect("a char boundary");
            out.push(ch);
            at += ch.len_utf8();
        }
    }
    out
}
