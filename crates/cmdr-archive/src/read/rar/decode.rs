//! Unpacking RAR's compressed data: the ONE file that imports `compcol`. It picks
//! the decoder an entry's header asks for, sizes and caps what that decoder may
//! allocate before constructing it, drives it over the entry's packed bytes in
//! bounded chunks, and maps its errors to `ArchiveError`. No compcol type leaves
//! this file.
//!
//! compcol is young and breaks in minors, and its `Error` is `#[non_exhaustive]`,
//! so the compiler can't flag a variant a bump adds: [`map_error`] names every
//! variant of 0.8.0 and sends the rest to `Corrupt`. Re-read `compcol::Error`, and
//! the decoders' constructors and memory notes, on every compcol bump.
//!
//! - RAR 5 (compression version 0, or version 1's dictionary over version 0's
//!   algorithm): `compcol::rar5`. Streams; its window is ours to size.
//! - RAR 2.9–4.x (`UNP_VER` 29 and 36): `compcol::rar3`, LZ plus PPMd plus the
//!   standard VM filters. Holds the whole compressed member before it decodes, so
//!   [`RAR3_MAX_BUFFERED_INPUT`] caps it; its PPMd model is sized by a byte in the
//!   stream (up to 256 MiB), the one allocation we can't cap from here.
//! - RAR 2.x (`UNP_VER` 20 and 26): `compcol::rar2`. Streams, fixed 1 MiB window.
//! - Refused by name, `Unsupported`: RAR 7's large-dictionary algorithm (version 1)
//!   and RAR 1.5 data (`UNP_VER` 15; compcol's `rar1` isn't license-clean).

use compcol::{Decoder as _, Status};

use super::super::error::ArchiveError;
use super::super::format::{RAR3_MAX_BUFFERED_INPUT, RAR5_WINDOW_LIMIT};
use super::super::reader::CHUNK_SIZE;
use super::entry::Method;
use super::vint::corrupt;

/// How many packed bytes one feed hands a decoder.
const FEED_SIZE: usize = 64 * 1024;
/// compcol's smallest RAR 5 window, and RAR 5's smallest dictionary (N = 0).
const MIN_WINDOW: u64 = 128 << 10;
/// A RAR 5 window never shrinks below `min(dictionary, this)`: compcol refuses a
/// filter whose block is longer than half the window, and filter blocks reach 4
/// MiB, so a smaller window would turn a real executable's x86 filter `Corrupt`.
const WINDOW_FLOOR: u64 = 8 << 20;
/// Compression-information bit 0x100000 (the technote's "bit 21"): version-1
/// dictionary bits over the version-0 algorithm.
const V1_DICTIONARY_V0_ALGORITHM: u64 = 0x10_0000;
/// Calls in a row that move nothing before a decoder counts as stuck. compcol's
/// decoders always progress or fail, so this is a backstop against a loop.
const MAX_IDLE_CALLS: u32 = 64;

/// The decoder an entry's data needs, validated (and its window sized) before
/// anything allocates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Codec {
    /// RAR 5, with the window to allocate (a power of two within the cap).
    Rar5 { window: usize },
    /// RAR 2.9–4.x.
    Rar3,
    /// RAR 2.x.
    Rar2,
}

/// The codec for compressed data of `method`, `packed_size` bytes long, in a
/// solid group (or a lone entry) that unpacks to `group_total` bytes. `None` for
/// stored data. Every refusal is typed and happens here, before a read.
pub(super) fn codec(method: Method, packed_size: u64, group_total: u64) -> Result<Option<Codec>, ArchiveError> {
    match method {
        Method::Stored => Ok(None),
        Method::Rar5(info) => {
            if (info >> 7) & 0x7 > 5 {
                return Err(unsupported("an unknown RAR 5 compression method"));
            }
            let window = rar5_window(rar5_dictionary(info)?, group_total)?;
            Ok(Some(Codec::Rar5 { window }))
        }
        Method::Rar4 { unp_ver } => match unp_ver {
            15 => Err(unsupported("RAR 1.5")),
            20 | 26 => Ok(Some(Codec::Rar2)),
            29 | 36 if packed_size > RAR3_MAX_BUFFERED_INPUT => Err(ArchiveError::TooLarge(format!(
                "a RAR 4 compressed member over the {} MiB the decoder holds in memory",
                RAR3_MAX_BUFFERED_INPUT >> 20
            ))),
            29 | 36 => Ok(Some(Codec::Rar3)),
            _ => Err(unsupported("an unknown RAR 4 unpack version")),
        },
    }
}

