//! Reading RAR entries: what a read can serve ([`plan`]), the reader
//! ([`serve`]: stored data, or compressed data through `decode.rs`), and the
//! one-pass subtree producer ([`stream_subtree`]).
//!
//! A read serves unencrypted data held whole in this volume, stored or
//! compressed, solid groups included: a solid member decodes from its group's
//! start, the members before it discarded through the same decoder. Everything
//! else is refused typed before a byte moves: an encrypted entry, a file split
//! into the next volume, and an entry of unknown size are `Unsupported`, and so
//! is a solid member whose group holds one before it; so are the algorithms
//! `decode.rs` refuses by name, and its caps are `TooLarge`. A hard link with no
//! earlier regular file to point at, a solid member with no group to continue,
//! and a stored entry whose sizes disagree are `Corrupt`.

use std::collections::{BTreeMap, HashMap};

use super::super::error::ArchiveError;
use super::super::extract::{SubtreeMember, SubtreeTx};
use super::super::reader::{CHUNK_SIZE, ChunkTx};
use super::super::source::ArchiveByteSource;
use super::checksum::Verifier;
use super::decode::{self, Codec, Unpacker};
use super::entry::{Entry, Kind};
use super::vint::corrupt;

/// What reading one entry streams.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Plan {
    /// A link that extracts to nothing: zero bytes.
    Nothing,
    /// The data of the LAST entry in `run` (the entry itself, or a hard link's
    /// target). `run` is what one decoder unpacks to get there, in archive
    /// order: that entry alone, or its solid group's members from the group's
    /// start through it. Stored when `codec` is `None` (always a run of one).
    Data { run: Vec<usize>, codec: Option<Codec> },
}

/// What reading the entry at `index` would stream, or the typed reason it can't.
pub(super) fn plan(entries: &[Entry], index: usize) -> Result<Plan, ArchiveError> {
    let entry = entries
        .get(index)
        .ok_or_else(|| corrupt("an entry index out of range"))?;
    match entry.kind {
        Kind::Symlink => Ok(Plan::Nothing),
        Kind::Dir => Err(ArchiveError::IsADirectory(entry.name.clone())),
        Kind::HardLink(None) => Err(corrupt("a hard link whose target isn't an earlier regular file")),
        // The walk resolved it to an earlier regular file, so this can't chain.
        Kind::HardLink(Some(target)) => data_plan(entries, target),
        Kind::File => data_plan(entries, index),
    }
}

fn data_plan(entries: &[Entry], index: usize) -> Result<Plan, ArchiveError> {
    let entry = entries
        .get(index)
        .ok_or_else(|| corrupt("an entry index out of range"))?;
    let start = entry
        .group_start
        .ok_or_else(|| corrupt("a solid member with no earlier member to continue"))?;
    // Every regular file from the group's start through this one is a member
    // (the walk opens a new group at each file without the solid bit).
    let run: Vec<usize> = (start..=index)
        .filter(|at| entries.get(*at).is_some_and(|e| e.kind == Kind::File))
        .collect();
    let mut members = Vec::with_capacity(run.len());
    let mut total = 0u64;
    for &at in &run {
        let member = &entries[at];
        total = total
            .checked_add(servable_size(member, at == index)?)
            .ok_or_else(|| corrupt("a solid group whose sizes overflow"))?;
        members.push((member.method, member.packed_size));
    }
    let codec = decode::codec_for_run(&members, total)?;
    // A stored entry's packed bytes ARE the file, so a size that disagrees is a
    // lie in the header; refusing it keeps a read from delivering more (or
    // less) than the listing promised.
    if codec.is_none() && Some(entry.packed_size) != entry.size {
        return Err(corrupt("a stored entry whose packed and unpacked sizes differ"));
    }
    Ok(Plan::Data { run, codec })
}

/// The unpacked size of a run member, or why a decode can't pass through it
/// (`target` says whether it's the entry being read, for the message).
fn servable_size(entry: &Entry, target: bool) -> Result<u64, ArchiveError> {
    let what = |what: &str| {
        ArchiveError::Unsupported(if target {
            format!("a RAR entry {what}")
        } else {
            format!("a RAR solid group holding an entry {what}")
        })
    };
    if entry.split_after {
        return Err(what("split across volumes"));
    }
    if entry.encryption.is_some() {
        return Err(what("that's encrypted"));
    }
    // An unknown size lists as 0, and every consumer holds a read to the size
    // its listing promised (the copy engine fails a stream that runs past it),
    // so serving the real bytes would break that promise; inside a solid group
    // it would also leave the next member's start unknown. libarchive refuses
    // these too.
    entry.size.ok_or_else(|| what("of unknown size"))
}

