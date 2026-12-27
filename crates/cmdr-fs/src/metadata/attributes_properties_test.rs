//! Properties of [`AttributeChange`] over any item and any change built through its public
//! builders: each touched bit lands as asked (smart execute's rule included), every other bit
//! survives per item, a second application changes nothing, a folder's DOS read-only never
//! moves, a link is never changed, and the per-bit answer is the LAST builder call's (so a
//! bit is never both turned on and off). The model is a plain per-bit map, written here
//! apart from `Toggles`, so a slip in either shows as a disagreement.

use proptest::prelude::*;

use super::{AttributeChange, AttributeModel, AttributeState, BitChange, DosAttributes, MODE_BITS};
use crate::file_identity::FileId;
use crate::metadata::UserFlags;
use crate::volume::EntryKind;

const EXECUTE_BITS: u32 = 0o111;
const FLAGS: [UserFlags; 4] = [
    UserFlags::HIDDEN,
    UserFlags::LOCKED,
    UserFlags::APPEND_ONLY,
    UserFlags::NO_DUMP,
];
const DOS: [DosAttributes; 4] = [
    DosAttributes::READ_ONLY,
    DosAttributes::HIDDEN,
    DosAttributes::SYSTEM,
    DosAttributes::ARCHIVE,
];

/// One builder call, in the order a dialog or the tool makes them.
#[derive(Debug, Clone, Copy)]
enum Call {
    Mode(u32, BitChange),
    Flags(u8, BitChange),
    Dos(u8, BitChange),
}

fn bit_change() -> impl Strategy<Value = BitChange> {
    prop_oneof![Just(BitChange::Keep), Just(BitChange::On), Just(BitChange::Off)]
}

fn call() -> impl Strategy<Value = Call> {
    prop_oneof![
        // Past `MODE_BITS` too: the builder masks.
        (any::<u32>(), bit_change()).prop_map(|(bits, change)| Call::Mode(bits, change)),
        (0u8..16, bit_change()).prop_map(|(bits, change)| Call::Flags(bits, change)),
        (0u8..16, bit_change()).prop_map(|(bits, change)| Call::Dos(bits, change)),
    ]
}

fn flags_of(bits: u8) -> UserFlags {
    FLAGS
        .iter()
        .enumerate()
        .filter(|(at, _)| bits & (1 << at) != 0)
        .fold(UserFlags::NONE, |set, (_, flag)| set | *flag)
}

fn dos_of(bits: u8) -> DosAttributes {
    DOS.iter()
        .enumerate()
        .filter(|(at, _)| bits & (1 << at) != 0)
        .fold(DosAttributes::NONE, |set, (_, attribute)| set | *attribute)
}

fn kind() -> impl Strategy<Value = EntryKind> {
    prop_oneof![
        Just(EntryKind::File),
        Just(EntryKind::Directory),
        Just(EntryKind::Symlink)
    ]
}

prop_compose! {
    fn item()(
        mode in proptest::option::of(0u32..=MODE_BITS),
        flags in 0u8..16,
        dos in 0u8..16,
        kind in kind(),
        has_acl in any::<bool>(),
        system_locked in any::<bool>(),
        node in proptest::option::of(any::<u64>()),
    ) -> AttributeState {
        AttributeState {
            mode,
            flags: flags_of(flags),
            dos: dos_of(dos),
            kind,
            has_acl,
            system_locked,
            identity: node.map(|node| FileId::from_stored(1, u128::from(node))),
            owner: None,
        }
    }
}

prop_compose! {
    fn change()(calls in proptest::collection::vec(call(), 0..12), smart in any::<bool>()) -> (AttributeChange, Model) {
        let mut change = AttributeChange::NONE;
        let mut model = Model::default();
        for call in calls {
            match call {
                Call::Mode(bits, to) => {
                    change = change.with_mode(bits, to);
                    model.mode(bits & MODE_BITS, to);
                }
                Call::Flags(bits, to) => {
                    change = change.with_flags(flags_of(bits), to);
                    model.flags(bits, to);
                }
                Call::Dos(bits, to) => {
                    change = change.with_dos(dos_of(bits), to);
                    model.dos(bits, to);
                }
            }
        }
        (change.with_smart_execute(smart), model)
    }
}

/// What the builder calls asked for, bit by bit: the last call that named a bit wins.
#[derive(Debug, Clone)]
struct Model {
    mode: [BitChange; 12],
    flags: [BitChange; 4],
    dos: [BitChange; 4],
}

impl Default for Model {
    fn default() -> Self {
        Self {
            mode: [BitChange::Keep; 12],
            flags: [BitChange::Keep; 4],
            dos: [BitChange::Keep; 4],
        }
    }
}

impl Model {
    fn mode(&mut self, bits: u32, to: BitChange) {
        for (at, slot) in self.mode.iter_mut().enumerate() {
            if bits & (1 << at) != 0 {
                *slot = to;
            }
        }
    }

