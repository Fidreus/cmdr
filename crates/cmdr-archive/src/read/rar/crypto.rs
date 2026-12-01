// Portions (the RAR 4 key derivation's layout in `rar4_key` and `Sha1Stream`) follow
// rarchive's `src/rar4/crypt.rs`, Copyright (c) 2026 Özer Güzel (gelenmedya),
// SPDX-License-Identifier: MIT. Credited in `scripts/check/checks/third-party-vendored.json`.

//! RAR encryption, decrypt-only: RAR 5's AES-256 and RAR 2.9–4.x's AES-128.
//!
//! - **RAR 5** (technote § "Archive encryption header" and "File encryption
//!   record"): PBKDF2-HMAC-SHA256 over the password (UTF-8, at most 127
//!   characters) and a 16-byte salt, `2^lg2_count` iterations. The SAME chain
//!   run 16 iterations further gives the hash key (for tweaked checksums) and 16
//!   more the password check, so [`Rar5Keys`] comes from one loop, ❌ never three
//!   PBKDF2 calls (three times the work). AES-256-CBC, the IV in the record.
//! - **RAR 4** (RAR 2.9 and later): SHA-1 over 2^18 rounds of
//!   `UTF-16LE(password, at most 127 characters) + 8-byte salt`, each round
//!   followed by its 3-byte counter; one IV byte every 2^14 rounds, the key the
//!   final digest's words byte-swapped. RAR 2.9's SHA-1 hashed whole 64-byte
//!   blocks straight from that buffer and left their message schedule's last 16
//!   words in it, so key material of 64 bytes or more (28+ characters) changes
//!   between rounds; [`Sha1Stream`] reproduces that. The derivation's layout
//!   follows rarchive's `src/rar4/crypt.rs` (MIT,
//!   <https://github.com/gelenmedya/rarchive>, credited in
//!   `scripts/check/checks/third-party-vendored.json`).
//!
//! Both loops run on the hash crates' raw compression functions
//! (`sha2::block_api::compress256`, `sha1::block_api::compress`): HMAC over a
//! one-block message is two compressions once its key pads are compressed, and
//! the generic `Digest` plumbing would cost more than the hashing, unoptimized
//! in a debug build most of all.
//!
//! Every key lives in `Zeroizing`, and a [`KeyRing`] derives each `(salt,
//! cost)` once per operation, capped ([`RAR_KDF_MAX_DERIVATIONS`]) and
//! cancellable. ❌ Never log a password, salt, or key.

use aes::cipher::{Array, BlockModeDecrypt, KeyIvInit};
use sha2::Digest;
use sha2::block_api::compress256;
use zeroize::Zeroizing;

use super::super::error::ArchiveError;
use super::super::format::{RAR_KDF_MAX_DERIVATIONS, RAR_KDF_MAX_LG2_COUNT};

/// RAR uses at most this many characters of a password, in both formats.
const MAX_PASSWORD_CHARS: usize = 127;
/// RAR 4's SHA-1 rounds.
const RAR4_ROUNDS: u32 = 1 << 18;
/// The KDF loops ask whether anyone still waits every this many rounds.
const CANCEL_EVERY: u32 = 4096;

/// SHA-256's initial state (FIPS 180-4 § 5.3.3).
const SHA256_H0: [u32; 8] = [
    0x6a09_e667,
    0xbb67_ae85,
    0x3c6e_f372,
    0xa54f_f53a,
    0x510e_527f,
    0x9b05_688c,
    0x1f83_d9ab,
    0x5be0_cd19,
];
/// SHA-1's initial state (FIPS 180-4 § 5.3.1).
const SHA1_H0: [u32; 5] = [0x6745_2301, 0xefcd_ab89, 0x98ba_dcfe, 0x1032_5476, 0xc3d2_e1f0];

