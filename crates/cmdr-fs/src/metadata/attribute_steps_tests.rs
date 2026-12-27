use std::io;

use super::{AttributeSyscalls, Step, land, plan};
use crate::metadata::{AttributeState, DosAttributes, UserFlags};
use crate::volume::EntryKind;

/// An item in memory that refuses the calls it's told to, and enforces `uchg`'s and
/// `uappnd`'s own rule: a chmod on an item wearing either is `EPERM`.
struct FakeItem {
    state: AttributeState,
    calls: Vec<Step>,
    /// Refuse the call with this index (0-based, over every call, put-backs included).
    refuse_call: Vec<usize>,
    /// Drop these mode bits from every chmod, as the kernel drops setgid.
    drops: u32,
}

impl FakeItem {
    fn new(state: AttributeState) -> Self {
        Self {
            state,
            calls: Vec::new(),
            refuse_call: Vec::new(),
            drops: 0,
        }
    }

    fn refusing(mut self, calls: &[usize]) -> Self {
        self.refuse_call = calls.to_vec();
        self
    }

    fn call(&mut self, step: Step) -> io::Result<()> {
        let index = self.calls.len();
        self.calls.push(step);
        if self.refuse_call.contains(&index) {
            return Err(io::Error::from(io::ErrorKind::PermissionDenied));
        }
        Ok(())
    }
}

impl AttributeSyscalls for FakeItem {
    fn set_flags(&mut self, flags: UserFlags) -> io::Result<()> {
        self.call(Step::Flags(flags))?;
        self.state.flags = flags;
        Ok(())
    }

    fn set_mode(&mut self, mode: u32) -> io::Result<()> {
        self.call(Step::Mode(mode))?;
        if !self.state.flags.intersection(UserFlags::RENAME_BLOCKERS).is_empty() {
            return Err(io::Error::from(io::ErrorKind::PermissionDenied));
        }
        self.state.mode = Some(mode & !self.drops);
        Ok(())
    }

    fn set_dos(&mut self, dos: DosAttributes) -> io::Result<()> {
        self.call(Step::Dos(dos))?;
        self.state.dos = dos;
        Ok(())
    }

    fn reread(&mut self) -> io::Result<AttributeState> {
        Ok(self.state)
    }
}

fn file(mode: u32, flags: UserFlags) -> AttributeState {
    AttributeState {
        mode: Some(mode),
        flags,
        dos: DosAttributes::NONE,
        kind: EntryKind::File,
        has_acl: false,
        system_locked: false,
        identity: None,
        owner: None,
    }
}

#[test]
fn a_locked_file_is_unlocked_chmodded_and_relocked() {
    let current = file(0o644, UserFlags::LOCKED | UserFlags::HIDDEN);
    let target = file(0o600, UserFlags::LOCKED | UserFlags::HIDDEN);
    assert_eq!(
        plan(&current, &target),
        vec![
            Step::Flags(UserFlags::HIDDEN),
            Step::Mode(0o600),
            Step::Flags(UserFlags::LOCKED | UserFlags::HIDDEN),
        ]
    );
    let mut item = FakeItem::new(current);
    assert_eq!(land(&mut item, &current, &target).expect("lands"), target);
}

#[test]
fn clearing_locked_goes_first_and_setting_it_goes_last() {
    let unlock = plan(&file(0o644, UserFlags::LOCKED), &file(0o600, UserFlags::NONE));
    assert_eq!(unlock, vec![Step::Flags(UserFlags::NONE), Step::Mode(0o600)]);
    let lock = plan(&file(0o644, UserFlags::NONE), &file(0o600, UserFlags::LOCKED));
    assert_eq!(lock, vec![Step::Mode(0o600), Step::Flags(UserFlags::LOCKED)]);
    let append_only = plan(
        &file(0o644, UserFlags::APPEND_ONLY),
        &file(0o600, UserFlags::APPEND_ONLY),
    );
    assert_eq!(
        append_only,
        vec![
            Step::Flags(UserFlags::NONE),
            Step::Mode(0o600),
            Step::Flags(UserFlags::APPEND_ONLY)
        ],
        "append-only refuses a chmod like Locked does"
    );
}

#[test]
fn a_flags_only_change_is_one_flags_write() {
    let current = file(0o644, UserFlags::LOCKED);
    let target = file(0o644, UserFlags::HIDDEN);
    assert_eq!(plan(&current, &target), vec![Step::Flags(UserFlags::HIDDEN)]);
    assert!(plan(&current, &current).is_empty());
}

