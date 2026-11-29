//! Reading RAR entries: what a read can serve ([`plan`]), the reader
//! ([`serve`]: stored data, or compressed data through `decode.rs`, decrypted
//! through `crypto.rs` on the way), and the one-pass subtree producer
//! ([`stream_subtree`]).
//!
//! A read serves stored or compressed data, encrypted or not, solid groups
//! included (a solid member decodes from its group's start, the members before
//! it discarded through the same decoder), and across a multi-volume set's
//! parts (`volumes::Parts`, each part opened by name as a segment needs it: a
//! part gone since the listing is `MissingVolume`). Everything else is refused
//! typed before a byte moves: a file split into a part the set never reaches
//! and an entry of unknown size are `Unsupported`, and so is a solid member
//! whose group holds one before it; so are a cipher we can't
//! decrypt and the algorithms `decode.rs` refuses by name, and the caps are
//! `TooLarge`. An encrypted entry with no password is `Encrypted`. A hard link
//! with no earlier regular file to point at, a solid member with no group to
//! continue, and an entry whose sizes disagree are `Corrupt`.

use std::collections::{BTreeMap, HashMap};

use zeroize::Zeroizing;

use super::super::error::ArchiveError;
use super::super::extract::{SubtreeMember, SubtreeTx};
use super::super::reader::{CHUNK_SIZE, ChunkTx};
use super::checksum::Verifier;
use super::crypto::{self, BLOCK, Cbc, CipherKey, KeyRing};
use super::decode::{self, Codec, Unpacker};
use super::entry::{Encryption, Entry, Kind, Segment};
use super::v5::ENCRYPTION_TWEAKED;
use super::vint::corrupt;
use super::volumes::Parts;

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

/// What reading the entry at `index` would stream, or the typed reason it
/// can't. `has_password` says whether a password came with the read: an
/// encrypted entry without one is `Encrypted` (the prompt), but only for a
/// cipher this reader can decrypt.
pub(super) fn plan(entries: &[Entry], index: usize, has_password: bool) -> Result<Plan, ArchiveError> {
    let entry = entries
        .get(index)
        .ok_or_else(|| corrupt("an entry index out of range"))?;
    match entry.kind {
        Kind::Symlink => Ok(Plan::Nothing),
        Kind::Dir => Err(ArchiveError::IsADirectory(entry.name.clone())),
        Kind::HardLink(None) => Err(corrupt("a hard link whose target isn't an earlier regular file")),
        // The walk resolved it to an earlier regular file, so this can't chain.
        Kind::HardLink(Some(target)) => data_plan(entries, target, has_password),
        Kind::File => data_plan(entries, index, has_password),
    }
}

fn data_plan(entries: &[Entry], index: usize, has_password: bool) -> Result<Plan, ArchiveError> {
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
            .checked_add(servable_size(member, at == index, has_password)?)
            .ok_or_else(|| corrupt("a solid group whose sizes overflow"))?;
        members.push((member.method, member.packed_size));
    }
    let codec = decode::codec_for_run(&members, total)?;
    // A stored entry's packed bytes ARE the file (plus, encrypted, the padding
    // to a whole AES block), so a size that disagrees is a lie in the header;
    // refusing it keeps a read from delivering more (or less) than the listing
    // promised.
    if codec.is_none() {
        let size = entry.size.unwrap_or(0);
        let fits = match entry.encryption {
            None => entry.packed_size == size,
            Some(_) => entry.packed_size >= size && entry.packed_size - size < BLOCK as u64,
        };
        if !fits {
            return Err(corrupt("a stored entry whose packed and unpacked sizes differ"));
        }
    }
    Ok(Plan::Data { run, codec })
}