/// What RAR 5's key chain gives for one `(salt, lg2_count)`.
#[cfg_attr(feature = "fuzzing", derive(Clone))]
pub(super) struct Rar5Keys {
    /// The AES-256 key.
    pub key: Zeroizing<[u8; 32]>,
    /// The HMAC key tweaked checksums are converted with.
    pub hash_key: Zeroizing<[u8; 32]>,
    /// The password check, folded to 8 bytes.
    pub check: [u8; 8],
}

/// RAR 4's AES-128 key and CBC start value for one salt.
#[cfg_attr(feature = "fuzzing", derive(Clone))]
pub(super) struct Rar4Key {
    pub key: Zeroizing<[u8; 16]>,
    pub iv: [u8; 16],
}

/// A password check value from a header (RAR 5's 12 bytes: the 8-byte check
/// plus the first 4 bytes of its SHA-256), judged against derived keys.
///
/// `None` when it can't judge: the value is all zeros, or its own SHA-256 tail
/// doesn't match (a damaged value proves nothing about the password). Then the
/// data's checksum, or the decoder, decides later.
pub(super) fn rar5_check_verdict(stored: &[u8; 12], keys: &Rar5Keys) -> Option<bool> {
    if stored.iter().all(|b| *b == 0) {
        return None;
    }
    let tail = sha2::Sha256::digest(&stored[..8]);
    if tail[..4] != stored[8..] {
        return None;
    }
    Some(stored[..8] == keys.check)
}

/// HMAC-SHA256 under one key, its inner and outer pads compressed once, for
/// messages of at most 55 bytes (one block each way).
struct HmacSha256 {
    inner: Zeroizing<[u32; 8]>,
    outer: Zeroizing<[u32; 8]>,
}

impl HmacSha256 {
    /// The longest message [`Self::mac`] takes: what fits one block with
    /// SHA-256's padding.
    const MAX_MESSAGE: usize = 55;

    fn new(key: &[u8]) -> Self {
        // RFC 2104: a key longer than the block is hashed first.
        let mut padded = Zeroizing::new([0u8; 64]);
        if key.len() > 64 {
            padded[..32].copy_from_slice(&sha2::Sha256::digest(key));
        } else {
            padded[..key.len()].copy_from_slice(key);
        }
        let pad = |byte: u8| {
            let mut block = Zeroizing::new([0u8; 64]);
            for (out, key) in block.iter_mut().zip(padded.iter()) {
                *out = key ^ byte;
            }
            let mut state = Zeroizing::new(SHA256_H0);
            compress256(&mut state, &[*block]);
            state
        };
        Self {
            inner: pad(0x36),
            outer: pad(0x5c),
        }
    }

    /// HMAC of `message` (at most [`Self::MAX_MESSAGE`] bytes) into `out`.
    fn mac(&self, message: &[u8], out: &mut [u8; 32]) {
        debug_assert!(message.len() <= Self::MAX_MESSAGE);
        let mut block = Zeroizing::new([0u8; 64]);
        let len = message.len().min(Self::MAX_MESSAGE);
        let inner = self.finish(&self.inner, &message[..len], &mut block);
        let mut digest = Zeroizing::new([0u8; 32]);
        write_be(&inner[..], &mut digest[..]);
        let outer = self.finish(&self.outer, &digest[..], &mut block);
        write_be(&outer[..], out);
    }

    /// The state after `prefix` (a compressed pad) and a one-block `message`.
    fn finish(&self, prefix: &[u32; 8], message: &[u8], block: &mut [u8; 64]) -> Zeroizing<[u32; 8]> {
        block.fill(0);
        block[..message.len()].copy_from_slice(message);
        block[message.len()] = 0x80;
        // The pad's block plus the message, in bits.
        block[56..].copy_from_slice(&((64 + message.len() as u64) * 8).to_be_bytes());
        let mut state = Zeroizing::new(*prefix);
        compress256(&mut state, &[*block]);
        state
    }
}

/// Writes SHA state words big-endian, as the digest reads.
fn write_be(words: &[u32], out: &mut [u8]) {
    for (bytes, word) in out.as_chunks_mut::<4>().0.iter_mut().zip(words) {
        bytes.copy_from_slice(&word.to_be_bytes());
    }
}

