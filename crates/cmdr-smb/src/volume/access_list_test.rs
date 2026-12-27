use smb2::SecurityDescriptor;

use super::{EVERYONE, OWNER_RIGHTS, Verdict, changed_hands, weigh};

pub(crate) const ALLOW: u8 = 0;
const DENY: u8 = 1;
/// A list with a condition on it (`ACCESS_ALLOWED_CALLBACK_ACE`).
const ALLOW_IF: u8 = 9;

pub(crate) const FULL: u32 = 0x001F_01FF;
pub(crate) const READ: u32 = 0x0012_0089;
const READ_WRITE: u32 = 0x0012_019F;
const GENERIC_READ: u32 = 0x8000_0000;
const DELETE: u32 = 0x0001_0000;

const PROTECTED: u16 = 0x1000;
const INHERITED: u8 = 0x10;
const INHERIT_ONLY: u8 = 0x08;

/// `S-1-22-1-n`, how Samba names a Unix user, and `S-1-22-2-n`, a group.
const fn unix(kind: u8, id: u8) -> [u8; 16] {
    [1, 2, 0, 0, 0, 0, 0, 22, kind, 0, 0, 0, id, 0, 0, 0]
}
const ANN: &[u8] = &unix(1, 1);
const BOB: &[u8] = &unix(1, 2);
const EVE: &[u8] = &unix(1, 3);
const ANNS_GROUP: &[u8] = &unix(2, 1);
const BOBS_GROUP: &[u8] = &unix(2, 2);
/// `S-1-5-32-544`.
const ADMINISTRATORS: &[u8] = &[1, 2, 0, 0, 0, 0, 0, 5, 32, 0, 0, 0, 32, 2, 0, 0];

pub(crate) type Entry<'a> = (u8, u8, u32, &'a [u8]);

