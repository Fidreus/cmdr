//! What one file's access list means beside another's: whether a file that got the first one's list
//! ended up open to more people than the first is. Pure; `access.rs` reads and sets the lists.
//!
//! smb2's `grants_same_access_as` compares what's written, so it calls two lists different that
//! open a file to the same people. Two such pairs come up at every save of somebody else's file
//! (`DETAILS.md` § "Who may open a saved file"), and a note about each would teach people to ignore
//! it. So a difference is weighed here: person by person, for everyone but the two owners.
//!
//! ❗ In doubt it answers [`Verdict::CantTell`], ❌ never [`Verdict::Same`].

use std::collections::BTreeSet;

use smb2::SecurityDescriptor;

/// What the new file's access comes to beside the old one's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Verdict {
    /// The same people may do the same, but for what an owner always may.
    Same,
    /// Somebody may do something they couldn't.
    OpensUp,
    /// Fewer may, or the lists don't say enough.
    CantTell,
}

/// `INHERIT_ONLY_ACE` and `INHERITED_ACE` in an entry's flags (MS-DTYP § 2.4.4.1).
const INHERIT_ONLY: u8 = 0x08;
const INHERITED: u8 = 0x10;

pub(super) const EVERYONE: &[u8] = &[1, 1, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0];
/// `OWNER RIGHTS`, `S-1-3-4`: whoever the owner is.
const OWNER_RIGHTS: &[u8] = &[1, 1, 0, 0, 0, 0, 0, 3, 4, 0, 0, 0];
/// What every `S-1-5-32-…` starts with: the server's own groups, such as its administrators.
const A_BUILT_IN_GROUP: &[u8] = &[1, 2, 0, 0, 0, 0, 0, 5, 32, 0, 0, 0];
/// What Samba's `S-1-22-1-…`, one Unix user, and `S-1-22-2-…`, a Unix group, start with.
const A_UNIX_USER: &[u8] = &[1, 2, 0, 0, 0, 0, 0, 22, 1, 0, 0, 0];
const A_UNIX_GROUP: &[u8] = &[1, 2, 0, 0, 0, 0, 0, 22, 2, 0, 0, 0];

/// The rights that are about the file's content and what it wears. The rest (delete, read and change
/// the permissions) an owner has or can take anyway.
const CONTENT_RIGHTS: u32 = 0x0000_01FF;

/// One allow or deny entry that says something about the file itself.
struct Entry<'a> {
    allows: bool,
    rights: u32,
    who: &'a [u8],
}

/// A descriptor's list, read for [`weigh`].
struct List<'a> {
    entries: Vec<Entry<'a>>,
    /// It has an entry of a kind nothing here understands (a condition, an object's own).
    has_others: bool,
    inherits: bool,
    protected: bool,
}

/// Weighs `now`, the list a file ended up with, against `was`, the one it was to get.
pub(super) fn weigh(was: &SecurityDescriptor, now: &SecurityDescriptor) -> Verdict {
    if now.grants_same_access_as(was) {
        return Verdict::Same;
    }
    let (Some(old), Some(new)) = (List::of(was), List::of(now)) else {
        // No list lets everybody do everything.
        return match now.dacl() {
            None => Verdict::OpensUp,
            Some(_) => Verdict::CantTell,
        };
    };
    let (old_owner, new_owner) = (owner_of(was), owner_of(now));
    // The new owner made the file and may always change its list. ❗ Not when that's a whole group.
    let is_new_owner = |who: &[u8]| who == OWNER_RIGHTS || new_owner.is_some_and(|o| o == who && is_one_account(o));
    // The old one could give themselves any right, so none is new to them.
    let is_old_owner = |who: &[u8]| old_owner.is_some_and(|o| o == who && is_one_account(o));

    let people: BTreeSet<&[u8]> = old.entries.iter().chain(&new.entries).map(|entry| entry.who).collect();
    // Who `who` could be a member of, and what those may do now.
    let others_may = |who: &[u8]| {
        let could_be = |other: &&&[u8]| {
            **other != who && !is_new_owner(other) && !is_old_owner(other) && !other.starts_with(A_UNIX_USER)
        };
        people
            .iter()
            .filter(could_be)
            .fold(0, |may, other| may | new.rights_of(other))
    };
    let mut somebody_lost = false;
    for who in people.iter().copied().filter(|who| !is_new_owner(who)) {
        let (had, has) = (old.rights_of(who), new.rights_of(who));
        if is_old_owner(who) {
            somebody_lost |= had & !has & CONTENT_RIGHTS != 0;
            continue;
        }
        let no_longer_kept_out = old.kept_from(who) & !new.kept_from(who);
        if has & !had != 0 || no_longer_kept_out & others_may(who) != 0 {
            return Verdict::OpensUp;
        }
        somebody_lost |= had != has;
    }
    // With a deny, what a member of two groups may do depends on the order, which one person at a
    // time doesn't show.
    let has_denies = |list: &List<'_>| list.entries.iter().any(|entry| !entry.allows);
    // What the folder may still do to the file later.
    let follows_its_folder_alike = old.protected == new.protected && old.inherits == new.inherits;
    let is_clear = !somebody_lost
        && follows_its_folder_alike
        && !(old.has_others || new.has_others || has_denies(&old) || has_denies(&new));
    match is_clear {
        true => Verdict::Same,
        false => Verdict::CantTell,
    }
}