#[test]
fn a_refused_chmod_leaves_a_locked_file_still_locked() {
    let current = file(0o644, UserFlags::LOCKED);
    let target = file(0o600, UserFlags::LOCKED);
    // Calls: 0 unlock, 1 chmod (refused), 2 relock.
    let mut item = FakeItem::new(current).refusing(&[1]);
    let refusal = land(&mut item, &current, &target).expect_err("the chmod is refused");
    assert_eq!(refusal.cause.kind(), io::ErrorKind::PermissionDenied);
    assert!(refusal.resulted.is_none(), "put back exactly as it was");
    assert_eq!(item.state, current);
    assert_eq!(item.calls.last(), Some(&Step::Flags(UserFlags::LOCKED)), "relocked");
}

#[test]
fn a_refused_relock_reports_what_the_item_was_left_in() {
    let current = file(0o644, UserFlags::LOCKED);
    let target = file(0o600, UserFlags::LOCKED);
    // Calls: 0 unlock, 1 chmod (refused), 2 relock (refused).
    let mut item = FakeItem::new(current).refusing(&[1, 2]);
    let refusal = land(&mut item, &current, &target).expect_err("refused");
    let resulted = refusal.resulted.expect("left changed: unlocked");
    assert_eq!(resulted, file(0o644, UserFlags::NONE));
    assert_eq!(resulted, item.state, "what's reported is what the item reads");
}

#[test]
fn a_refused_final_lock_puts_the_mode_back_too() {
    let current = file(0o644, UserFlags::NONE);
    let target = file(0o600, UserFlags::LOCKED);
    // Calls: 0 chmod, 1 lock (refused), 2 chmod back.
    let mut item = FakeItem::new(current).refusing(&[1]);
    let refusal = land(&mut item, &current, &target).expect_err("refused");
    assert!(refusal.resulted.is_none());
    assert_eq!(item.state, current);
    assert_eq!(item.calls.last(), Some(&Step::Mode(0o644)));
}

/// Regression (found by the proptest below): the relock's put-back is refused, but the
/// unlock's own put-back, which runs after it, puts the same flags back. The item is exactly
/// as it was, so the refusal says so; a `resulted` here journaled a row whose before and
/// after are equal, which "an unchanged item journals nothing" forbids.
#[test]
fn a_refused_put_back_that_a_later_one_repairs_reports_untouched() {
    let current = file(0, UserFlags::HIDDEN | UserFlags::LOCKED);
    let target = AttributeState {
        dos: DosAttributes::READ_ONLY,
        ..file(0o001, UserFlags::NONE)
    };
    // Calls: 0 unlock, 1 chmod, 2 flags off, 3 DOS (refused), 4 flags back (refused),
    // 5 chmod back, 6 the unlock's put-back: HIDDEN | LOCKED again.
    let mut item = FakeItem::new(current).refusing(&[3, 4]);
    let refusal = land(&mut item, &current, &target).expect_err("refused");
    assert_eq!(item.state, current);
    assert!(refusal.resulted.is_none(), "exactly as it was: {:?}", refusal.resulted);
}

#[test]
fn a_refused_first_step_changes_nothing() {
    let current = file(0o644, UserFlags::NONE);
    let target = file(0o600, UserFlags::NONE);
    let mut item = FakeItem::new(current).refusing(&[0]);
    let refusal = land(&mut item, &current, &target).expect_err("refused");
    assert!(refusal.resulted.is_none());
    assert_eq!(item.calls.len(), 1, "nothing landed, nothing to put back");
}

#[test]
fn the_result_is_what_the_item_reads_not_what_was_asked() {
    let current = file(0o644, UserFlags::NONE);
    let target = file(0o2755, UserFlags::NONE);
    let mut item = FakeItem::new(current);
    item.drops = 0o2000;
    let resulted = land(&mut item, &current, &target).expect("lands");
    assert_eq!(
        resulted.mode,
        Some(0o755),
        "the kernel dropped setgid; the result says so"
    );
}

#[test]
fn an_item_without_a_mode_never_takes_one() {
    let mut current = file(0, UserFlags::NONE);
    current.mode = None;
    let target = file(0o600, UserFlags::NONE);
    assert!(plan(&current, &target).is_empty());
}

