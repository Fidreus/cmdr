//! The attribute flags a listing carries on a row ([`ListedFlags`]), so the Attributes column and
//! its sort read them with no extra I/O.

use super::{DosAttributes, UserFlags};

/// The flags a row's own listing reported, tagged by the scheme that produced them, so the
/// frontend knows "DOS letters" from the row itself. On the wire: `{ "user": n }` or
/// `{ "dos": n }`, `n` the raw bits (bit layouts on [`UserFlags`] and [`DosAttributes`]).
///
/// A row carries `None` where its backend lists no flags at all, and where a local row has none
/// set. A DOS row with no letters set is still `Dos(NONE)`: the share said "none".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum ListedFlags {
    /// BSD user flags: a local macOS row (Hidden, Locked, Append-only, No-dump).
    User(UserFlags),
    /// DOS attributes: an SMB row (Read-only, Hidden, System, Archive).
    Dos(DosAttributes),
}

impl ListedFlags {
    /// A local row's flags: `None` when it wears none.
    pub fn from_user(flags: UserFlags) -> Option<Self> {
        (!flags.is_empty()).then_some(Self::User(flags))
    }

    /// An SMB row's attributes: always present, even when empty.
    pub fn from_dos(attributes: DosAttributes) -> Option<Self> {
        Some(Self::Dos(attributes))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serializes_as_a_tagged_raw_byte() {
        let user = ListedFlags::User(UserFlags::LOCKED);
        assert_eq!(serde_json::to_string(&user).unwrap(), r#"{"user":2}"#);
        let dos = ListedFlags::Dos(DosAttributes::READ_ONLY | DosAttributes::HIDDEN);
        assert_eq!(serde_json::to_string(&dos).unwrap(), r#"{"dos":3}"#);
        assert_eq!(serde_json::from_str::<ListedFlags>(r#"{"dos":3}"#).unwrap(), dos);
    }

    #[test]
    fn an_empty_local_set_is_none_and_an_empty_dos_set_is_not() {
        assert_eq!(ListedFlags::from_user(UserFlags::NONE), None);
        assert_eq!(
            ListedFlags::from_user(UserFlags::HIDDEN),
            Some(ListedFlags::User(UserFlags::HIDDEN))
        );
        assert_eq!(
            ListedFlags::from_dos(DosAttributes::NONE),
            Some(ListedFlags::Dos(DosAttributes::NONE))
        );
    }

    #[test]
    fn from_st_flags_reads_the_four_user_bits_and_ignores_system_flags() {
        assert_eq!(UserFlags::from_st_flags(0), UserFlags::NONE);
        assert_eq!(UserFlags::from_st_flags(0x8000), UserFlags::HIDDEN);
        assert_eq!(UserFlags::from_st_flags(0x2), UserFlags::LOCKED);
        assert_eq!(UserFlags::from_st_flags(0x4), UserFlags::APPEND_ONLY);
        assert_eq!(UserFlags::from_st_flags(0x1), UserFlags::NO_DUMP);
        // SF_IMMUTABLE (0x20000), SF_ARCHIVED (0x10000), UF_COMPRESSED (0x20): never in the set.
        assert_eq!(UserFlags::from_st_flags(0x20000 | 0x10000 | 0x20), UserFlags::NONE);
        assert_eq!(UserFlags::from_st_flags(u32::MAX), UserFlags::ALL);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn from_st_flags_literals_match_libc() {
        assert_eq!(UserFlags::from_st_flags(libc::UF_HIDDEN), UserFlags::HIDDEN);
        assert_eq!(UserFlags::from_st_flags(libc::UF_IMMUTABLE), UserFlags::LOCKED);
        assert_eq!(UserFlags::from_st_flags(libc::UF_APPEND), UserFlags::APPEND_ONLY);
        assert_eq!(UserFlags::from_st_flags(libc::UF_NODUMP), UserFlags::NO_DUMP);
    }
}