pub(crate) fn file(owner: &[u8], control: u16, entries: Option<&[Entry<'_>]>) -> SecurityDescriptor {
    let mut bytes = vec![1, 0];
    let present = if entries.is_some() { 0x0004 } else { 0 };
    bytes.extend((0x8000 | present | control).to_le_bytes());
    bytes.extend(20u32.to_le_bytes());
    bytes.extend([0; 8]);
    let list_at = if entries.is_some() { 20 + owner.len() as u32 } else { 0 };
    bytes.extend(list_at.to_le_bytes());
    bytes.extend(owner);
    if let Some(entries) = entries {
        let list: Vec<u8> = entries
            .iter()
            .flat_map(|(kind, flags, rights, who)| {
                let mut entry = vec![*kind, *flags, 8 + who.len() as u8, 0];
                entry.extend(rights.to_le_bytes());
                entry.extend(*who);
                entry
            })
            .collect();
        bytes.extend([2, 0]);
        bytes.extend((8 + list.len() as u16).to_le_bytes());
        bytes.extend((entries.len() as u32).to_le_bytes());
        bytes.extend(list);
    }
    SecurityDescriptor::from_bytes(bytes).expect("a whole descriptor")
}

fn allowing(owner: &[u8], entries: &[(u32, &[u8])]) -> SecurityDescriptor {
    let entries: Vec<Entry<'_>> = entries.iter().map(|(rights, who)| (ALLOW, 0, *rights, *who)).collect();
    file(owner, 0, Some(&entries))
}

/// A new file wears its maker's main group, whatever the old one had, so `ls` shows other group bits too.
#[test]
fn another_group_is_said_too() {
    let of = |group: &[u8]| {
        let mut bytes = file(ANN, 0, None).as_bytes().to_vec();
        let at = u32::try_from(bytes.len()).expect("a short descriptor");
        bytes[8..12].copy_from_slice(&at.to_le_bytes());
        bytes.extend(group);
        SecurityDescriptor::from_bytes(bytes).expect("a whole descriptor")
    };
    assert!(changed_hands(&of(ANNS_GROUP), &of(BOBS_GROUP)));
    assert!(!changed_hands(&of(ANNS_GROUP), &of(ANNS_GROUP)));
    assert!(
        !changed_hands(&file(ANN, 0, None), &of(BOBS_GROUP)),
        "one that doesn't say"
    );
}

/// What a Samba without an ACL module makes of Ann's list on Bob's file: hers, plus entries for the
/// file's own owner and group. ❗ The commonest save there is on a shared NAS, so no note.
#[test]
fn a_file_that_changed_hands_opens_to_the_same_people() {
    let anns = allowing(ANN, &[(FULL, ANN), (READ, ANNS_GROUP), (0, EVERYONE)]);
    let bobs = allowing(
        BOB,
        &[
            (FULL, BOB),
            (0, BOBS_GROUP),
            (READ_WRITE | 0x60, ANN),
            (READ, ANNS_GROUP),
            (0, EVERYONE),
        ],
    );
    assert!(!bobs.grants_same_access_as(&anns), "written differently");
    assert_eq!(weigh(&anns, &bobs), Verdict::Same);
    assert!(changed_hands(&anns, &bobs));
    assert!(!changed_hands(&anns, &anns));
}

/// Whoever owns the file now has a group of their own. Ann never shared the file with it.
#[test]
fn the_new_owners_group_is_not_let_in() {
    let anns = allowing(ANN, &[(FULL, ANN), (READ, ANNS_GROUP)]);
    let bobs = allowing(BOB, &[(FULL, BOB), (READ, BOBS_GROUP), (FULL, ANN), (READ, ANNS_GROUP)]);
    assert_eq!(weigh(&anns, &bobs), Verdict::OpensUp);

    let everybodys = allowing(ANN, &[(FULL, ANN), (READ, EVERYONE)]);
    let bobs = allowing(BOB, &[(FULL, BOB), (READ, BOBS_GROUP), (FULL, ANN), (READ, EVERYONE)]);
    assert_eq!(weigh(&everybodys, &bobs), Verdict::Same, "they could read it already");
}

#[test]
fn anybody_who_gains_a_right_opens_it_up() {
    let private = allowing(ANN, &[(FULL, ANN)]);
    for now in [
        allowing(ANN, &[(FULL, ANN), (READ, EVERYONE)]),
        allowing(ANN, &[(FULL, ANN), (READ, EVE)]),
        allowing(BOB, &[(FULL, BOB), (READ, EVE)]),
        allowing(ANN, &[(FULL, ANN), (GENERIC_READ, EVE)]),
        file(ANN, 0, None),
    ] {
        assert_eq!(weigh(&private, &now), Verdict::OpensUp, "{now:?}");
    }
    let shared = allowing(ANN, &[(FULL, ANN), (READ, EVE)]);
    let writable = allowing(ANN, &[(FULL, ANN), (READ | DELETE, EVE)]);
    assert_eq!(weigh(&shared, &writable), Verdict::OpensUp);
}

/// `Administrators` as the owner is everybody in it, ❌ not the person who saved.
#[test]
fn a_group_that_owns_the_file_is_not_excused() {
    let private = allowing(ANN, &[(FULL, ANN)]);
    let now = allowing(ADMINISTRATORS, &[(FULL, ANN), (FULL, ADMINISTRATORS)]);
    assert_eq!(weigh(&private, &now), Verdict::OpensUp);
    let now = allowing(EVERYONE, &[(FULL, ANN), (READ, EVERYONE)]);
    assert_eq!(weigh(&private, &now), Verdict::OpensUp);
}

/// How Samba names a Unix group. ❗ Everybody in it, so a file that's theirs now is no longer private.
#[test]
fn a_unix_group_that_owns_the_file_is_not_excused() {
    let private = allowing(ANN, &[(FULL, ANN)]);
    let now = allowing(BOBS_GROUP, &[(FULL, ANN), (FULL, BOBS_GROUP)]);
    assert_eq!(weigh(&private, &now), Verdict::OpensUp);
    let theirs = allowing(BOBS_GROUP, &[(FULL, ANN), (READ, BOBS_GROUP)]);
    let now = allowing(ANN, &[(FULL, ANN), (READ_WRITE, BOBS_GROUP)]);
    assert_eq!(weigh(&theirs, &now), Verdict::OpensUp, "nor is one it belonged to");
}

#[test]
fn owner_rights_go_with_the_file() {
    let anns = allowing(ANN, &[(FULL, ANN), (READ, OWNER_RIGHTS)]);
    let bobs = allowing(BOB, &[(FULL, ANN), (FULL, OWNER_RIGHTS)]);
    assert_eq!(weigh(&anns, &bobs), Verdict::Same);
}

/// Somebody may be kept out who wasn't, the old owner included.
#[test]
fn a_right_that_is_gone_is_worth_a_look() {
    let shared = allowing(ANN, &[(FULL, ANN), (READ, EVE)]);
    assert_eq!(weigh(&shared, &allowing(ANN, &[(FULL, ANN)])), Verdict::CantTell);
    let bobs_alone = allowing(BOB, &[(FULL, BOB), (READ, EVE)]);
    assert_eq!(weigh(&shared, &bobs_alone), Verdict::CantTell);
}

/// A lost deny lets in whoever it named.
#[test]
fn a_deny_counts() {
    let but_not_eve = file(ANN, 0, Some(&[(DENY, 0, FULL, EVE), (ALLOW, 0, READ, EVERYONE)]));
    let everyone = allowing(ANN, &[(READ, EVERYONE)]);
    assert_eq!(weigh(&but_not_eve, &everyone), Verdict::OpensUp);
    let too_late = file(ANN, 0, Some(&[(ALLOW, 0, READ, EVERYONE), (DENY, 0, FULL, EVE)]));
    assert_eq!(weigh(&but_not_eve, &too_late), Verdict::OpensUp);
    // The same for each of them alone, but who's in both groups?
    let two_groups = file(
        ANN,
        0,
        Some(&[(DENY, 0, READ, ANNS_GROUP), (ALLOW, 0, READ, BOBS_GROUP)]),
    );
    let turned = file(
        ANN,
        0,
        Some(&[(ALLOW, 0, READ, BOBS_GROUP), (DENY, 0, READ, ANNS_GROUP)]),
    );
    assert_eq!(weigh(&two_groups, &turned), Verdict::CantTell);
}

/// ❗ Eve is one of the users, for all anybody knows.
#[test]
fn a_lost_deny_opens_the_file_to_whoever_it_kept_out() {
    let but_not_eve = file(ANN, 0, Some(&[(DENY, 0, FULL, EVE), (ALLOW, 0, READ, ANNS_GROUP)]));
    let any_of_them = allowing(ANN, &[(READ, ANNS_GROUP)]);
    assert_eq!(weigh(&but_not_eve, &any_of_them), Verdict::OpensUp);

    let not_even_write = file(ANN, 0, Some(&[(DENY, 0, READ, EVE), (ALLOW, 0, READ, ANNS_GROUP)]));
    assert_eq!(
        weigh(&but_not_eve, &not_even_write),
        Verdict::CantTell,
        "she still can't read"
    );
    let ann_alone = allowing(ANN, &[(FULL, ANN)]);
    let was = file(ANN, 0, Some(&[(DENY, 0, FULL, EVE), (ALLOW, 0, FULL, ANN)]));
    assert_eq!(
        weigh(&was, &ann_alone),
        Verdict::CantTell,
        "nobody she could be may open it"
    );
}

/// `user:eve:---`: a Unix ACL goes by the entry that names somebody, whatever their groups may.
#[test]
fn a_lost_entry_that_allows_nothing_counts_as_a_lost_deny() {
    let list = [(FULL, ANN), (0, EVE), (READ, ANNS_GROUP), (0, EVERYONE)];
    let was = allowing(ANN, &list);
    let without_her = allowing(ANN, &[(FULL, ANN), (READ, ANNS_GROUP), (0, EVERYONE)]);
    assert_eq!(weigh(&was, &without_her), Verdict::OpensUp);

    let bobs = allowing(BOB, &[&list[..], &[(FULL, BOB), (0, BOBS_GROUP)]].concat());
    assert_eq!(weigh(&was, &bobs), Verdict::Same, "it's still there");
    let private = allowing(ANN, &[(FULL, ANN), (0, EVE), (0, EVERYONE)]);
    let bobs = allowing(BOB, &[(FULL, BOB), (FULL, ANN)]);
    assert_eq!(weigh(&private, &bobs), Verdict::Same, "nobody she could be may open it");
}

#[test]
fn an_entry_nobody_understands_is_no_proof() {
    let sometimes = file(ANN, 0, Some(&[(ALLOW, 0, FULL, ANN), (ALLOW_IF, 0, READ, EVE)]));
    let plain = allowing(ANN, &[(FULL, ANN)]);
    assert_eq!(weigh(&sometimes, &plain), Verdict::CantTell);
    assert_eq!(weigh(&plain, &sometimes), Verdict::CantTell);
    let wide_open = allowing(ANN, &[(FULL, ANN), (READ, EVERYONE)]);
    assert_eq!(weigh(&sometimes, &wide_open), Verdict::OpensUp);
}

/// Open to the same people now, and a later change to the folder reaches one of them only.
#[test]
fn what_the_folder_may_still_change_counts() {
    let entry = [(ALLOW, 0, FULL, ANN)];
    let handed_down = [(ALLOW, INHERITED, FULL, ANN)];
    let (cut_off, open) = (file(ANN, PROTECTED, Some(&entry)), file(ANN, 0, Some(&entry)));
    assert_eq!(weigh(&cut_off, &open), Verdict::CantTell);
    assert_eq!(weigh(&file(ANN, 0, Some(&handed_down)), &open), Verdict::CantTell);
}

#[test]
fn an_entry_for_what_is_inside_a_folder_says_nothing_of_a_file() {
    let plain = allowing(ANN, &[(FULL, ANN)]);
    let with_one = file(
        ANN,
        0,
        Some(&[(ALLOW, 0, FULL, ANN), (ALLOW, INHERIT_ONLY, FULL, EVERYONE)]),
    );
    assert_eq!(weigh(&plain, &with_one), Verdict::Same);
}
