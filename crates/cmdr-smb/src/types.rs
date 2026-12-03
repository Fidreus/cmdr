//! The share-listing vocabulary: what a server said it offers, and how the
//! attempt went.
//!
//! Every type here crosses IPC, so it carries serde and `specta::Type`. The
//! refusal, [`ShareListError`], is filesystem vocabulary (a share-list listing
//! refuses with it, `cmdr_fs::share_list`), re-exported here so callers keep
//! writing `cmdr_smb::ShareListError`.

use serde::{Deserialize, Serialize};

pub use cmdr_fs::share_list::ShareListError;

/// Information about a discovered share.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ShareInfo {
    /// The share name as the server spells it (`archive`, never `//nas/archive`).
    pub name: String,
    /// False for printer/IPC shares.
    pub is_disk: bool,
    /// The server's own description of the share, when it set one.
    pub comment: Option<String>,
    /// A hidden disk share: its name ends in `$` (`C$`, `ADMIN$`, a share someone hid), or
    /// the server flags it `STYPE_SPECIAL`. Its share-list row is hidden
    /// (`FileEntry::is_hidden`), so a pane shows it, dimmed, only while hidden files are
    /// shown.
    pub is_hidden: bool,
}

/// Authentication mode detected for a host.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum AuthMode {
    /// The server let an anonymous session list its shares.
    GuestAllowed,
    /// The server turned the anonymous session away; a sign-in is needed.
    CredsRequired,
    /// Not yet checked or check failed.
    Unknown,
}

/// Result of a share listing operation.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ShareListResult {
    /// Disk shares only, hidden ones included (each says so in `is_hidden`).
    pub shares: Vec<ShareInfo>,
    /// What the listing attempt learned about the server's auth stance.
    pub auth_mode: AuthMode,
    /// True when this answer came from the in-memory cache rather than the wire.
    pub from_cache: bool,
}

/// Converts smb2 share info to Cmdr's ShareInfo type. smb2's listing already keeps only
/// disk shares (never `IPC$` or a printer); every listing here asks it for the hidden ones
/// too, and this marks them by smb2's own rule (a trailing `$`, or `STYPE_SPECIAL`).
pub fn convert_shares(shares: Vec<smb2::ShareInfo>) -> Vec<ShareInfo> {
    shares
        .into_iter()
        .map(|share| ShareInfo {
            is_hidden: share.name.ends_with('$') || share.share_type & smb2::rpc::srvsvc::STYPE_SPECIAL != 0,
            name: share.name,
            is_disk: true,
            comment: if share.comment.is_empty() {
                None
            } else {
                Some(share.comment)
            },
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn test_convert_shares() {
        let smb2_shares = vec![
            smb2::ShareInfo {
                name: "Documents".to_string(),
                share_type: 0,
                comment: "My documents".to_string(),
            },
            smb2::ShareInfo {
                name: "Public".to_string(),
                share_type: 0,
                comment: String::new(),
            },
        ];

        let result = convert_shares(smb2_shares);
        assert_eq!(result.len(), 2);

        assert_eq!(result[0].name, "Documents");
        assert!(result[0].is_disk);
        assert_eq!(result[0].comment.as_deref(), Some("My documents"));

        assert_eq!(result[1].name, "Public");
        assert!(result[1].is_disk);
        assert!(result[1].comment.is_none());
        assert!(!result[0].is_hidden && !result[1].is_hidden);
    }

    /// A share whose name ends in `$`, or that the server flags `STYPE_SPECIAL`, is hidden:
    /// the share list shows it only to a person showing hidden files.
    #[test]
    fn a_dollar_share_or_a_special_one_is_hidden() {
        let shares = vec![
            smb2::ShareInfo {
                name: "C$".to_string(),
                share_type: smb2::rpc::srvsvc::STYPE_SPECIAL,
                comment: "Default share".to_string(),
            },
            smb2::ShareInfo {
                name: "Archive$".to_string(),
                share_type: 0,
                comment: String::new(),
            },
            smb2::ShareInfo {
                name: "Backups".to_string(),
                share_type: smb2::rpc::srvsvc::STYPE_SPECIAL,
                comment: String::new(),
            },
            smb2::ShareInfo {
                name: "Public".to_string(),
                share_type: 0,
                comment: String::new(),
            },
        ];

        let hidden: Vec<(String, bool)> = convert_shares(shares)
            .into_iter()
            .map(|share| (share.name, share.is_hidden))
            .collect();
        assert_eq!(
            hidden,
            vec![
                ("C$".to_string(), true),
                ("Archive$".to_string(), true),
                ("Backups".to_string(), true),
                ("Public".to_string(), false),
            ]
        );
    }
}