/// Streams what `plan` says through `tx` in ≤ [`CHUNK_SIZE`] chunks, checksum
/// verified. `Ok(false)` when the consumer left.
pub(super) fn serve(
    source: &dyn ArchiveByteSource,
    entries: &[Entry],
    plan: &Plan,
    tx: &ChunkTx,
) -> Result<bool, ArchiveError> {
    let Plan::Data { run, codec } = plan else {
        return Ok(true);
    };
    let target = *run.last().ok_or_else(|| corrupt("a decode of no members"))?;
    let mut out = Deliver {
        target,
        send: |chunk| tx.send(chunk),
        closed: || tx.is_closed(),
    };
    serve_run(source, entries, run, *codec, &mut out)
}

/// Where a run's decoded members go.
trait RunOut {
    /// Announces the member at entry `index` and says whether its bytes are
    /// wanted: `Some(true)` to deliver them, `Some(false)` when the consumer
    /// left, `None` to discard them.
    fn begin(&mut self, index: usize) -> Option<bool>;
    /// One chunk of the member being delivered; `false` when the consumer left.
    fn chunk(&mut self, chunk: Vec<u8>) -> bool;
    /// Whether the consumer left. Discarding sends nothing, so no failed send
    /// would tell.
    fn closed(&self) -> bool;
}

/// Delivers one entry's bytes (the run's last) and discards the rest.
struct Deliver<S, C> {
    target: usize,
    send: S,
    closed: C,
}

impl<S: FnMut(Vec<u8>) -> bool, C: Fn() -> bool> RunOut for Deliver<S, C> {
    fn begin(&mut self, index: usize) -> Option<bool> {
        (index == self.target).then_some(true)
    }

    fn chunk(&mut self, chunk: Vec<u8>) -> bool {
        (self.send)(chunk)
    }

    fn closed(&self) -> bool {
        (self.closed)()
    }
}

/// Delivers every wanted member of a run to a one-pass extract, each announced
/// with its tree member.
struct ToSubtree<'t> {
    tx: &'t SubtreeTx,
    wanted: HashMap<usize, SubtreeMember>,
}

impl RunOut for ToSubtree<'_> {
    fn begin(&mut self, index: usize) -> Option<bool> {
        self.wanted.remove(&index).map(|member| self.tx.send_member(member))
    }

    fn chunk(&mut self, chunk: Vec<u8>) -> bool {
        self.tx.send_chunk(chunk)
    }

    fn closed(&self) -> bool {
        self.tx.is_closed()
    }
}

/// An entry's checksum, checked BEFORE its last chunk goes out, so a corrupted
/// entry that fits one chunk delivers nothing, and a longer one never delivers
/// its end.
struct Checked {
    verifier: Option<Verifier>,
    left: u64,
}

impl Checked {
    fn new(entry: &Entry, size: u64) -> Self {
        Self {
            verifier: Some(Verifier::new(entry.checksums)),
            left: size,
        }
    }

    /// Takes `chunk` into the checksum; the verdict once the entry is complete.
    fn pass(&mut self, chunk: &[u8]) -> Result<(), ArchiveError> {
        self.left = self
            .left
            .checked_sub(chunk.len() as u64)
            .ok_or_else(|| corrupt("more data than the entry's size"))?;
        if let Some(verifier) = self.verifier.as_mut() {
            verifier.update(chunk);
        }
        if self.left == 0 {
            self.verifier.take().map_or(Ok(()), Verifier::finish)?;
        }
        Ok(())
    }

    /// The verdict on an entry with no bytes at all.
    fn empty(mut self) -> Result<(), ArchiveError> {
        self.verifier.take().map_or(Ok(()), Verifier::finish)
    }
}