/// The dictionary a RAR 5 compression-information vint declares, in bytes.
///
/// From the technote (which counts bits from 1): the low six bits are the
/// algorithm version; mask 0x7c00 is N, a dictionary of `128 KiB << N`; with
/// version 1 only, mask 0xf8000 adds N's fraction in 32nds, and 0x100000 says the
/// data is really version 0's algorithm. Version 0 allows N up to 15 (4 GiB).
fn rar5_dictionary(info: u64) -> Result<u64, ArchiveError> {
    let n = (info >> 10) & 0x1f;
    let base = MIN_WINDOW << n;
    match info & 0x3f {
        0 if n <= 15 => Ok(base),
        0 => Err(corrupt("a version-0 dictionary over 4 GiB")),
        // Rounded up to a power of two, the only windows a decoder keeps.
        1 if info & V1_DICTIONARY_V0_ALGORITHM != 0 => {
            let fraction = (info >> 15) & 0x1f;
            Ok((base + base / 32 * fraction).next_power_of_two())
        }
        1 => Err(unsupported("RAR 7 large dictionary")),
        _ => Err(unsupported("an unknown RAR 5 compression version")),
    }
}

/// The window for `dictionary` over data unpacking to `group_total` bytes:
/// shrunk toward the data (no distance reaches past what was unpacked) but never
/// below `min(dictionary, WINDOW_FLOOR)`, and refused `TooLarge` over the cap.
fn rar5_window(dictionary: u64, group_total: u64) -> Result<usize, ArchiveError> {
    let fit = group_total
        .checked_next_power_of_two()
        .unwrap_or(u64::MAX)
        .min(dictionary);
    let window = dictionary.min(WINDOW_FLOOR).max(fit).max(MIN_WINDOW);
    if window > RAR5_WINDOW_LIMIT {
        return Err(ArchiveError::TooLarge(format!(
            "a RAR 5 dictionary over {} MiB on data that big",
            RAR5_WINDOW_LIMIT >> 20
        )));
    }
    usize::try_from(window).map_err(|_| ArchiveError::TooLarge("a RAR 5 window this machine can't hold".into()))
}

/// A decoder for one entry's data, which owns compcol's state.
pub(super) struct Unpacker {
    inner: Inner,
    /// How many packed bytes one feed hands the decoder.
    feed_size: usize,
}

enum Inner {
    Rar5(Box<compcol::rar5::Decoder>),
    Rar3(Box<compcol::rar3::Decoder>),
    Rar2(Box<compcol::rar2::Decoder>),
}

/// What one decoder call did.
struct Step {
    consumed: usize,
    written: usize,
    ended: bool,
}

impl Unpacker {
    /// A decoder for `codec` that unpacks exactly `unpack_size` bytes. A RAR 5
    /// decoder allocates its (validated) window here.
    pub(super) fn new(codec: Codec, unpack_size: u64) -> Self {
        let inner = match codec {
            // Its constructor's size is rar5's only output bound: its
            // `set_output_limit` is the trait's no-op.
            Codec::Rar5 { window } => Inner::Rar5(Box::new(compcol::rar5::Decoder::with_unpack_size_and_window(
                unpack_size,
                window,
            ))),
            Codec::Rar3 => {
                let mut decoder = compcol::rar3::Decoder::with_unpack_size(unpack_size);
                decoder.set_output_limit(unpack_size);
                Inner::Rar3(Box::new(decoder))
            }
            Codec::Rar2 => Inner::Rar2(Box::new(compcol::rar2::Decoder::with_unpack_size(unpack_size))),
        };
        Self {
            inner,
            feed_size: FEED_SIZE,
        }
    }

    /// The same decoder fed `feed_size` bytes at a time, so a test can watch the
    /// feeding discipline over a small archive.
    #[cfg(test)]
    pub(super) fn with_feed_size(mut self, feed_size: usize) -> Self {
        self.feed_size = feed_size;
        self
    }

