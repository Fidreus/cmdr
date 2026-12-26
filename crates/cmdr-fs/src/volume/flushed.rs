//! [`Flushed`]: how sure a volume is that what it wrote will last.

/// What stands behind the writes a volume answered `Ok` for (`Volume::flush_writes`).
///
/// ❗ Both let a move delete its original: a drive with only its word to give never has a better one,
/// so waiting for it would leave every original on a move to a phone or a cloud store. What's never
/// proven is an `Err`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flushed {
    /// The drive was told to put them down for good, and said it did.
    OnTheDrive,
    /// The device or server took them, and has no way to be asked for more.
    ItsWord,
}