/// Decodes `run` (entry indices in archive order, see [`Plan::Data`]) with one
/// decoder, handing each member to `out`: the ones it wants delivered checksum
/// verified, the rest decoded and dropped (they advance the solid dictionary),
/// asking `out` per dropped chunk whether anyone is still listening.
/// `Ok(false)` when the consumer left.
fn serve_run(
    source: &dyn ArchiveByteSource,
    entries: &[Entry],
    run: &[usize],
    codec: Option<Codec>,
    out: &mut dyn RunOut,
) -> Result<bool, ArchiveError> {
    let members = run
        .iter()
        .map(|at| entries.get(*at).ok_or_else(|| corrupt("an entry index out of range")))
        .collect::<Result<Vec<&Entry>, ArchiveError>>()?;
    // `plan` refused an unknown size.
    let sizes = members
        .iter()
        .map(|entry| entry.size.ok_or_else(|| corrupt("an entry of unknown size")))
        .collect::<Result<Vec<u64>, ArchiveError>>()?;
    let mut packed: Vec<Packed<'_>> = members
        .iter()
        .map(|entry| Packed {
            source,
            offset: entry.packed_offset,
            remaining: entry.packed_size,
        })
        .collect();
    let Some(codec) = codec else {
        // Stored data is a run of one, and nothing to discard.
        let (Some(&index), [entry], [size], [packed]) = (run.first(), &members[..], &sizes[..], &mut packed[..]) else {
            return Err(corrupt("a stored entry in a solid group"));
        };
        return match out.begin(index) {
            None => Ok(true),
            Some(false) => Ok(false),
            Some(true) => copy_stored(packed, Checked::new(entry, *size), out),
        };
    };
    let mut read = |member: usize, buf: &mut [u8]| match packed.get_mut(member) {
        Some(packed) => packed.read(buf),
        None => Ok(0),
    };
    let mut unpacker = Unpacker::new(codec, sizes.clone(), &mut read)?;
    for ((&index, entry), &size) in run.iter().zip(&members).zip(&sizes) {
        let going = match out.begin(index) {
            Some(false) => return Ok(false),
            Some(true) => {
                let mut checked = Checked::new(entry, size);
                let going = unpacker.next_member(&mut |chunk| {
                    checked.pass(&chunk)?;
                    Ok(out.chunk(chunk))
                })?;
                if size == 0 {
                    checked.empty()?;
                }
                going
            }
            None => unpacker.next_member(&mut |_| Ok(!out.closed()))?,
        };
        if !going {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Streams stored data in ≤ [`CHUNK_SIZE`] chunks.
fn copy_stored(packed: &mut Packed<'_>, mut checked: Checked, out: &mut dyn RunOut) -> Result<bool, ArchiveError> {
    if packed.remaining == 0 {
        checked.empty()?;
        return Ok(true);
    }
    while packed.remaining > 0 {
        let mut chunk = vec![0u8; packed.remaining.min(CHUNK_SIZE as u64) as usize];
        let mut filled = 0;
        while filled < chunk.len() {
            filled += packed.read(&mut chunk[filled..])?;
        }
        checked.pass(&chunk)?;
        if !out.chunk(chunk) {
            return Ok(false);
        }
    }
    Ok(true)
}

/// An entry's packed data in the archive file, read front to back.
struct Packed<'a> {
    source: &'a dyn ArchiveByteSource,
    offset: u64,
    remaining: u64,
}

impl Packed<'_> {
    /// Fills up to `buf.len()` bytes; `0` only once the data is used up. A file
    /// that ends first (a data area the header said runs past the end) is
    /// `Corrupt`.
    fn read(&mut self, buf: &mut [u8]) -> Result<usize, ArchiveError> {
        let want = self.remaining.min(buf.len() as u64) as usize;
        if want == 0 {
            return Ok(0);
        }
        let n = self.source.read_at(self.offset, &mut buf[..want])?;
        if n == 0 {
            return Err(corrupt("an entry's data running past the end of the file"));
        }
        self.offset += n as u64;
        self.remaining -= n as u64;
        Ok(n)
    }
}

/// One-pass subtree extract: every member in `wanted` (each paired with the
/// entry index the tree kept for its path), in archive order.
///
/// Every member is planned BEFORE the first one is sent, so a subtree holding
/// one entry this reader can't serve fails typed without writing anything, and
/// no wanted member is ever skipped. Each solid group decodes ONCE, from its
/// start through its last wanted member, delivering the wanted members and
/// dropping the rest; an entry outside a solid group is a seek and a read (plus
/// a decode of its own data), and unwanted ones cost nothing. Hard links and file
/// copies go after the pass, each re-reading its target (from its group's start,
/// when that's solid: rare, since only `rar -oh` makes them).
pub(super) fn stream_subtree(
    source: &dyn ArchiveByteSource,
    entries: &[Entry],
    wanted: Vec<(usize, SubtreeMember)>,
    tx: &SubtreeTx,
) {
    let mut passes: BTreeMap<usize, Pass> = BTreeMap::new();
    let mut links = Vec::new();
    for (index, member) in wanted {
        let plan = match plan(entries, index) {
            Ok(plan) => plan,
            Err(err) => return tx.send_err(err),
        };
        if matches!(entries[index].kind, Kind::HardLink(_)) {
            links.push((index, plan, member));
            continue;
        }
        match plan {
            Plan::Nothing => {
                passes.insert(index, Pass::Nothing(member));
            }
            Plan::Data { run, codec } => {
                let entry = passes.entry(run[0]).or_insert_with(|| Pass::Run {
                    run: Vec::new(),
                    codec,
                    wanted: HashMap::new(),
                });
                let Pass::Run {
                    run: longest,
                    codec: longest_codec,
                    wanted,
                } = entry
                else {
                    return tx.send_err(corrupt("a link and a solid group starting at one entry"));
                };
                // One decode through the group's last wanted member, with the
                // window that whole run needs (a later member may declare a
                // bigger dictionary than the first).
                if run.len() > longest.len() {
                    *longest = run;
                    *longest_codec = codec;
                }
                wanted.insert(index, member);
            }
        }
    }
    for pass in passes.into_values() {
        let going = match pass {
            Pass::Nothing(member) => Ok(tx.send_member(member)),
            Pass::Run { run, codec, wanted } => serve_run(source, entries, &run, codec, &mut ToSubtree { tx, wanted }),
        };
        match going {
            Ok(true) => {}
            Ok(false) => return,
            Err(err) => return tx.send_err(err),
        }
    }
    links.sort_by_key(|(index, _, _)| *index);
    for (_, plan, member) in links {
        if !tx.send_member(member) {
            return;
        }
        let Plan::Data { run, codec } = &plan else {
            continue;
        };
        let mut out = Deliver {
            target: run[run.len() - 1],
            send: |chunk| tx.send_chunk(chunk),
            closed: || tx.is_closed(),
        };
        match serve_run(source, entries, run, *codec, &mut out) {
            Ok(true) => {}
            Ok(false) => return,
            Err(err) => return tx.send_err(err),
        }
    }
}

/// One decode in a one-pass extract, keyed by the entry it starts at.
enum Pass {
    /// A symlink: announced, no bytes.
    Nothing(SubtreeMember),
    /// A run through its last wanted member, and the wanted members by entry.
    Run {
        run: Vec<usize>,
        codec: Option<Codec>,
        wanted: HashMap<usize, SubtreeMember>,
    },
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use jiff::tz::TimeZone;

    use super::super::super::source::BytesSource;
    use super::super::golden::fixture_bytes;
    use super::*;

    /// A consumer that wants only `want` and leaves after `patience` dropped
    /// chunks, counting what the producer did.
    struct Leaving {
        want: usize,
        patience: usize,
        asked: Cell<usize>,
        begun: Vec<usize>,
    }

    impl RunOut for Leaving {
        fn begin(&mut self, index: usize) -> Option<bool> {
            self.begun.push(index);
            (index == self.want).then_some(true)
        }

        fn chunk(&mut self, _chunk: Vec<u8>) -> bool {
            true
        }

        fn closed(&self) -> bool {
            self.asked.set(self.asked.get() + 1);
            self.asked.get() > self.patience
        }
    }

    /// The discard loop asks after every dropped chunk and stops the moment the
    /// consumer is gone: 8 MB of solid prefix is 62 chunks, and a consumer gone
    /// after three costs four, never the rest, nor the wanted member's start.
    /// Both routes share it (a single read and the one-pass extract).
    #[test]
    fn the_discard_loop_stops_once_the_consumer_left() {
        let source = BytesSource::new(fixture_bytes("cmdr5_solid_prefix.rar"));
        let (_, parsed) = super::super::parse_in(&source, &TimeZone::UTC).expect("parse");
        let entries = &parsed.0;
        let want = entries.iter().position(|e| e.name == "want/notes.txt").expect("member");
        let Plan::Data { run, codec } = plan(entries, want).expect("a plan") else {
            panic!("data");
        };
        let mut out = Leaving {
            want,
            patience: 3,
            asked: Cell::new(0),
            begun: Vec::new(),
        };
        let going = serve_run(&source, entries, &run, codec, &mut out).expect("no error");
        assert!(!going, "the run reports the consumer gone");
        assert_eq!(out.asked.get(), 4, "asked once per dropped chunk, then stopped");
        assert_eq!(out.begun, [run[0]], "the wanted member never started");
    }
}