/// The part of a password RAR 5 hashes: its first [`MAX_PASSWORD_CHARS`]
/// characters, UTF-8.
fn rar5_password(password: &str) -> String {
    password.chars().take(MAX_PASSWORD_CHARS).collect()
}

/// RAR 5's PBKDF2 chain past U1: the block the next HMAC compresses (the
/// current U, then its inner digest, over a fixed padding tail) and the XOR of
/// every U so far, as SHA-256 state words.
struct Rar5Chain {
    block: [u8; 64],
    acc: [u32; 8],
    /// Scratch for one compression.
    state: [u32; 8],
}

/// Writes SHA-256 state words big-endian over the first 32 bytes of `block`,
/// unrolled (see [`rar5_keys`]).
fn write_state(state: &[u32; 8], block: &mut [u8; 64]) {
    macro_rules! word {
        ($($i:literal)*) => {$(
            block[$i * 4] = (state[$i] >> 24) as u8;
            block[$i * 4 + 1] = (state[$i] >> 16) as u8;
            block[$i * 4 + 2] = (state[$i] >> 8) as u8;
            block[$i * 4 + 3] = state[$i] as u8;
        )*};
    }
    word!(0 1 2 3 4 5 6 7);
}

impl Rar5Chain {
    fn new(u1: &[u8; 32]) -> Self {
        let mut block = [0u8; 64];
        block[..32].copy_from_slice(u1);
        block[32] = 0x80;
        // The pad's block plus the 32-byte message, in bits.
        block[56..].copy_from_slice(&((64u64 + 32) * 8).to_be_bytes());
        let mut acc = [0u32; 8];
        for (word, bytes) in acc.iter_mut().zip(u1.as_chunks::<4>().0) {
            *word = u32::from_be_bytes(*bytes);
        }
        Self {
            block,
            acc,
            state: [0; 8],
        }
    }

    /// The next U: HMAC of the current one, folded into the accumulator.
    /// The scratch state lives in the chain, so the `Zeroizing` around it wipes
    /// it once at the end rather than every step.
    fn step(&mut self, mac: &HmacSha256) {
        self.state = *mac.inner;
        compress256(&mut self.state, std::slice::from_ref(&self.block));
        write_state(&self.state, &mut self.block);
        self.state = *mac.outer;
        compress256(&mut self.state, std::slice::from_ref(&self.block));
        write_state(&self.state, &mut self.block);
        macro_rules! fold {
            ($($i:literal)*) => {$( self.acc[$i] ^= self.state[$i]; )*};
        }
        fold!(0 1 2 3 4 5 6 7);
    }

    /// The accumulator so far, as digest bytes.
    fn write_acc(&self, out: &mut [u8; 32]) {
        write_be(&self.acc, out);
    }
}

impl zeroize::Zeroize for Rar5Chain {
    fn zeroize(&mut self) {
        zeroize::Zeroize::zeroize(&mut self.block);
        zeroize::Zeroize::zeroize(&mut self.acc);
        zeroize::Zeroize::zeroize(&mut self.state);
    }
}