    fn flags(&mut self, bits: u8, to: BitChange) {
        for (at, slot) in self.flags.iter_mut().enumerate() {
            if bits & (1 << at) != 0 {
                *slot = to;
            }
        }
    }

    fn dos(&mut self, bits: u8, to: BitChange) {
        for (at, slot) in self.dos.iter_mut().enumerate() {
            if bits & (1 << at) != 0 {
                *slot = to;
            }
        }
    }
}

/// `current`'s bit after a change asking `to` of it.
fn lands(current: bool, to: BitChange) -> bool {
    match to {
        BitChange::Keep => current,
        BitChange::On => true,
        BitChange::Off => false,
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(4096))]

    /// Every bit of the target is what the model says: touched bits land (smart execute
    /// keeps a file without any `x` without one; a folder's DOS read-only stays), and every
    /// untouched bit is the item's own. Everything a write never lands (kind, ACL, system
    /// lock, identity) is the item's.
    #[test]
    fn every_bit_of_the_target_is_the_one_asked_for_or_the_items_own(
        current in item(),
        (change, model) in change(),
    ) {
        let target = change.target(&current);
        prop_assert_eq!(
            (target.kind, target.has_acl, target.system_locked, target.identity),
            (current.kind, current.has_acl, current.system_locked, current.identity)
        );
        if current.kind == EntryKind::Symlink {
            prop_assert_eq!(target, current, "a link is never changed");
            return Ok(());
        }
        match (current.mode, target.mode) {
            (None, None) => {}
            (Some(mode), Some(landed)) => {
                let smart_holds_x_off =
                    change.smart_execute() && current.kind == EntryKind::File && mode & EXECUTE_BITS == 0;
                for (at, asked) in model.mode.iter().enumerate() {
                    let bit = 1u32 << at;
                    let mut to = *asked;
                    if smart_holds_x_off && bit & EXECUTE_BITS != 0 && to == BitChange::On {
                        to = BitChange::Keep;
                    }
                    prop_assert_eq!(landed & bit != 0, lands(mode & bit != 0, to), "mode bit {:o}", bit);
                }
            }
            (had, got) => prop_assert!(false, "a mode appeared or vanished: {:?} -> {:?}", had, got),
        }
        for (at, flag) in FLAGS.iter().enumerate() {
            prop_assert_eq!(
                target.flags.contains(*flag),
                lands(current.flags.contains(*flag), model.flags[at]),
                "flag {:?}",
                flag
            );
        }
        for (at, attribute) in DOS.iter().enumerate() {
            let mut to = model.dos[at];
            if *attribute == DosAttributes::READ_ONLY && current.kind != EntryKind::File {
                to = BitChange::Keep;
            }
            prop_assert_eq!(
                target.dos.contains(*attribute),
                lands(current.dos.contains(*attribute), to),
                "DOS attribute {:?}",
                attribute
            );
        }
    }

    /// Applying the target again changes nothing: a change is a state, not a delta, so an
    /// undo's recheck and a retried walk agree on what "already right" means.
    #[test]
    fn the_target_is_idempotent(current in item(), (change, _) in change()) {
        let once = change.target(&current);
        prop_assert_eq!(change.target(&once), once);
        prop_assert!(change.is_noop_for(&once));
    }

    /// The per-bit answers are the last builder call's, so no bit reads as both on and off,
    /// whatever order the calls came in.
    #[test]
    fn each_bit_answers_the_last_call_that_named_it((change, model) in change()) {
        for (at, asked) in model.mode.iter().enumerate() {
            prop_assert_eq!(change.mode_bit(1 << at), *asked, "mode bit {}", at);
        }
        for (at, flag) in FLAGS.iter().enumerate() {
            prop_assert_eq!(change.flag(*flag), model.flags[at]);
        }
        for (at, attribute) in DOS.iter().enumerate() {
            prop_assert_eq!(change.dos_attribute(*attribute), model.dos[at]);
        }
        let touched = model.mode.iter().chain(&model.flags).chain(&model.dos).any(|to| *to != BitChange::Keep);
        prop_assert_eq!(change.is_empty(), !touched);
    }

    /// A change restricted to what a path offers moves nothing else, and a write of its
    /// target passes the guards a backend runs against that model.
    #[test]
    fn a_restricted_change_moves_only_what_the_model_covers(
        current in item(),
        (change, _) in change(),
        mode in any::<bool>(),
        flags in 0u8..16,
        dos in 0u8..16,
    ) {
        let model = AttributeModel { mode, flags: flags_of(flags), dos: dos_of(dos) };
        let target = change.restricted_to(&model).target(&current);
        if !mode {
            prop_assert_eq!(target.mode, current.mode);
        }
        prop_assert_eq!(target.flags.without(model.flags), current.flags.without(model.flags));
        prop_assert_eq!(target.dos.without(model.dos), current.dos.without(model.dos));
        if current.kind != EntryKind::Symlink {
            prop_assert!(current.refusal_before_writing(&target, &model).is_none());
        }
    }
}
