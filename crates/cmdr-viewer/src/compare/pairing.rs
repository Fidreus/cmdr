//! Which lines of a modified block face each other, for the character marks.
//!
//! A block replacing three lines with four rarely pairs by index: a line was inserted in
//! the middle, or two were merged. So pairs are chosen by similarity: each line becomes a
//! multiset of character bigrams (whitespace dropped), two lines score their Dice
//! coefficient, and an alignment keeping both sides' order picks the pairs with the
//! greatest total score, leaving a line unpaired where nothing scores at least
//! [`PAIR_MIN_SIMILARITY`].
//!
//! A big block is cut into [`CHUNK_LINES`]-line chunks, the same number on each side, cut
//! at proportional places (`Chunks`), and each chunk pairs on its own. That bounds the work
//! (a chunk is at most `CHUNK_LINES²` scores of capped feature sets), and since a line's
//! chunk is arithmetic, the left and right rows of one block, fetched apart, agree on
//! their pairs. A chunk whose scores would read more than [`PAIRING_WORK_BUDGET`] bigrams
//! pairs by index instead. The budget is counted up front from the chunk's own lines, never
//! read off a clock, so a chunk pairs the same way under any load and every time it's paired
//! again (the marks cache may start over between a block's left and right rows).

/// Lines per side in one pairing chunk.
pub(crate) const CHUNK_LINES: u32 = 64;

/// Below this similarity two lines don't pair: each is marked whole instead.
pub(crate) const PAIR_MIN_SIMILARITY: f64 = 0.3;

/// The most bigram comparisons one chunk's scores may take (each score reads at most both
/// lines' bigrams) before the chunk settles for pairing by index. 64 × 64 typical code lines
/// read a few hundred thousand; it takes lines averaging over ~250 visible characters on both
/// sides to pass it (about 8 ms of scoring in a release build).
pub(crate) const PAIRING_WORK_BUDGET: u64 = 2_000_000;

/// The most characters of a line its features read: a very long line is judged by its head.
const FEATURE_CHARS: usize = 400;

/// A block of `left` and `right` lines cut into the same number of chunks, each at most
/// [`CHUNK_LINES`] lines a side.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Chunks {
    left: u32,
    right: u32,
    count: u32,
}

impl Chunks {
    pub fn new(left: u32, right: u32) -> Self {
        Self {
            left,
            right,
            count: left.max(right).div_ceil(CHUNK_LINES).max(1),
        }
    }

    fn bound(len: u32, count: u32, chunk: u32) -> u32 {
        (u64::from(chunk) * u64::from(len) / u64::from(count)) as u32
    }

    /// Chunk `chunk`'s lines on each side, as offsets into the block.
    pub fn lines(&self, chunk: u32) -> (std::ops::Range<u32>, std::ops::Range<u32>) {
        let at = |len, chunk| Self::bound(len, self.count, chunk);
        (
            at(self.left, chunk)..at(self.left, chunk + 1),
            at(self.right, chunk)..at(self.right, chunk + 1),
        )
    }

    /// The chunk holding offset `offset` of the side with `len` lines.
    fn of(&self, len: u32, offset: u32) -> u32 {
        let mut chunk = ((u64::from(offset) * u64::from(self.count)) / u64::from(len.max(1))) as u32;
        chunk = chunk.min(self.count - 1);
        while chunk + 1 < self.count && Self::bound(len, self.count, chunk + 1) <= offset {
            chunk += 1;
        }
        while chunk > 0 && Self::bound(len, self.count, chunk) > offset {
            chunk -= 1;
        }
        chunk
    }

    pub fn of_left(&self, offset: u32) -> u32 {
        self.of(self.left, offset)
    }

    pub fn of_right(&self, offset: u32) -> u32 {
        self.of(self.right, offset)
    }
}