/// RAR 5's key chain for `password` over `salt` (at most 51 bytes; RAR's are
/// 16), `2^lg2_count` iterations (see the module docs). `Err` with an
/// interrupted I/O error when `cancelled` says the consumer left.
pub(super) fn rar5_keys(
    password: &str,
    salt: &[u8],
    lg2_count: u8,
    cancelled: &dyn Fn() -> bool,
) -> Result<Rar5Keys, ArchiveError> {
    let pass: Zeroizing<String> = Zeroizing::new(rar5_password(password));
    let mac = HmacSha256::new(pass.as_bytes());
    let count = 1u32 << lg2_count;

    // U1 = HMAC(salt ‖ INT(1)), then each U the HMAC of the one before.
    let mut first = Zeroizing::new(salt.to_vec());
    first.extend_from_slice(&1u32.to_be_bytes());
    let mut u1 = Zeroizing::new([0u8; 32]);
    mac.mac(&first, &mut u1);

    // Every later U is the HMAC of a 32-byte message, so both of its blocks
    // (the message, then the inner digest) are 32 bytes plus the SAME padding:
    // one block buffer whose tail never changes, its head rewritten in place.
    // The chain stays in state words (the XOR folds them as words), and every
    // step is unrolled over literal indices: the test build doesn't optimize
    // this crate, where a byte-iterator loop cost ~1 µs a step.
    let mut chain = Zeroizing::new(Rar5Chain::new(&u1));
    let mut key = Zeroizing::new([0u8; 32]);
    let mut hash_key = Zeroizing::new([0u8; 32]);
    let mut check = Zeroizing::new([0u8; 32]);
    // Iteration `i` (1-based) has just been folded into the accumulator.
    for i in 1..=count + 32 {
        if i == count {
            chain.write_acc(&mut key);
        } else if i == count + 16 {
            chain.write_acc(&mut hash_key);
        } else if i == count + 32 {
            chain.write_acc(&mut check);
            break;
        }
        if i % CANCEL_EVERY == 0 && cancelled() {
            return Err(interrupted());
        }
        chain.step(&mac);
    }
    let mut folded = [0u8; 8];
    for (i, b) in check.iter().enumerate() {
        folded[i % 8] ^= b;
    }
    Ok(Rar5Keys {
        key,
        hash_key,
        check: folded,
    })
}

/// A RAR 5 CRC32 as a header records it under "tweaked checksums" (encryption
/// flag 0x2): HMAC-SHA256 over its four little-endian bytes, XOR-folded back to
/// 32 bits.
pub(super) fn tweak_crc32(hash_key: &[u8; 32], crc: u32) -> u32 {
    let mut digest = [0u8; 32];
    HmacSha256::new(hash_key).mac(&crc.to_le_bytes(), &mut digest);
    digest
        .iter()
        .enumerate()
        .fold(0, |folded, (i, b)| folded ^ (u32::from(*b) << ((i & 3) * 8)))
}

/// A BLAKE2sp digest as a header records it under tweaked checksums.
pub(super) fn tweak_blake2sp(hash_key: &[u8; 32], digest: &[u8; 32]) -> [u8; 32] {
    let mut out = [0u8; 32];
    HmacSha256::new(hash_key).mac(digest, &mut out);
    out
}

/// SHA-1 over a stream, the way RAR 2.9's hashed its key material: a whole
/// 64-byte block of the caller's buffer is hashed in place, which leaves the
/// last 16 words of its message schedule in it (little-endian). Only the KDF's
/// own buffer goes through [`Self::update_in_place`].
struct Sha1Stream {
    state: [u32; 5],
    buffer: Zeroizing<[u8; 64]>,
    buffered: usize,
    total: u64,
}

impl Sha1Stream {
    fn new() -> Self {
        Self {
            state: SHA1_H0,
            buffer: Zeroizing::new([0u8; 64]),
            buffered: 0,
            total: 0,
        }
    }

    /// Hashes `data`, rewriting every block it hashes straight from `data`.
    fn update_in_place(&mut self, data: &mut [u8]) {
        self.total += data.len() as u64;
        let mut at = 0;
        if self.buffered + data.len() >= 64 {
            // The block SHA-1's own buffer completes.
            at = 64 - self.buffered;
            self.buffer[self.buffered..].copy_from_slice(&data[..at]);
            sha1::block_api::compress(&mut self.state, &[*self.buffer]);
            self.buffered = 0;
            // Whole blocks straight from `data`.
            while at + 64 <= data.len() {
                // Hashed and rewritten where it lies: no copy of key material
                // is left on the stack.
                let (block, _) = data[at..].split_first_chunk_mut::<64>().expect("a whole block");
                sha1::block_api::compress(&mut self.state, std::slice::from_ref(block));
                rewrite_block(block);
                at += 64;
            }
        }
        let rest = &data[at..];
        self.buffer[self.buffered..self.buffered + rest.len()].copy_from_slice(rest);
        self.buffered += rest.len();
    }