/// The unpacked size of a run member, or why a decode can't pass through it
/// (`target` says whether it's the entry being read, for the message).
fn servable_size(entry: &Entry, target: bool, has_password: bool) -> Result<u64, ArchiveError> {
    let what = |what: &str| {
        ArchiveError::Unsupported(if target {
            format!("a RAR entry {what}")
        } else {
            format!("a RAR solid group holding an entry {what}")
        })
    };
    if entry.split_after {
        return Err(what("continuing in a part the set never reaches"));
    }
    if let Some(encryption) = &entry.encryption {
        match encryption {
            Encryption::Rar5(record) if record.version != 0 => {
                return Err(what("in a cipher this reader doesn't know"));
            }
            Encryption::Rar5(record) => crypto::check_rar5_cost(record.kdf_count)?,
            // RAR 2.0 and older wrote their own ciphers, which this reader
            // can't decrypt: never a prompt for a password it couldn't use.
            Encryption::Rar4 { unp_ver, .. } if *unp_ver < 29 => return Err(what("in RAR 2.0's cipher")),
            Encryption::Rar4 { salt: None, .. } => return Err(what("encrypted without a salt")),
            Encryption::Rar4 { .. } => {}
        }
        // AES-CBC data is whole blocks; anything else isn't AES output.
        if !entry.packed_size.is_multiple_of(BLOCK as u64) {
            return Err(corrupt("encrypted data that isn't whole AES blocks"));
        }
        if !has_password {
            return Err(ArchiveError::Encrypted);
        }
    }
    // An unknown size lists as 0, and every consumer holds a read to the size
    // its listing promised (the copy engine fails a stream that runs past it),
    // so serving the real bytes would break that promise; inside a solid group
    // it would also leave the next member's start unknown. libarchive refuses
    // these too.
    entry.size.ok_or_else(|| what("of unknown size"))
}

/// How one encrypted member decrypts, derived before its run starts.
#[derive(Clone)]
pub(super) struct Crypt {
    key: CipherKey,
    /// RAR 5's hash key, when the header stored tweaked checksums.
    tweak: Option<Zeroizing<[u8; 32]>>,
    /// A password check already proved the password; without one, a member
    /// that fails to decode or verify had the wrong one.
    proven: bool,
}

/// The decryption for each member of `run` (`None` for an unencrypted one),
/// derived through `ring`: `WrongPassword` when a member's password check says
/// so, before anything streams. `ring` is `None` when no password came, which
/// `plan` already refused for an encrypted member.
pub(super) fn crypts_for(
    entries: &[Entry],
    run: &[usize],
    mut ring: Option<&mut KeyRing<'_>>,
) -> Result<Vec<Option<Crypt>>, ArchiveError> {
    run.iter()
        .map(|&at| {
            let entry = entries.get(at).ok_or_else(|| corrupt("an entry index out of range"))?;
            let Some(encryption) = &entry.encryption else {
                return Ok(None);
            };
            let ring = ring.as_deref_mut().ok_or(ArchiveError::Encrypted)?;
            match encryption {
                Encryption::Rar5(record) => {
                    let keys = ring.rar5(&record.salt, record.kdf_count)?;
                    let verdict = record.check.and_then(|check| crypto::rar5_check_verdict(&check, keys));
                    if verdict == Some(false) {
                        return Err(ArchiveError::WrongPassword);
                    }
                    Ok(Some(Crypt {
                        key: CipherKey::rar5(keys, record.iv),
                        tweak: (record.flags & ENCRYPTION_TWEAKED != 0).then(|| keys.hash_key.clone()),
                        proven: verdict == Some(true),
                    }))
                }
                Encryption::Rar4 { salt: Some(salt), .. } => Ok(Some(Crypt {
                    key: CipherKey::rar4(ring.rar4(salt)?),
                    tweak: None,
                    proven: false,
                })),
                Encryption::Rar4 { salt: None, .. } => Err(ArchiveError::Unsupported(
                    "a RAR entry encrypted without a salt".to_string(),
                )),
            }
        })
        .collect()
}

/// A decode or checksum failure on a member whose password nothing proved is
/// the password's fault: a wrong key feeds the decoder noise, which usually
/// fails long before the checksum would.
fn blame_the_password(err: ArchiveError, crypts: &[Option<Crypt>]) -> ArchiveError {
    let unproven = crypts.iter().flatten().any(|crypt| !crypt.proven);
    match err {
        ArchiveError::Corrupt(_) if unproven => ArchiveError::WrongPassword,
        other => other,
    }
}

