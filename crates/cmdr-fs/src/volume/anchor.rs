//! Which path on a volume a caller's text means: a pane's absolute path or the transfer dialog's
//! volume-relative one, hung off the volume's root.

use std::path::{Path, PathBuf};

use crate::app_path::{AppPath, AppPathBuf, NotAnAppPath, PathFlavor, PathKind, RelativeAppPath};

/// Anchors a caller-supplied path at `root`, giving the absolute, root-anchored
/// form every backend accepts.
///
/// Cmdr's UI speaks two path dialects: a pane sends the absolute path it
/// displays (`/Volumes/testshare/photos`), while the transfer dialog's destination
/// box is volume-relative (`/photos`, because the volume is a separate
/// dropdown). Both are legitimate, and the difference is invisible to the
/// receiving backend: a leading `/` says nothing about which dialect this is.
///
/// So the CALLER anchors, once, at the point where it still knows which volume
/// the path belongs to, and the backends stay strict about what they accept.
/// `SmbVolume::to_smb_path` is the one that made the difference load-bearing: it
/// answers `NotFound` for an absolute path outside its mount rather than
/// guessing (a guess used to address a real file at the wrong place), so an
/// unanchored `/photos` failed a move into an SMB subfolder before any I/O.
///
/// The rules, in order:
///
/// - Every spelling of "the volume root" (empty, `.`, `/`) is `root` itself.
/// - A path already under `root` is returned untouched, matched by whole
///   COMPONENTS so the sibling mount `/Volumes/testshare-1` can't pass as being
///   under `/Volumes/testshare`.
/// - Anything else is volume-relative: its leading `/` (if any) goes, and the
///   rest hangs off `root`.
///
/// Idempotent by construction, which is what lets a call site anchor without
/// first asking which dialect it holds. A scheme-shaped root
/// (`mtp://device/storage`, which `Path::is_absolute` calls relative) anchors
/// the same way, because the rules never ask that question.
pub fn root_anchored(root: &Path, path: &Path) -> PathBuf {
    if path.as_os_str().is_empty() || path == Path::new(".") || path == Path::new("/") {
        return root.to_path_buf();
    }
    if path.starts_with(root) {
        return path.to_path_buf();
    }
    let rel = path.strip_prefix("/").unwrap_or(path);
    // A root spelled with `/` alone (a remote `sftp://…/srv`, an in-memory `/srv`, a
    // drive's app spelling `C:/x`) takes the rest with a `/`, as POSIX's `Path::join` did:
    // Windows' join put a `\` into it (`sftp://…/srv\photos`), which no remote root reads
    // back. A native root holding `\` keeps the native join.
    match (root.to_str(), rel.to_str()) {
        (Some(root_text), Some(rel_text)) if !root_text.contains('\\') && rel.is_relative() && !rel.has_root() => {
            if root_text.is_empty() || root_text.ends_with('/') {
                PathBuf::from(format!("{root_text}{rel_text}"))
            } else {
                PathBuf::from(format!("{root_text}/{rel_text}"))
            }
        }
        _ => root.join(rel),
    }
}

/// [`root_anchored`] for wire text and a typed root: the same three rules, answering a
/// canonical app path. The text is app spelling (a pane's path, the transfer dialog's
/// destination box), so its escapes are live.
///
/// - Every spelling of "the volume root" (empty, `.`, `/`, `//`) is `root` itself.
/// - Text that parses as a path on `root`'s volume ([`AppPath::is_on_volume`]: whole
///   names, a UNC server and share without case) is that path, normalized.
/// - Text that names a path on ANOTHER volume (its own scheme, drive, or UNC root, or a
///   folder beside this volume's root on the same server) is refused as
///   [`AnchorRefusal::OffVolume`], ❌ never hung off `root` as a chain of names.
/// - Anything else is volume-relative: its `/` and `.` names go, and the rest hangs off
///   `root`. A POSIX `/x` is volume-relative under every root (the transfer dialog's
///   spelling). `/` is the only separator, so a Windows host never reads a remote name's
///   `\` as one.
///
/// Where the `std::path` form passes a `..` through for the OS to resolve (off the volume,
/// past a symlink), this one refuses it, typed: a `..` is the volume's to answer
/// (`crates/cmdr-fs/DETAILS.md` § "Typed `..`: the volume answers it").
///
/// # Errors
///
/// [`AnchorRefusal::OffVolume`] for another volume's path, and
/// [`AnchorRefusal::NotAppPath`] for a `..` name ([`NotAnAppPath::DotName`]) or what
/// [`AppPath::join_relative`] refuses (a drive or UNC root takes no name holding `\`).
pub fn anchor_at_root(root: &AppPath, wire: &str) -> Result<AppPathBuf, AnchorRefusal> {
    let root = root.to_canonical()?;
    // A POSIX `/x` is also tried where the host reads only drives (the in-memory volume's
    // `/` root on Windows); against a drive root it's no path on that volume, so relative.
    if let Ok(path) = AppPathBuf::from_wire(wire).or_else(|_| AppPathBuf::parse(wire, PathFlavor::Posix)) {
        if path.is_on_volume(&root) {
            return Ok(path);
        }
        if path.kind() != PathKind::Posix {
            return Err(AnchorRefusal::OffVolume);
        }
    }
    let mut tail = String::with_capacity(wire.len());
    for name in wire.split('/') {
        match name {
            "" | "." => continue,
            ".." => return Err(NotAnAppPath::DotName.into()),
            _ => {}
        }
        if !tail.is_empty() {
            tail.push('/');
        }
        tail.push_str(name);
    }
    Ok(root.join_relative(RelativeAppPath::new(&tail)?)?)
}

/// Why [`anchor_at_root`] has no path on the volume for some wire text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnchorRefusal {
    /// The text is a path on another volume: a scheme, drive, or UNC path off this one.
    OffVolume,
    /// The text, or the path it hangs off the root, is no app path.
    NotAppPath(NotAnAppPath),
}

impl From<NotAnAppPath> for AnchorRefusal {
    fn from(why: NotAnAppPath) -> Self {
        Self::NotAppPath(why)
    }
}
