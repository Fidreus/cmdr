//! The rename dialog's widest scope: every item Spotlight finds carrying a tag on one local
//! disk. Spotlight finds; the operation re-reads every hit before it writes, since the index
//! can lag a fresh write, and the shared name rule decides what really matches.
//!
//! The query is `kMDItemUserTags == '<name>'cd`: `c` makes it case-insensitive and `d`
//! diacritic-insensitive, a superset of Finder's rule (case and Unicode form only), so no
//! spelling is missed and the re-read drops the extra hits (verified on macOS 27.2.1:
//! `== 'work'` misses a file tagged `Work`, `== 'work'c` finds it, `mdfind`, 2026-12-20).

use cmdr_fs::app_path::{AppPathBuf, PathArithmetic};
use cmdr_fs::volume::BackendKind;

/// Spotlight's hits for items carrying `name` on `volume_id`'s disk, or `None` where it can't
/// answer: not a local disk, or `mdfind` didn't run. Shares and unindexed drives have no hits.
pub(crate) fn spotlight_items(volume_id: &str, name: &str) -> Option<Vec<AppPathBuf>> {
    let manager = crate::file_system::volume::manager::get_volume_manager();
    let volume = manager.get(volume_id)?;
    if volume.backend_kind() != BackendKind::Local {
        return None;
    }
    let root = volume.root().to_native().ok()?;
    let output = std::process::Command::new("/usr/bin/mdfind")
        .arg("-0")
        .arg("-onlyin")
        .arg(&root)
        .arg(query_for(name))
        .output()
        .ok()?;
    if !output.status.success() {
        log::warn!(target: "tags", "Spotlight's search for a tag ended with {:?}", output.status.code());
        return None;
    }
    let volumes = manager.list_volumes_with_handles();
    let hits = output
        .stdout
        .split(|byte| *byte == 0)
        .filter(|hit| !hit.is_empty())
        .filter_map(|hit| std::str::from_utf8(hit).ok())
        // `mdfind` prints native paths, crossed once here.
        .filter_map(|hit| AppPathBuf::from_native(cmdr_fs::native_text::os_path(hit)).ok())
        // Another drive mounted inside this one's root belongs to that drive's volume.
        .filter(|hit| {
            volumes
                .iter()
                .filter(|(_, other)| hit.starts_with(other.root()))
                .max_by_key(|(_, other)| other.root().names().count())
                .is_some_and(|(id, _)| id == volume_id)
        })
        .collect();
    Some(hits)
}

/// The Spotlight query for items carrying `name`, its quote, backslash, and wildcard escaped.
fn query_for(name: &str) -> String {
    let mut escaped = String::with_capacity(name.len());
    for c in name.chars() {
        if matches!(c, '\\' | '\'' | '"' | '*') {
            escaped.push('\\');
        }
        escaped.push(c);
    }
    format!("kMDItemUserTags == '{escaped}'cd")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_escaped_inside_its_quotes() {
        assert_eq!(query_for("Work"), "kMDItemUserTags == 'Work'cd");
        assert_eq!(query_for("it's *big*"), "kMDItemUserTags == 'it\\'s \\*big\\*'cd");
        assert_eq!(query_for("a\\b\"c"), "kMDItemUserTags == 'a\\\\b\\\"c'cd");
    }
}