/// Streams what `plan` says through `tx` in ≤ [`CHUNK_SIZE`] chunks, checksum
/// verified, decrypting with `password` (the key derivation stops if the
/// consumer leaves). `Ok(false)` when the consumer left.
pub(super) fn serve(
    parts: &Parts<'_>,
    entries: &[Entry],
    plan: &Plan,
    password: Option<&str>,
    tx: &ChunkTx,
) -> Result<bool, ArchiveError> {
    let Plan::Data { run, codec } = plan else {
        return Ok(true);
    };
    let target = *run.last().ok_or_else(|| corrupt("a decode of no members"))?;
    let closed = || tx.is_closed();
    let mut ring = password.map(|password| KeyRing::new(password, &closed));
    let crypts = crypts_for(entries, run, ring.as_mut())?;
    let mut out = Deliver {
        target,
        send: |chunk| tx.send(chunk),
        closed: || tx.is_closed(),
    };
    serve_run(parts, entries, run, *codec, &crypts, &mut out)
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
    fn new(entry: &Entry, size: u64, crypt: Option<&Crypt>) -> Self {
        let tweak = crypt.and_then(|crypt| crypt.tweak.clone());
        Self {
            verifier: Some(Verifier::new(entry.checksums).tweaked(tweak)),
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
/// decoder, each member decrypted per `crypts` (one per member), handing each
/// member to `out`: the ones it wants delivered checksum verified, the rest
/// decoded and dropped (they advance the solid dictionary), asking `out` per
/// dropped chunk whether anyone is still listening. `Ok(false)` when the
/// consumer left.
fn serve_run(
    parts: &Parts<'_>,
    entries: &[Entry],
    run: &[usize],
    codec: Option<Codec>,
    crypts: &[Option<Crypt>],
    out: &mut dyn RunOut,
) -> Result<bool, ArchiveError> {
    unpack_run(parts, entries, run, codec, crypts, out).map_err(|err| blame_the_password(err, crypts))
}

fn unpack_run(
    parts: &Parts<'_>,
    entries: &[Entry],
    run: &[usize],
    codec: Option<Codec>,
    crypts: &[Option<Crypt>],
    out: &mut dyn RunOut,
) -> Result<bool, ArchiveError> {
    let members = run
        .iter()
        .map(|at| entries.get(*at).ok_or_else(|| corrupt("an entry index out of range")))
        .collect::<Result<Vec<&Entry>, ArchiveError>>()?;
    if crypts.len() != members.len() {
        return Err(corrupt("a run whose decryption doesn't match its members"));
    }
    // `plan` refused an unknown size.
    let sizes = members
        .iter()
        .map(|entry| entry.size.ok_or_else(|| corrupt("an entry of unknown size")))
        .collect::<Result<Vec<u64>, ArchiveError>>()?;
    let mut packed: Vec<Packed<'_>> = members
        .iter()
        .zip(crypts)
        .map(|(entry, crypt)| Packed::new(parts, entry, crypt.as_ref()))
        .collect();
    let Some(codec) = codec else {
        // Stored data is a run of one, and nothing to discard.
        let (Some(&index), [entry], [size], [packed], [crypt]) =
            (run.first(), &members[..], &sizes[..], &mut packed[..], crypts)
        else {
            return Err(corrupt("a stored entry in a solid group"));
        };
        return match out.begin(index) {
            None => Ok(true),
            Some(false) => Ok(false),
            Some(true) => copy_stored(packed, *size, Checked::new(entry, *size, crypt.as_ref()), out),
        };
    };
    // Encrypted members are padded to whole AES blocks, which a decoder
    // reading the run as one stream must not see.
    let padded: Vec<bool> = crypts.iter().map(Option::is_some).collect();
    let mut read = |member: usize, buf: &mut [u8]| match packed.get_mut(member) {
        Some(packed) => packed.read(buf),
        None => Ok(0),
    };
    let mut unpacker = Unpacker::new(codec, sizes.clone(), &padded, &mut read)?;
    for (((&index, entry), &size), crypt) in run.iter().zip(&members).zip(&sizes).zip(crypts) {
        let going = match out.begin(index) {
            Some(false) => return Ok(false),
            Some(true) => {
                let mut checked = Checked::new(entry, size, crypt.as_ref());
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

/// Streams `size` bytes of stored data in ≤ [`CHUNK_SIZE`] chunks (encrypted
/// data's padding past them is never read).
fn copy_stored(
    packed: &mut Packed<'_>,
    size: u64,
    mut checked: Checked,
    out: &mut dyn RunOut,
) -> Result<bool, ArchiveError> {
    if size == 0 {
        checked.empty()?;
        return Ok(true);
    }
    let mut left = size;
    while left > 0 {
        let mut chunk = vec![0u8; left.min(CHUNK_SIZE as u64) as usize];
        let mut filled = 0;
        while filled < chunk.len() {
            match packed.read(&mut chunk[filled..])? {
                0 => return Err(corrupt("stored data shorter than its size")),
                n => filled += n,
            }
        }
        left -= chunk.len() as u64;
        checked.pass(&chunk)?;
        if !out.chunk(chunk) {
            return Ok(false);
        }
    }
    Ok(true)
}

/// An entry's packed data, read front to back across its segments (one per
/// part of a multi-volume set it's stored in) and decrypted on the way when
/// it's encrypted. The packed bytes of every part but a split file's last
/// are checked against that part's own checksums as they pass.
struct Packed<'a> {
    parts: &'a Parts<'a>,
    segments: &'a [Segment],
    /// The segment being read, and where in its part.
    at: usize,
    offset: u64,
    left_in_segment: u64,
    /// The packed bytes left, every segment's together.
    remaining: u64,
    /// The current segment's packed checksums, when it has its own.
    segment_check: Option<Verifier>,
    /// AES-CBC over the data, continuing block to block (and part to part).
    /// `plan` made sure the data is whole blocks, so each read hands out whole
    /// blocks.
    cipher: Option<Cbc>,
    /// Decrypted bytes of a block a short buffer couldn't take.
    spare: Vec<u8>,
}

impl<'a> Packed<'a> {
    fn new(parts: &'a Parts<'a>, entry: &'a Entry, crypt: Option<&Crypt>) -> Self {
        let mut packed = Self {
            parts,
            segments: &entry.segments,
            at: 0,
            offset: 0,
            left_in_segment: 0,
            remaining: entry.packed_size,
            segment_check: None,
            cipher: crypt.map(|crypt| crypt.key.decryptor()),
            spare: Vec::new(),
        };
        packed.enter(0);
        packed
    }

    /// Starts reading the segment at `at`.
    fn enter(&mut self, at: usize) {
        self.at = at;
        let segment = self.segments.get(at);
        self.offset = segment.map_or(0, |segment| segment.offset);
        self.left_in_segment = segment.map_or(0, |segment| segment.len);
        // Plain checksums of the stored (for encrypted data, still encrypted)
        // bytes, never tweaked: only the last part's header carries the
        // tweak flag, for the whole file's.
        self.segment_check = segment.and_then(|segment| segment.packed).map(Verifier::new);
    }

    /// Moves past a used-up segment, checking its packed bytes. `false` when
    /// it was the last.
    fn next_segment(&mut self) -> Result<bool, ArchiveError> {
        if let Some(check) = self.segment_check.take() {
            check.finish()?;
        }
        if self.at + 1 >= self.segments.len() {
            return Ok(false);
        }
        self.enter(self.at + 1);
        Ok(true)
    }
}

impl Packed<'_> {
    /// Fills up to `buf.len()` bytes; `0` only once the data is used up. A file
    /// that ends first (a data area the header said runs past the end) is
    /// `Corrupt`.
    fn read(&mut self, buf: &mut [u8]) -> Result<usize, ArchiveError> {
        if !self.spare.is_empty() {
            let n = self.spare.len().min(buf.len());
            buf[..n].copy_from_slice(&self.spare[..n]);
            self.spare.drain(..n);
            return Ok(n);
        }
        if self.cipher.is_none() {
            return self.read_raw(buf);
        }
        let whole = (self.remaining.min(buf.len() as u64) as usize) / BLOCK * BLOCK;
        if whole == 0 {
            if self.remaining == 0 || buf.is_empty() {
                return Ok(0);
            }
            // A buffer shorter than a block: decrypt one and keep the rest.
            let mut block = [0u8; BLOCK];
            self.fill(&mut block)?;
            let n = buf.len();
            buf.copy_from_slice(&block[..n]);
            self.spare = block[n..].to_vec();
            return Ok(n);
        }
        self.fill(&mut buf[..whole])?;
        Ok(whole)
    }

    /// Fills `buf` (whole blocks) and decrypts it.
    fn fill(&mut self, buf: &mut [u8]) -> Result<(), ArchiveError> {
        let mut filled = 0;
        while filled < buf.len() {
            match self.read_raw(&mut buf[filled..])? {
                0 => return Err(corrupt("encrypted data that isn't whole AES blocks")),
                n => filled += n,
            }
        }
        if let Some(cipher) = self.cipher.as_mut() {
            cipher.decrypt(buf);
        }
        Ok(())
    }

    fn read_raw(&mut self, buf: &mut [u8]) -> Result<usize, ArchiveError> {
        while self.left_in_segment == 0 {
            if self.remaining == 0 || buf.is_empty() || !self.next_segment()? {
                return Ok(0);
            }
        }
        let want = self.left_in_segment.min(buf.len() as u64) as usize;
        let volume = self.segments[self.at].volume;
        let n = self.parts.read_at(volume, self.offset, &mut buf[..want])?;
        if n == 0 {
            return Err(corrupt("an entry's data running past the end of the file"));
        }
        if let Some(check) = self.segment_check.as_mut() {
            check.update(&buf[..n]);
        }
        self.offset += n as u64;
        self.left_in_segment -= n as u64;
        self.remaining -= n as u64;
        // The last byte of a part's run settles its checksum before any of it
        // can decode into delivered bytes past the next read.
        if self.left_in_segment == 0 {
            self.next_segment()?;
        }
        Ok(n)
    }
}

/// One-pass subtree extract: every member in `wanted` (each paired with the
/// entry index the tree kept for its path), in archive order, decrypted with
/// `password`.
///
/// Every member is planned, and every key derived and checked, BEFORE the first
/// one is sent, so a subtree holding one entry this reader can't serve (or one
/// a password check refuses) fails typed without writing anything, and no
/// wanted member is ever skipped. Each solid group decodes ONCE, from its start
/// through its last wanted member, delivering the wanted members and dropping
/// the rest; an entry outside a solid group is a seek and a read (plus a decode
/// of its own data), and unwanted ones cost nothing. Hard links and file copies
/// go after the pass, each re-reading its target (from its group's start, when
/// that's solid: rare, since only `rar -oh` makes them).
pub(super) fn stream_subtree(
    parts: &Parts<'_>,
    entries: &[Entry],
    wanted: Vec<(usize, SubtreeMember)>,
    password: Option<&str>,
    tx: &SubtreeTx,
) {
    let closed = || tx.is_closed();
    let mut ring = password.map(|password| KeyRing::new(password, &closed));
    if let Err(err) = plan_and_stream(parts, entries, wanted, ring.as_mut(), tx) {
        tx.send_err(err);
    }
}

fn plan_and_stream(
    parts: &Parts<'_>,
    entries: &[Entry],
    wanted: Vec<(usize, SubtreeMember)>,
    mut ring: Option<&mut KeyRing<'_>>,
    tx: &SubtreeTx,
) -> Result<(), ArchiveError> {
    let has_password = ring.is_some();
    let mut passes: BTreeMap<usize, Pass> = BTreeMap::new();
    let mut links = Vec::new();
    for (index, member) in wanted {
        let plan = plan(entries, index, has_password)?;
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
                    return Err(corrupt("a link and a solid group starting at one entry"));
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
    // Every key, before the first byte goes out (the ring derives each salt once).
    let mut runs = Vec::new();
    for pass in passes.into_values() {
        runs.push(match pass {
            Pass::Nothing(member) => (Pass::Nothing(member), Vec::new()),
            Pass::Run { run, codec, wanted } => {
                let crypts = crypts_for(entries, &run, ring.as_deref_mut())?;
                (Pass::Run { run, codec, wanted }, crypts)
            }
        });
    }
    links.sort_by_key(|(index, _, _)| *index);
    let mut link_runs = Vec::new();
    for (_, plan, member) in links {
        let crypts = match &plan {
            Plan::Data { run, .. } => crypts_for(entries, run, ring.as_deref_mut())?,
            Plan::Nothing => Vec::new(),
        };
        link_runs.push((plan, member, crypts));
    }

    for (pass, crypts) in runs {
        let going = match pass {
            Pass::Nothing(member) => tx.send_member(member),
            Pass::Run { run, codec, wanted } => {
                serve_run(parts, entries, &run, codec, &crypts, &mut ToSubtree { tx, wanted })?
            }
        };
        if !going {
            return Ok(());
        }
    }
    for (plan, member, crypts) in link_runs {
        if !tx.send_member(member) {
            return Ok(());
        }
        let Plan::Data { run, codec } = &plan else {
            continue;
        };
        let mut out = Deliver {
            target: run[run.len() - 1],
            send: |chunk| tx.send_chunk(chunk),
            closed: || tx.is_closed(),
        };
        if !serve_run(parts, entries, run, *codec, &crypts, &mut out)? {
            return Ok(());
        }
    }
    Ok(())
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
        let (_, parsed) = super::super::parse_in(&source, "", &TimeZone::UTC, None).expect("parse");
        let entries = &parsed.entries();
        let want = entries.iter().position(|e| e.name == "want/notes.txt").expect("member");
        let Plan::Data { run, codec } = plan(entries, want, false).expect("a plan") else {
            panic!("data");
        };
        let mut out = Leaving {
            want,
            patience: 3,
            asked: Cell::new(0),
            begun: Vec::new(),
        };
        let names = [String::new()];
        let parts = Parts::new(&source, &names);
        let going = serve_run(&parts, entries, &run, codec, &vec![None; run.len()], &mut out).expect("no error");
        assert!(!going, "the run reports the consumer gone");
        assert_eq!(out.asked.get(), 4, "asked once per dropped chunk, then stopped");
        assert_eq!(out.begun, [run[0]], "the wanted member never started");
    }
}