/// For each of `left`'s lines, the index of the `right` line it faces, if any. Pairs keep
/// both sides' order.
pub(crate) fn pair_lines(left: &[&str], right: &[&str]) -> Vec<Option<u32>> {
    let left_features: Vec<Vec<u32>> = left.iter().map(|line| features(line)).collect();
    let right_features: Vec<Vec<u32>> = right.iter().map(|line| features(line)).collect();
    let (m, n) = (left.len(), right.len());
    if scoring_work(&left_features, n) + scoring_work(&right_features, m) > PAIRING_WORK_BUDGET {
        return by_index(m, n);
    }
    // best[i][j]: the best total over left[..i] and right[..j]; a row-major (m+1)×(n+1) table.
    let width = n + 1;
    let mut best = vec![0.0f64; (m + 1) * width];
    let mut took = vec![Step::SkipLeft; (m + 1) * width];
    for i in 1..=m {
        for j in 1..=n {
            let skip_left = best[(i - 1) * width + j];
            let skip_right = best[i * width + j - 1];
            let similarity = dice(&left_features[i - 1], &right_features[j - 1]);
            let pair = (similarity >= PAIR_MIN_SIMILARITY).then(|| best[(i - 1) * width + j - 1] + similarity);
            let (score, step) = match pair {
                Some(pair) if pair >= skip_left && pair >= skip_right => (pair, Step::Pair),
                _ if skip_left >= skip_right => (skip_left, Step::SkipLeft),
                _ => (skip_right, Step::SkipRight),
            };
            best[i * width + j] = score;
            took[i * width + j] = step;
        }
    }
    let mut partners = vec![None; m];
    let (mut i, mut j) = (m, n);
    while i > 0 && j > 0 {
        match took[i * width + j] {
            Step::Pair => {
                partners[i - 1] = Some((j - 1) as u32);
                i -= 1;
                j -= 1;
            }
            Step::SkipLeft => i -= 1,
            Step::SkipRight => j -= 1,
        }
    }
    partners
}

#[derive(Debug, Clone, Copy)]
enum Step {
    Pair,
    SkipLeft,
    SkipRight,
}

/// The bigrams one side's lines contribute to scoring against `others` lines each.
fn scoring_work(features: &[Vec<u32>], others: usize) -> u64 {
    features.iter().map(|f| f.len() as u64).sum::<u64>() * others as u64
}

fn by_index(m: usize, n: usize) -> Vec<Option<u32>> {
    (0..m).map(|i| (i < n).then_some(i as u32)).collect()
}

/// A line's character bigrams, whitespace dropped, hashed and sorted (a multiset). A line
/// of one character is that character; a blank line has none.
fn features(line: &str) -> Vec<u32> {
    let chars: Vec<char> = line
        .chars()
        .filter(|ch| !ch.is_whitespace())
        .take(FEATURE_CHARS)
        .collect();
    let mut out: Vec<u32> = match chars.len() {
        0 => Vec::new(),
        1 => vec![chars[0] as u32],
        _ => chars
            .windows(2)
            .map(|pair| (pair[0] as u32).wrapping_mul(0x9E37_79B1) ^ (pair[1] as u32).rotate_left(16))
            .collect(),
    };
    out.sort_unstable();
    out
}

/// The Dice coefficient of two sorted multisets: twice the shared count over the total.
/// Two blank lines are alike; a blank line and a non-blank one aren't.
fn dice(a: &[u32], b: &[u32]) -> f64 {
    if a.is_empty() || b.is_empty() {
        return if a.is_empty() && b.is_empty() { 1.0 } else { 0.0 };
    }
    let (mut i, mut j, mut shared) = (0, 0, 0usize);
    while i < a.len() && j < b.len() {
        match a[i].cmp(&b[j]) {
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
            std::cmp::Ordering::Equal => {
                shared += 1;
                i += 1;
                j += 1;
            }
        }
    }
    2.0 * shared as f64 / (a.len() + b.len()) as f64
}