    /// The digest so far, leaving the stream as it is.
    fn digest(&self) -> Zeroizing<[u8; 20]> {
        let mut state = self.state;
        let mut block = self.buffer.clone();
        block[self.buffered] = 0x80;
        block[self.buffered + 1..].fill(0);
        if self.buffered >= 56 {
            sha1::block_api::compress(&mut state, &[*block]);
            block.fill(0);
        }
        block[56..].copy_from_slice(&(self.total * 8).to_be_bytes());
        sha1::block_api::compress(&mut state, &[*block]);
        let mut out = Zeroizing::new([0u8; 20]);
        write_be(&state, &mut out[..]);
        out
    }
}

/// Leaves in `block` what RAR 2.9's SHA-1 left after hashing it in place: the
/// last 16 words of its message schedule, little-endian.
///
/// The schedule runs in a 16-word ring (`W[t]` in slot `t % 16`, overwriting
/// `W[t-16]`), so after word 79 the ring holds words 64–79 in order.
///
/// Fully unrolled over literal indices into fixed-size arrays, so no loop
/// counter, index arithmetic, bounds check, or call is left to run: this runs
/// three times per round of a long password's 2^18, and the test build doesn't
/// optimize this crate (an iterator version made one 127-character derivation
/// cost a second there; this one costs about a tenth of that).
fn rewrite_block(block: &mut [u8; 64]) {
    // A bare array, wiped below: a `Zeroizing` would cost a `Deref` call on
    // every one of the ~300 accesses.
    let mut w = [0u32; 16];
    macro_rules! load {
        ($($i:literal)*) => {$(
            w[$i] = (u32::from(block[$i * 4]) << 24)
                | (u32::from(block[$i * 4 + 1]) << 16)
                | (u32::from(block[$i * 4 + 2]) << 8)
                | u32::from(block[$i * 4 + 3]);
        )*};
    }
    load!(0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15);
    macro_rules! step {
        ($($t:literal)*) => {$(
            let x = w[($t + 13) & 15] ^ w[($t + 8) & 15] ^ w[($t + 2) & 15] ^ w[$t & 15];
            w[$t & 15] = x.rotate_left(1);
        )*};
    }
    step!(16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31);
    step!(32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47);
    step!(48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63);
    step!(64 65 66 67 68 69 70 71 72 73 74 75 76 77 78 79);
    macro_rules! store {
        ($($i:literal)*) => {$(
            block[$i * 4] = w[$i] as u8;
            block[$i * 4 + 1] = (w[$i] >> 8) as u8;
            block[$i * 4 + 2] = (w[$i] >> 16) as u8;
            block[$i * 4 + 3] = (w[$i] >> 24) as u8;
        )*};
    }
    store!(0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15);
    zeroize::Zeroize::zeroize(&mut w);
}

/// The part of a password RAR 4 hashes: its first [`MAX_PASSWORD_CHARS`]
/// characters, UTF-16LE, with room for the salt after it.
fn rar4_password(password: &str) -> Zeroizing<Vec<u8>> {
    let mut raw: Zeroizing<Vec<u8>> = Zeroizing::new(Vec::with_capacity(MAX_PASSWORD_CHARS * 4 + 8));
    for c in password.chars().take(MAX_PASSWORD_CHARS) {
        let mut units = [0u16; 2];
        for unit in c.encode_utf16(&mut units) {
            raw.extend_from_slice(&unit.to_le_bytes());
        }
    }
    raw
}