    fn decoder(&mut self) -> &mut dyn compcol::Decoder {
        match &mut self.inner {
            Inner::Rar5(decoder) => decoder.as_mut(),
            Inner::Rar3(decoder) => decoder.as_mut(),
            Inner::Rar2(decoder) => decoder.as_mut(),
        }
    }

    /// One `decode` call, or `finish` once the packed input has run out.
    fn step(&mut self, input: Option<&[u8]>, output: &mut [u8]) -> Result<(Step, Status), ArchiveError> {
        let decoder = self.decoder();
        let (progress, status) = match input {
            Some(input) => decoder.decode(input, output),
            None => decoder.finish(output),
        }
        .map_err(map_error)?;
        let step = Step {
            consumed: progress.consumed,
            written: progress.written,
            ended: status == Status::StreamEnd,
        };
        Ok((step, status))
    }

    /// Unpacks `size` bytes from the packed bytes `read` yields (`0` at the end
    /// of the member's data), handing them to `emit` in ≤ [`CHUNK_SIZE`] chunks.
    /// `Ok(false)` when `emit` reported the consumer gone. A stream that ends
    /// short of `size` is `Corrupt`; the decoders never go past it.
    ///
    /// Feeding discipline: rar5 queues ALL input it's given and decodes a block
    /// only once the whole block (≤ 16 MiB) is queued, so a new feed goes in only
    /// after a call that wrote nothing with the last one taken. That bounds the
    /// queue at one block plus one feed, whatever the member's packed size.
    pub(super) fn unpack(
        &mut self,
        read: &mut dyn FnMut(&mut [u8]) -> Result<usize, ArchiveError>,
        size: u64,
        emit: &mut dyn FnMut(Vec<u8>) -> Result<bool, ArchiveError>,
    ) -> Result<bool, ArchiveError> {
        let mut feed = vec![0u8; self.feed_size];
        let (mut start, mut end) = (0, 0);
        let mut packed_ended = false;
        let mut produced = 0u64;
        let mut out = chunk_for(size);
        let mut filled = 0;
        let mut idle = 0;
        while produced < size {
            let input = (!packed_ended || start < end).then(|| &feed[start..end]);
            let (step, status) = self.step(input, &mut out[filled..])?;
            start += step.consumed;
            filled += step.written;
            produced += step.written as u64;
            if filled == out.len() {
                let next = chunk_for(size - produced);
                if !emit(std::mem::replace(&mut out, next))? {
                    return Ok(false);
                }
                filled = 0;
            }
            if step.written > 0 || step.consumed > 0 {
                idle = 0;
                continue;
            }
            if step.ended {
                break;
            }
            if status == Status::InputEmpty && start == end && !packed_ended {
                start = 0;
                end = read(&mut feed)?;
                packed_ended = end == 0;
                continue;
            }
            idle += 1;
            if idle > MAX_IDLE_CALLS {
                return Err(corrupt("compressed data the decoder stopped making progress on"));
            }
        }
        if produced < size {
            return Err(corrupt("compressed data that ends before its unpacked size"));
        }
        Ok(true)
    }
}

/// The next output chunk's buffer: a full chunk, or what's left of the member.
fn chunk_for(remaining: u64) -> Vec<u8> {
    vec![0u8; remaining.min(CHUNK_SIZE as u64) as usize]
}

fn unsupported(what: &str) -> ArchiveError {
    ArchiveError::Unsupported(what.to_string())
}

