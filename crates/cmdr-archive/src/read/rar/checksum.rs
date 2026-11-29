//! The integrity checks a RAR entry carries: CRC32 in its header, and BLAKE2sp
//! in a hash record (`rar -htb` writes only the latter). Every extract feeds its
//! bytes through a [`Verifier`] and refuses a mismatch as `Corrupt`, because a
//! reader that silently delivers wrong bytes is the worst outcome here.
//!
//! BLAKE2sp is written here from its specification, since the `blake2` crate
//! can't set the tree parameters its leaves and root need: BLAKE2s per RFC 7693,
//! and the BLAKE2sp tree (eight leaves, fanout 8, depth 2, inner length 32, the
//! input striped across the leaves in 64-byte blocks, and a root over the eight
//! leaf digests) per the BLAKE2 paper (<https://blake2.net/blake2.pdf>, § 2.10).
//! No third-party code is ported.

use zeroize::Zeroizing;

use super::super::error::ArchiveError;
use super::crypto::{tweak_blake2sp, tweak_crc32};

/// The checksums a header recorded for one entry's unpacked bytes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Expected {
    pub crc32: Option<u32>,
    pub blake2sp: Option<[u8; 32]>,
}

impl Expected {
    /// Whether the header recorded any checksum at all.
    pub(super) fn any(&self) -> bool {
        self.crc32.is_some() || self.blake2sp.is_some()
    }
}

/// Hashes an entry's bytes as they stream, then compares against [`Expected`].
pub(super) struct Verifier {
    expected: Expected,
    crc: Option<crc32fast::Hasher>,
    blake: Option<Blake2sp>,
    /// RAR 5's hash key, when the header recorded "tweaked" checksums
    /// (encryption flag 0x2): what's stored is the HMAC of the real one.
    tweak: Option<Zeroizing<[u8; 32]>>,
}

impl Verifier {
    pub(super) fn new(expected: Expected) -> Self {
        Self {
            expected,
            crc: expected.crc32.map(|_| crc32fast::Hasher::new()),
            blake: expected.blake2sp.map(|_| Blake2sp::new()),
            tweak: None,
        }
    }

    /// Compares through RAR 5's tweak: the header holds each checksum converted
    /// with `hash_key`, so an encrypted entry's plain checksum would never match.
    pub(super) fn tweaked(mut self, hash_key: Option<Zeroizing<[u8; 32]>>) -> Self {
        self.tweak = hash_key;
        self
    }

    pub(super) fn update(&mut self, bytes: &[u8]) {
        if let Some(crc) = self.crc.as_mut() {
            crc.update(bytes);
        }
        if let Some(blake) = self.blake.as_mut() {
            blake.update(bytes);
        }
    }

    /// `Ok` when every recorded checksum matches. An entry that recorded none (a
    /// header with neither the CRC32 flag nor a hash record) has nothing to check.
    pub(super) fn finish(self) -> Result<(), ArchiveError> {
        let tweak = self.tweak.as_deref();
        if let (Some(crc), Some(want)) = (self.crc, self.expected.crc32) {
            let got = crc.finalize();
            if tweak.map_or(got, |key| tweak_crc32(key, got)) != want {
                return Err(ArchiveError::Corrupt(
                    "RAR: the entry's CRC32 doesn't match its data".to_string(),
                ));
            }
        }
        if let (Some(blake), Some(want)) = (self.blake, self.expected.blake2sp) {
            let got = blake.finalize();
            if tweak.map_or(got, |key| tweak_blake2sp(key, &got)) != want {
                return Err(ArchiveError::Corrupt(
                    "RAR: the entry's BLAKE2sp hash doesn't match its data".to_string(),
                ));
            }
        }
        Ok(())
    }
}

const IV: [u32; 8] = [
    0x6a09_e667,
    0xbb67_ae85,
    0x3c6e_f372,
    0xa54f_f53a,
    0x510e_527f,
    0x9b05_688c,
    0x1f83_d9ab,
    0x5be0_cd19,
];