/// RAR 4's AES-128 key and IV for `password` over `salt` (see the module docs).
pub(super) fn rar4_key(password: &str, salt: &[u8; 8], cancelled: &dyn Fn() -> bool) -> Result<Rar4Key, ArchiveError> {
    let mut raw = rar4_password(password);
    raw.extend_from_slice(salt);
    let mut sha = Sha1Stream::new();
    let mut iv = [0u8; 16];
    for round in 0..RAR4_ROUNDS {
        if round % CANCEL_EVERY == 0 && cancelled() {
            return Err(interrupted());
        }
        sha.update_in_place(&mut raw);
        sha.update_in_place(&mut [round as u8, (round >> 8) as u8, (round >> 16) as u8]);
        if round % (RAR4_ROUNDS / 16) == 0 {
            iv[(round / (RAR4_ROUNDS / 16)) as usize] = sha.digest()[19];
        }
    }
    let digest = sha.digest();
    let mut key = Zeroizing::new([0u8; 16]);
    for (k, d) in key.as_chunks_mut::<4>().0.iter_mut().zip(digest.as_chunks::<4>().0) {
        *k = [d[3], d[2], d[1], d[0]];
    }
    Ok(Rar4Key { key, iv })
}

fn interrupted() -> ArchiveError {
    ArchiveError::from(std::io::Error::from(std::io::ErrorKind::Interrupted))
}

/// The keys one operation (a parse, a read, a one-pass extract) derives, each
/// `(salt, cost)` once: RAR writes one salt per archiving session, so a
/// 10,000-entry archive costs one derivation. Past
/// [`RAR_KDF_MAX_DERIVATIONS`] distinct ones it refuses `TooLarge`, so a
/// hostile archive can't give every entry its own salt at the top cost.
/// `cancelled` stops a running derivation.
///
/// A header-encrypted multi-volume set brings a salt per part (each part has
/// its own encryption header), so every later part a walk enters grants one
/// more derivation ([`begin_volume`](Self::begin_volume)): those are bounded by
/// the set's part cap (`volumes::MAX_VOLUMES`), the rest by this one.
pub(super) struct KeyRing<'a> {
    password: &'a str,
    cancelled: &'a dyn Fn() -> bool,
    rar5: Vec<(([u8; 16], u8), Rar5Keys)>,
    rar4: Vec<([u8; 8], Rar4Key)>,
    /// Derivations granted past the cap, one per later part entered.
    volume_allowance: usize,
}

impl<'a> KeyRing<'a> {
    pub(super) fn new(password: &'a str, cancelled: &'a dyn Fn() -> bool) -> Self {
        Self {
            password,
            cancelled,
            rar5: Vec::new(),
            rar4: Vec::new(),
            volume_allowance: 0,
        }
    }

    /// A walk entered a set's next part, whose headers may need a key of their
    /// own.
    pub(super) fn begin_volume(&mut self) {
        self.volume_allowance += 1;
    }

    /// How many keys this ring derived.
    pub(super) fn derivations(&self) -> usize {
        self.rar5.len() + self.rar4.len()
    }

    fn room(&self) -> Result<(), ArchiveError> {
        if self.derivations() >= RAR_KDF_MAX_DERIVATIONS + self.volume_allowance {
            return Err(ArchiveError::TooLarge(format!(
                "a RAR asking for over {RAR_KDF_MAX_DERIVATIONS} distinct key derivations"
            )));
        }
        Ok(())
    }

    /// RAR 5's keys for `salt` at `2^lg2_count` iterations.
    pub(super) fn rar5(&mut self, salt: &[u8; 16], lg2_count: u8) -> Result<&Rar5Keys, ArchiveError> {
        check_rar5_cost(lg2_count)?;
        let at = match self.rar5.iter().position(|(params, _)| *params == (*salt, lg2_count)) {
            Some(at) => at,
            None => {
                self.room()?;
                let keys = derive_rar5(self.password, salt, lg2_count, self.cancelled)?;
                self.rar5.push(((*salt, lg2_count), keys));
                self.rar5.len() - 1
            }
        };
        Ok(&self.rar5[at].1)
    }

    /// RAR 4's key for `salt`.
    pub(super) fn rar4(&mut self, salt: &[u8; 8]) -> Result<&Rar4Key, ArchiveError> {
        let at = match self.rar4.iter().position(|(known, _)| known == salt) {
            Some(at) => at,
            None => {
                self.room()?;
                let key = derive_rar4(self.password, salt, self.cancelled)?;
                self.rar4.push((*salt, key));
                self.rar4.len() - 1
            }
        };
        Ok(&self.rar4[at].1)
    }
}

