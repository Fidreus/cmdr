//! The ORDER one attribute write takes, over a small syscall seam, so the refusal cells run
//! without root: a real local refusal needs a file someone else owns or `schg`, which a
//! test can't make as a normal user, and as root nothing refuses at all.
//!
//! ❗ The rules, each a past or certain refusal:
//! - Locked (`uchg`) and append-only (`uappnd`) make `chmod` fail with `EPERM`. So a write that
//!   changes the mode of an item wearing either clears them FIRST, chmods, and only then sets
//!   the flags the target wants (relocking when it keeps them). Setting Locked goes LAST.
//! - A refused step puts back what the earlier steps changed, newest first (relock after a
//!   refused chmod). When a put-back is refused too, the error carries the state the item is
//!   left in, so the caller journals it like any change; `None` means exactly as it was.
//! - The result is a re-read, because the kernel may drop bits it was handed (setgid on a
//!   group the owner isn't in). Only when the re-read fails does the state the steps landed
//!   stand in.

use std::io;

use super::{AttributeState, DosAttributes, UserFlags};

/// One item's setters, bound to that item. Each sets its class to exactly what it's handed.
pub(crate) trait AttributeSyscalls {
    /// Sets the four user flags [`UserFlags`] names to exactly `flags`, every other
    /// `st_flags` bit kept as the item wears it.
    fn set_flags(&mut self, flags: UserFlags) -> io::Result<()>;
    /// Sets the permission bits to exactly `mode`.
    fn set_mode(&mut self, mode: u32) -> io::Result<()>;
    /// Sets the four DOS attributes to exactly `dos`, every other attribute bit kept.
    fn set_dos(&mut self, dos: DosAttributes) -> io::Result<()>;
    /// Reads the item again.
    fn reread(&mut self) -> io::Result<AttributeState>;
}

/// One setter call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step {
    Flags(UserFlags),
    Mode(u32),
    Dos(DosAttributes),
}

/// The steps that take `current` to `target`, in the order the filesystem allows. Empty when
/// nothing differs.
pub(crate) fn plan(current: &AttributeState, target: &AttributeState) -> Vec<Step> {
    let mut steps = Vec::new();
    let mut flags = current.flags;
    // An item with no mode takes none: there'd be nothing to put back.
    if let (Some(had), Some(mode)) = (current.mode, target.mode)
        && had != mode
    {
        let blocking = flags.intersection(UserFlags::RENAME_BLOCKERS);
        if !blocking.is_empty() {
            flags = flags.without(blocking);
            steps.push(Step::Flags(flags));
        }
        steps.push(Step::Mode(mode));
    }
    if flags != target.flags {
        steps.push(Step::Flags(target.flags));
    }
    if current.dos != target.dos {
        steps.push(Step::Dos(target.dos));
    }
    steps
}

/// A refused write: the cause, and the state it left when that isn't the one it started from.
#[derive(Debug)]
pub(crate) struct StepRefusal {
    pub(crate) cause: io::Error,
    pub(crate) resulted: Option<AttributeState>,
}

/// Runs [`plan`]'s steps from `current` to `target` through `sys`, putting back what landed
/// when a later step is refused. `Ok` holds the state re-read after the last step.
pub(crate) fn land(
    sys: &mut impl AttributeSyscalls,
    current: &AttributeState,
    target: &AttributeState,
) -> Result<AttributeState, StepRefusal> {
    let mut state = *current;
    let mut undo: Vec<Step> = Vec::new();
    for step in plan(current, target) {
        let before = state;
        if let Err(cause) = run(sys, step, &mut state) {
            state = before;
            // A refused put-back can be undone by a later one (a refused relock, then the
            // first step's own put-back restoring the flags), so what stands is judged by
            // what the item reads, never by whether a put-back was refused.
            let resulted = put_back(sys, &mut state, undo)
                .then(|| sys.reread().unwrap_or(state))
                .filter(|left| !left.same_attributes(current));
            return Err(StepRefusal { cause, resulted });
        }
        undo.push(inverse(step, &before));
    }
    Ok(sys.reread().unwrap_or(state))
}

fn run(sys: &mut impl AttributeSyscalls, step: Step, state: &mut AttributeState) -> io::Result<()> {
    match step {
        Step::Flags(flags) => sys.set_flags(flags).map(|()| state.flags = flags),
        Step::Mode(mode) => sys.set_mode(mode).map(|()| state.mode = Some(mode)),
        Step::Dos(dos) => sys.set_dos(dos).map(|()| state.dos = dos),
    }
}

/// The step that puts back what `step` changed on an item that read `before`.
fn inverse(step: Step, before: &AttributeState) -> Step {
    match step {
        Step::Flags(_) => Step::Flags(before.flags),
        // `plan` makes a mode step only for an item that had a mode.
        Step::Mode(mode) => Step::Mode(before.mode.unwrap_or(mode)),
        Step::Dos(_) => Step::Dos(before.dos),
    }
}

/// Runs `undo` newest first. Answers whether the item is left CHANGED: some put-back was
/// refused, and `state` tracks what stands.
fn put_back(sys: &mut impl AttributeSyscalls, state: &mut AttributeState, undo: Vec<Step>) -> bool {
    let mut left_changed = false;
    for step in undo.into_iter().rev() {
        if let Err(e) = run(sys, step, state) {
            log::debug!(target: "metadata", "couldn't put back an attribute step ({step:?}): {e}");
            left_changed = true;
        }
    }
    left_changed
}

#[cfg(test)]
#[path = "attribute_steps_tests.rs"]
mod tests;