/// compcol's error as ours. Every 0.8.0 variant is named, so a bump that adds one
/// lands in the `_` arm (`Corrupt`) until someone reads it.
fn map_error(err: compcol::Error) -> ArchiveError {
    use compcol::Error as E;
    match err {
        // A filter or program this decoder lacks (RAR 5's ARM filter, a custom
        // RAR 3 VM program), or a PPMd model it couldn't allocate.
        E::Unsupported => unsupported("RAR data this decoder can't unpack"),
        E::OutputLimitExceeded => corrupt("compressed data unpacking past its declared size"),
        E::Corrupt
        | E::UnexpectedEnd
        | E::OutputTooSmall
        | E::BadHeader
        | E::InvalidBlockType
        | E::InvalidHuffmanTree
        | E::InvalidDistance
        | E::ChecksumMismatch
        | E::TrailerMismatch
        | E::NeedDictionary => corrupt(&format!("compressed data the decoder refused ({err})")),
        _ => corrupt(&format!("compressed data the decoder refused ({err})")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIB: u64 = 1 << 20;

    /// A version-0 compression-information vint: method 3, dictionary `128 KiB << n`.
    fn v0(n: u64) -> u64 {
        (3 << 7) | (n << 10)
    }

    #[test]
    fn the_dictionary_reads_the_way_the_technote_lays_it_out() {
        assert_eq!(rar5_dictionary(v0(0)).unwrap(), 128 << 10);
        assert_eq!(rar5_dictionary(v0(6)).unwrap(), 8 * MIB);
        assert_eq!(rar5_dictionary(v0(15)).unwrap(), 4096 * MIB);
        assert!(matches!(rar5_dictionary(v0(16)), Err(ArchiveError::Corrupt(_))));
        // Version 1 over version 0's algorithm: 1 GiB plus 3/32, rounded up.
        let v1 = 1 | V1_DICTIONARY_V0_ALGORITHM | (13 << 10) | (3 << 15);
        assert_eq!(rar5_dictionary(v1).unwrap(), 2048 * MIB);
        assert!(matches!(
            rar5_dictionary(1 | (13 << 10)),
            Err(ArchiveError::Unsupported(_))
        ));
        assert!(matches!(rar5_dictionary(2), Err(ArchiveError::Unsupported(_))));
    }

    #[test]
    fn the_window_shrinks_toward_the_data_but_not_below_the_filter_floor() {
        // A 10 MB file in a 1 GiB dictionary: 16 MiB.
        assert_eq!(rar5_window(1024 * MIB, 10_000_000).unwrap() as u64, 16 * MIB);
        // Tiny data keeps the floor, so a 4 MiB filter block still fits.
        assert_eq!(rar5_window(1024 * MIB, 100).unwrap() as u64, 8 * MIB);
        // A dictionary under the floor is the window.
        assert_eq!(rar5_window(256 << 10, 100).unwrap() as u64, 256 << 10);
        assert_eq!(rar5_window(128 << 10, 0).unwrap() as u64, 128 << 10);
        // Huge data in a huge dictionary: refused before anything allocates.
        assert!(matches!(
            rar5_window(2048 * MIB, 3 << 30),
            Err(ArchiveError::TooLarge(_))
        ));
        // A 2 GiB dictionary over small data opens.
        assert_eq!(rar5_window(2048 * MIB, 50_000).unwrap() as u64, 8 * MIB);
        assert_eq!(rar5_window(2048 * MIB, u64::MAX).ok(), None);
    }

    #[test]
    fn rar4_versions_pick_their_decoder_or_refuse_by_name() {
        let rar4 = |unp_ver| codec(Method::Rar4 { unp_ver }, 100, 100);
        assert_eq!(rar4(29).unwrap(), Some(Codec::Rar3));
        assert_eq!(rar4(36).unwrap(), Some(Codec::Rar3));
        assert_eq!(rar4(20).unwrap(), Some(Codec::Rar2));
        assert_eq!(rar4(26).unwrap(), Some(Codec::Rar2));
        assert!(matches!(rar4(15), Err(ArchiveError::Unsupported(_))));
        assert!(matches!(rar4(99), Err(ArchiveError::Unsupported(_))));
        let huge = codec(Method::Rar4 { unp_ver: 29 }, RAR3_MAX_BUFFERED_INPUT + 1, 1);
        assert!(matches!(huge, Err(ArchiveError::TooLarge(_))));
        assert_eq!(codec(Method::Stored, 5, 5).unwrap(), None);
        assert!(matches!(
            codec(Method::Rar5(6 << 7), 5, 5),
            Err(ArchiveError::Unsupported(_))
        ));
    }

    #[test]
    fn every_compcol_error_maps_typed() {
        use compcol::Error as E;
        assert!(matches!(map_error(E::Unsupported), ArchiveError::Unsupported(_)));
        for err in [E::Corrupt, E::UnexpectedEnd, E::InvalidDistance, E::OutputLimitExceeded] {
            assert!(matches!(map_error(err), ArchiveError::Corrupt(_)), "{err:?}");
        }
    }
}