#[test]
fn dos_attributes_are_one_write() {
    let current = AttributeState {
        dos: DosAttributes::ARCHIVE,
        mode: None,
        ..file(0, UserFlags::NONE)
    };
    let target = AttributeState {
        dos: DosAttributes::HIDDEN | DosAttributes::READ_ONLY,
        ..current
    };
    assert_eq!(
        plan(&current, &target),
        vec![Step::Dos(DosAttributes::HIDDEN | DosAttributes::READ_ONLY)]
    );
}

mod properties {
    use proptest::prelude::*;

    use super::{FakeItem, land};
    use crate::metadata::{AttributeState, DosAttributes, UserFlags};
    use crate::volume::EntryKind;

    const FLAGS: [UserFlags; 4] = [
        UserFlags::HIDDEN,
        UserFlags::LOCKED,
        UserFlags::APPEND_ONLY,
        UserFlags::NO_DUMP,
    ];

    fn flags_of(bits: u8) -> UserFlags {
        FLAGS
            .iter()
            .enumerate()
            .filter(|(at, _)| bits & (1 << at) != 0)
            .fold(UserFlags::NONE, |set, (_, flag)| set | *flag)
    }

    fn dos_of(bits: u8) -> DosAttributes {
        [
            DosAttributes::READ_ONLY,
            DosAttributes::HIDDEN,
            DosAttributes::SYSTEM,
            DosAttributes::ARCHIVE,
        ]
        .iter()
        .enumerate()
        .filter(|(at, _)| bits & (1 << at) != 0)
        .fold(DosAttributes::NONE, |set, (_, attribute)| set | *attribute)
    }

    fn state(mode: Option<u32>, flags: u8, dos: u8) -> AttributeState {
        AttributeState {
            mode,
            flags: flags_of(flags),
            dos: dos_of(dos),
            kind: EntryKind::File,
            has_acl: false,
            system_locked: false,
            identity: None,
            owner: None,
        }
    }

    prop_compose! {
        /// A start and a target with the same mode presence, as `AttributeChange::target`
        /// always gives (a write never adds or removes a mode).
        fn pair()(
            has_mode in any::<bool>(),
            from in (0u32..=0o7777, 0u8..16, 0u8..16),
            to in (0u32..=0o7777, 0u8..16, 0u8..16),
        ) -> (AttributeState, AttributeState) {
            let mode = |mode: u32| has_mode.then_some(mode);
            (state(mode(from.0), from.1, from.2), state(mode(to.0), to.1, to.2))
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(4096))]

        /// Whatever calls the item refuses (a step, a put-back, several), `land` reports the
        /// truth: `Ok` holds what the item reads, a refusal with no `resulted` left it exactly
        /// as it started, and one with `resulted` names what it reads. And when nothing is
        /// refused, the item lands its target exactly.
        #[test]
        fn any_refusal_leaves_the_start_or_reports_what_the_item_holds(
            (current, target) in pair(),
            refused in proptest::collection::vec(0usize..8, 0..4),
        ) {
            let mut item = FakeItem::new(current).refusing(&refused);
            match land(&mut item, &current, &target) {
                Ok(resulted) => {
                    prop_assert_eq!(resulted, item.state);
                    prop_assert_eq!(resulted, target, "every step landed, so the target did");
                }
                Err(refusal) => match refusal.resulted {
                    None => prop_assert_eq!(item.state, current, "reported untouched"),
                    Some(resulted) => {
                        prop_assert_eq!(resulted, item.state, "reported what the item holds");
                        prop_assert_ne!(resulted, current, "a changed item, or `None`");
                    }
                },
            }
        }

        /// A kernel that drops mode bits from every chmod: the answer is still the item's
        /// own state, never the target the steps asked for.
        #[test]
        fn the_answer_is_what_the_item_reads(
            (current, target) in pair(),
            drops in 0u32..=0o7777,
            refused in proptest::collection::vec(0usize..8, 0..3),
        ) {
            let mut item = FakeItem::new(current).refusing(&refused);
            item.drops = drops;
            match land(&mut item, &current, &target) {
                Ok(resulted) => prop_assert_eq!(resulted, item.state),
                Err(refusal) => {
                    if let Some(resulted) = refusal.resulted {
                        prop_assert_eq!(resulted, item.state);
                    }
                }
            }
        }
    }
}