const SIGMA: [[usize; 16]; 10] = [
    [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15],
    [14, 10, 4, 8, 9, 15, 13, 6, 1, 12, 0, 2, 11, 7, 5, 3],
    [11, 8, 12, 0, 5, 2, 15, 13, 10, 14, 3, 6, 7, 1, 9, 4],
    [7, 9, 3, 1, 13, 12, 11, 14, 2, 6, 5, 10, 4, 0, 15, 8],
    [9, 0, 5, 7, 2, 4, 10, 15, 14, 1, 11, 12, 6, 8, 3, 13],
    [2, 12, 6, 10, 0, 11, 8, 3, 4, 13, 7, 5, 15, 14, 1, 9],
    [12, 5, 1, 15, 14, 13, 4, 10, 0, 7, 6, 3, 9, 2, 8, 11],
    [13, 11, 7, 14, 12, 1, 3, 9, 5, 0, 15, 4, 8, 6, 2, 10],
    [6, 15, 14, 9, 11, 3, 0, 8, 12, 2, 13, 7, 1, 4, 10, 5],
    [10, 2, 8, 4, 7, 6, 1, 5, 15, 11, 9, 14, 3, 12, 13, 0],
];

const BLOCK: usize = 64;
const OUT: usize = 32;
const LEAVES: usize = 8;

/// One BLAKE2s node of the BLAKE2sp tree, unkeyed, 32-byte output.
#[derive(Clone)]
struct Blake2s {
    h: [u32; 8],
    buf: [u8; BLOCK],
    buf_len: usize,
    /// Bytes compressed so far (the counter `t`).
    counter: u64,
    /// Whether this is the last node of its level, which flips `f1` on its
    /// final block.
    last_node: bool,
}

impl Blake2s {
    /// A node with BLAKE2sp's tree parameters: fanout 8, depth 2, inner length
    /// 32, at `node_offset` on level `node_depth`.
    fn tree_node(node_offset: u32, node_depth: u8, last_node: bool) -> Self {
        let mut params = [0u32; 8];
        // digest length 32, key length 0, fanout 8, depth 2.
        params[0] = OUT as u32 | (LEAVES as u32) << 16 | 2 << 24;
        // leaf length 0 (word 1), node offset (words 2 and the low half of 3).
        params[2] = node_offset;
        // node depth (byte 14) and inner length (byte 15).
        params[3] = u32::from(node_depth) << 16 | (OUT as u32) << 24;
        let mut h = IV;
        for (word, param) in h.iter_mut().zip(params) {
            *word ^= param;
        }
        Self {
            h,
            buf: [0; BLOCK],
            buf_len: 0,
            counter: 0,
            last_node,
        }
    }

    fn update(&mut self, mut data: &[u8]) {
        while !data.is_empty() {
            // The final block is compressed by `finalize`, with its flag set, so
            // a full buffer waits until more data proves it isn't the last.
            if self.buf_len == BLOCK {
                self.counter += BLOCK as u64;
                let block = self.buf;
                self.compress(&block, false);
                self.buf_len = 0;
            }
            let take = (BLOCK - self.buf_len).min(data.len());
            self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&data[..take]);
            self.buf_len += take;
            data = &data[take..];
        }
    }

    fn finalize(mut self) -> [u8; OUT] {
        self.counter += self.buf_len as u64;
        self.buf[self.buf_len..].fill(0);
        let block = self.buf;
        self.compress(&block, true);
        let mut out = [0u8; OUT];
        for (chunk, word) in out.as_chunks_mut::<4>().0.iter_mut().zip(self.h) {
            chunk.copy_from_slice(&word.to_le_bytes());
        }
        out
    }

    fn compress(&mut self, block: &[u8; BLOCK], last: bool) {
        let mut m = [0u32; 16];
        for (word, bytes) in m.iter_mut().zip(block.as_chunks::<4>().0) {
            *word = u32::from_le_bytes(*bytes);
        }
        let mut v = [0u32; 16];
        v[..8].copy_from_slice(&self.h);
        v[8..].copy_from_slice(&IV);
        v[12] ^= self.counter as u32;
        v[13] ^= (self.counter >> 32) as u32;
        if last {
            v[14] = !v[14];
            if self.last_node {
                v[15] = !v[15];
            }
        }
        for s in &SIGMA {
            g(&mut v, 0, 4, 8, 12, m[s[0]], m[s[1]]);
            g(&mut v, 1, 5, 9, 13, m[s[2]], m[s[3]]);
            g(&mut v, 2, 6, 10, 14, m[s[4]], m[s[5]]);
            g(&mut v, 3, 7, 11, 15, m[s[6]], m[s[7]]);
            g(&mut v, 0, 5, 10, 15, m[s[8]], m[s[9]]);
            g(&mut v, 1, 6, 11, 12, m[s[10]], m[s[11]]);
            g(&mut v, 2, 7, 8, 13, m[s[12]], m[s[13]]);
            g(&mut v, 3, 4, 9, 14, m[s[14]], m[s[15]]);
        }
        for i in 0..8 {
            self.h[i] ^= v[i] ^ v[i + 8];
        }
    }
}