/// RAR 5's keys, through the fuzz-only memo while a fuzz target has it on.
fn derive_rar5(
    password: &str,
    salt: &[u8; 16],
    lg2_count: u8,
    cancelled: &dyn Fn() -> bool,
) -> Result<Rar5Keys, ArchiveError> {
    #[cfg(feature = "fuzzing")]
    if let Some(keys) = super::fuzz_kdf::rar5(password, salt, lg2_count, cancelled) {
        return keys;
    }
    rar5_keys(password, salt, lg2_count, cancelled)
}

/// RAR 4's key, through the fuzz-only memo while a fuzz target has it on.
fn derive_rar4(password: &str, salt: &[u8; 8], cancelled: &dyn Fn() -> bool) -> Result<Rar4Key, ArchiveError> {
    #[cfg(feature = "fuzzing")]
    if let Some(key) = super::fuzz_kdf::rar4(password, salt, cancelled) {
        return key;
    }
    rar4_key(password, salt, cancelled)
}

/// Refuses a RAR 5 KDF exponent over the cap, before anything derives.
pub(super) fn check_rar5_cost(lg2_count: u8) -> Result<(), ArchiveError> {
    #[cfg(feature = "fuzzing")]
    let cap = super::fuzz_kdf::max_lg2_count(RAR_KDF_MAX_LG2_COUNT);
    #[cfg(not(feature = "fuzzing"))]
    let cap = RAR_KDF_MAX_LG2_COUNT;
    if lg2_count > cap {
        return Err(ArchiveError::TooLarge(format!(
            "a RAR key derivation past the 2^{cap}-iteration cap"
        )));
    }
    Ok(())
}

/// A key and IV to start an AES-CBC decryption from, kept so a decryptor can be
/// built when a read starts.
#[derive(Clone)]
pub(super) enum CipherKey {
    Aes256 { key: Zeroizing<[u8; 32]>, iv: [u8; 16] },
    Aes128 { key: Zeroizing<[u8; 16]>, iv: [u8; 16] },
}

impl CipherKey {
    pub(super) fn rar5(keys: &Rar5Keys, iv: [u8; 16]) -> Self {
        Self::Aes256 {
            key: keys.key.clone(),
            iv,
        }
    }

    pub(super) fn rar4(key: &Rar4Key) -> Self {
        Self::Aes128 {
            key: key.key.clone(),
            iv: key.iv,
        }
    }

    pub(super) fn decryptor(&self) -> Cbc {
        match self {
            Self::Aes256 { key, iv } => Cbc::Aes256(Box::new(cbc::Decryptor::new((&**key).into(), iv.into()))),
            Self::Aes128 { key, iv } => Cbc::Aes128(Box::new(cbc::Decryptor::new((&**key).into(), iv.into()))),
        }
    }
}

/// A running AES-CBC decryption: each call continues the chain.
pub(super) enum Cbc {
    Aes256(Box<cbc::Decryptor<aes::Aes256>>),
    Aes128(Box<cbc::Decryptor<aes::Aes128>>),
}

/// AES's block size: every encrypted RAR area is a multiple of it.
pub(super) const BLOCK: usize = 16;

impl Cbc {
    /// Decrypts `data` in place. Its length must be a multiple of [`BLOCK`];
    /// callers guarantee it, and a stray tail is left as it was.
    pub(super) fn decrypt(&mut self, data: &mut [u8]) {
        let (blocks, _) = Array::slice_as_chunks_mut(data);
        match self {
            Self::Aes256(cipher) => cipher.decrypt_blocks(blocks),
            Self::Aes128(cipher) => cipher.decrypt_blocks(blocks),
        }
    }
}

#[cfg(test)]
#[path = "crypto_test.rs"]
mod tests;