/// Whether the two files belong to different accounts, or to different groups. `false` where either
/// doesn't say.
pub(super) fn changed_hands(was: &SecurityDescriptor, now: &SecurityDescriptor) -> bool {
    let differ = |was, now| matches!((was, now), (Some(was), Some(now)) if was != now);
    differ(owner_of(was), owner_of(now)) || differ(sid_from(was, 8), sid_from(now, 8))
}

/// ❗ A domain's group can't be told from a domain's user by its SID, so one that owns a file passes
/// for one account (`DETAILS.md` § "Who may open a saved file").
fn is_one_account(who: &[u8]) -> bool {
    who != EVERYONE && !who.starts_with(A_BUILT_IN_GROUP) && !who.starts_with(A_UNIX_GROUP)
}

/// The owner's SID (MS-DTYP § 2.4.6). smb2 checked that it's whole.
pub(super) fn owner_of(descriptor: &SecurityDescriptor) -> Option<&[u8]> {
    sid_from(descriptor, 4)
}

/// The SID whose offset the header has at `field`: the owner's at 4, the group's at 8.
fn sid_from(descriptor: &SecurityDescriptor, field: usize) -> Option<&[u8]> {
    let bytes = descriptor.as_bytes();
    let at = usize::try_from(u32_at(bytes, field)?).ok().filter(|at| *at != 0)?;
    sid_at(bytes, at)
}

impl<'a> List<'a> {
    /// `None` without a list.
    fn of(descriptor: &'a SecurityDescriptor) -> Option<Self> {
        let protected = descriptor.dacl()?.is_protected();
        let bytes = descriptor.as_bytes();
        let at = usize::try_from(u32_at(bytes, 16)?).ok()?;
        let mut list = Self {
            entries: Vec::new(),
            has_others: false,
            inherits: false,
            protected,
        };
        let mut at_entry = at.checked_add(8)?;
        for _ in 0..u16_at(bytes, at.checked_add(4)?)? {
            let (kind, flags) = (*bytes.get(at_entry)?, *bytes.get(at_entry + 1)?);
            list.inherits |= flags & INHERITED != 0;
            match kind {
                _ if flags & INHERIT_ONLY != 0 => {}
                0 | 1 => list.entries.push(Entry {
                    allows: kind == 0,
                    rights: spelled_out(u32_at(bytes, at_entry + 4)?),
                    who: sid_at(bytes, at_entry + 8)?,
                }),
                _ => list.has_others = true,
            }
            at_entry = at_entry.checked_add(usize::from(u16_at(bytes, at_entry + 2)?))?;
        }
        Some(list)
    }

    /// What somebody who is `who` and nobody else may do.
    fn rights_of(&self, who: &[u8]) -> u32 {
        self.said_of(|entry| entry.who == who || entry.who == EVERYONE).0
    }

    /// What the entries that name `who` keep them from, whatever a group of theirs may: what's
    /// denied, and everything where one allows nothing. That's how Samba shows a Unix ACL's
    /// `user:eve:---`, which beats every group's entry. ❌ Not for everyone: `other::---` is in most
    /// lists there, and says nothing about a group.
    fn kept_from(&self, who: &[u8]) -> u32 {
        let (_, denied) = self.said_of(|entry| entry.who == who);
        let allows_nothing = |entry: &Entry<'_>| entry.who == who && entry.allows && entry.rights == 0;
        match who != EVERYONE && self.entries.iter().any(allows_nothing) {
            true => u32::MAX,
            false => denied,
        }
    }

    /// What the entries `about` somebody allow and deny. The first word on each right counts.
    fn said_of(&self, about: impl Fn(&Entry<'_>) -> bool) -> (u32, u32) {
        let (mut may, mut may_not) = (0, 0);
        let about_them = self.entries.iter().filter(|entry| about(entry));
        for entry in about_them {
            match entry.allows {
                true => may |= entry.rights & !may_not,
                false => may_not |= entry.rights & !may,
            }
        }
        (may, may_not)
    }
}

/// The generic rights as the file rights they stand for (MS-DTYP § 2.4.3).
fn spelled_out(rights: u32) -> u32 {
    let generics = [
        (0x8000_0000, 0x0012_0089),
        (0x4000_0000, 0x0012_0116),
        (0x2000_0000, 0x0012_00A0),
        (0x1000_0000, 0x001F_01FF),
    ];
    generics
        .into_iter()
        .fold(rights, |rights, (generic, stands_for)| match rights & generic {
            0 => rights,
            _ => (rights & !generic) | stands_for,
        })
}

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    let two = bytes.get(at..at.checked_add(2)?)?;
    Some(u16::from_le_bytes(two.try_into().ok()?))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    let four = bytes.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes(four.try_into().ok()?))
}

fn sid_at(bytes: &[u8], at: usize) -> Option<&[u8]> {
    let subs = usize::from(*bytes.get(at.checked_add(1)?)?);
    bytes.get(at..at.checked_add(8 + 4 * subs)?)
}

#[cfg(test)]
#[path = "access_list_test.rs"]
pub(super) mod access_list_test;