/// The BLAKE2s mixing function (RFC 7693 § 3.1, rotations 16, 12, 8, 7).
fn g(v: &mut [u32; 16], a: usize, b: usize, c: usize, d: usize, x: u32, y: u32) {
    v[a] = v[a].wrapping_add(v[b]).wrapping_add(x);
    v[d] = (v[d] ^ v[a]).rotate_right(16);
    v[c] = v[c].wrapping_add(v[d]);
    v[b] = (v[b] ^ v[c]).rotate_right(12);
    v[a] = v[a].wrapping_add(v[b]).wrapping_add(y);
    v[d] = (v[d] ^ v[a]).rotate_right(8);
    v[c] = v[c].wrapping_add(v[d]);
    v[b] = (v[b] ^ v[c]).rotate_right(7);
}

/// BLAKE2sp: the input's 64-byte blocks go round-robin to eight BLAKE2s leaves,
/// and a root hashes their eight digests.
pub(super) struct Blake2sp {
    leaves: [Blake2s; LEAVES],
    /// Total bytes seen, which places the next byte's leaf.
    position: u64,
}

impl Blake2sp {
    pub(super) fn new() -> Self {
        Self {
            leaves: std::array::from_fn(|i| Blake2s::tree_node(i as u32, 0, i == LEAVES - 1)),
            position: 0,
        }
    }

    pub(super) fn update(&mut self, mut data: &[u8]) {
        while !data.is_empty() {
            let leaf = ((self.position / BLOCK as u64) % LEAVES as u64) as usize;
            let into_block = (self.position % BLOCK as u64) as usize;
            let take = (BLOCK - into_block).min(data.len());
            self.leaves[leaf].update(&data[..take]);
            self.position += take as u64;
            data = &data[take..];
        }
    }

    pub(super) fn finalize(self) -> [u8; OUT] {
        let mut root = Blake2s::tree_node(0, 1, true);
        for leaf in self.leaves {
            root.update(&leaf.finalize());
        }
        root.finalize()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    /// A plain sequential BLAKE2s (fanout 1, depth 1), to check the compression
    /// function against RFC 7693 Appendix B before the tree builds on it.
    fn blake2s_plain(data: &[u8]) -> [u8; OUT] {
        let mut h = IV;
        h[0] ^= 0x0101_0000 | OUT as u32;
        let mut node = Blake2s {
            h,
            buf: [0; BLOCK],
            buf_len: 0,
            counter: 0,
            last_node: false,
        };
        node.update(data);
        node.finalize()
    }

    #[test]
    fn blake2s_matches_rfc_7693_appendix_b() {
        assert_eq!(
            hex(&blake2s_plain(b"abc")),
            "508c5e8c327c14e2e1a72ba34eeb452f37458b209ed63a294d999b4c86675982"
        );
    }

    #[test]
    fn blake2sp_gives_the_same_digest_however_the_input_is_split() {
        let data: Vec<u8> = (0..2_000u32).map(|i| (i * 7 % 251) as u8).collect();
        let mut whole = Blake2sp::new();
        whole.update(&data);
        let mut pieces = Blake2sp::new();
        for chunk in data.chunks(37) {
            pieces.update(chunk);
        }
        assert_eq!(whole.finalize(), pieces.finalize());
    }

    #[test]
    fn a_mismatched_checksum_is_corrupt() {
        let mut verifier = Verifier::new(Expected {
            crc32: Some(0x1234_5678),
            blake2sp: None,
        });
        verifier.update(b"notes");
        assert!(matches!(verifier.finish(), Err(ArchiveError::Corrupt(_))));
        let mut verifier = Verifier::new(Expected {
            crc32: Some(crc32fast::hash(b"notes")),
            blake2sp: None,
        });
        verifier.update(b"notes");
        assert!(verifier.finish().is_ok());
    }
}
