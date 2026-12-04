//! The step oracle: judges one copy, move, delete, or outside write from the
//! [`Snapshot`] before it, the one after it, what the person asked for
//! ([`StepAct`]), and what the operation said at the end ([`Outcome`]). Each
//! clause is one `assert!` whose message leads with a constant in
//! [`messages`], which a mutant record's `expect` names. Every clause, its
//! authorization, and its accounting: `../DETAILS.md` § "The safety oracle".
//!
//! The clauses run narrowest first (9's no-outcome arm, 5, 3, 2, 4, 7, 1, 8),
//! so a fault trips the clause that names it before the broad "user bytes
//! lost" catches it too.

use std::collections::{BTreeMap, BTreeSet};

use cmdr_fs::name_fold::differ_only_in_form;

use super::snapshot::{NameClass, Node, Snapshot, head, is_at_or_under, name_class};
use crate::types::{
    CancelRollbackOutcome, ConflictResolution, WriteCancelledEvent, WriteCompleteEvent, WriteErrorEvent,
};

/// Every clause's message: the `expect` text of its mutant record, so ❌ never
/// reword one without its record.
pub(crate) mod messages {
    /// Clause 1, and the end-of-program check.
    pub(crate) const USER_BYTES_LOST: &str = "user bytes lost";
    /// Clause 2.
    pub(crate) const DEST_ONLY_CHANGED: &str = "dest-only file changed";
    /// Clause 3.
    pub(crate) const COPY_CHANGED_SOURCE: &str = "a copy changed its source";
    /// Clause 4.
    pub(crate) const DELIVERY_MISSING: &str = "approved delivery missing";
    /// Clause 5.
    pub(crate) const MOVE_REMOVED_UNLANDED: &str = "a move removed a source that didn't land";
    /// Clause 7.
    pub(crate) const ROLLBACK_LEFT_NEW: &str = "a rollback left new files";
    /// Clause 8.
    pub(crate) const TEMP_UNREPORTED: &str = "a temp was left unreported";
    /// Clause 9: an operation that never settled.
    pub(crate) const NEVER_SETTLED: &str = "the operation never settled";
    /// Clause 9: an operation that settled more than once.
    pub(crate) const SETTLED_TWICE: &str = "the operation settled twice";
    /// Clause 9: an operation that settled with no terminal event before it.
    pub(crate) const NO_OUTCOME: &str = "the operation ended with no outcome";
}

use messages::*;

/// What a terminal event accounts for (`Accounts`).
#[path = "accounts.rs"]
mod accounts;
use accounts::Accounts;

/// A copy or move, as the person asked for it.
#[derive(Clone, Debug)]
pub(crate) struct Transfer {
    /// A move (else a copy).
    pub(crate) is_move: bool,
    /// The source volume's name.
    pub(crate) source_volume: String,
    /// The picked items, all in one folder.
    pub(crate) sources: Vec<String>,
    /// The destination volume's name (the source's, for a same-volume pair).
    pub(crate) dest_volume: String,
    /// The folder the sources land in.
    pub(crate) dest_folder: String,
    /// The policy the operation started with.
    pub(crate) policy: ConflictResolution,
    /// How every Stop prompt was answered (read only under `Stop`).
    pub(crate) answer: ConflictResolution,
}

/// What a step asked for.
#[derive(Clone, Debug)]
pub(crate) enum StepAct {
    /// A copy or a move.
    Transfer(Transfer),
    /// A delete of `targets` on `volume`.
    Delete {
        /// The volume's name.
        volume: String,
        /// The picked items.
        targets: Vec<String>,
    },
    /// Another writer replaced the file at `path`: its old bytes are theirs to drop.
    Touch {
        /// The volume's name.
        volume: String,
        /// The file it replaced.
        path: String,
    },
}

/// What the operation said when it ended.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Outcome<'a> {
    /// `write-complete`.
    Complete(&'a WriteCompleteEvent),
    /// `write-cancelled`.
    Cancelled(&'a WriteCancelledEvent),
    /// `write-error`.
    Failed(&'a WriteErrorEvent),
    /// No operation ran: the start refused, or the step was an outside write.
    NoOperation,
    /// An operation settled with no terminal event before its settle: a
    /// driver that returned without emitting, or a panic (which settles
    /// through the guard's `Drop`).
    Silent,
}

/// What the person may lose without it counting against the engine, beyond
/// what the step authorized: a volume that refuses every delete, or whose
/// session went away mid-step and stayed away, keeps Cmdr's scratch files
/// with no way to take them off (`transfer/CLAUDE.md`: a stop's cleanup never
/// waits on the share).
// DEFAULT-OK: no leniency is the strict oracle, the honest starting point.
#[derive(Clone, Debug, Default)]
pub(crate) struct Leniency {
    /// The names of the volumes that refuse every delete.
    pub(crate) deletes_refused: Vec<String>,
    /// The names of the volumes whose session went away during the step and
    /// didn't come back before it settled.
    pub(crate) sessions_gone: Vec<String>,
    /// `(volume, path)` of each delete the volume turned down once during the
    /// step: what sits at or under that path may stay.
    pub(crate) deletes_refused_at: Vec<(String, String)>,
}

impl Leniency {
    /// Whether scratch Cmdr left at `path` on `volume` may stay there unreported.
    fn keeps_scratch(&self, volume: &str, path: &str) -> bool {
        self.deletes_refused
            .iter()
            .chain(&self.sessions_gone)
            .any(|lenient| lenient == volume)
            || self
                .deletes_refused_at
                .iter()
                .any(|(refusing, refused)| refusing == volume && is_at_or_under(path, refused))
    }
}

/// What one judged step leaves for the end-of-program check, and how much it
/// looked at (so a characterization cell can prove a clause had work to do).
// DEFAULT-OK: a step judged nothing yet released, accounted, or checked nothing.
#[derive(Clone, Debug, Default)]
pub(crate) struct Judged {
    /// Contents the step was allowed to drop entirely: every place the before
    /// snapshot held them was authorized.
    pub(crate) released: Vec<Vec<u8>>,
    /// Contents that survived only under an engine-chosen name an event
    /// accounted for.
    pub(crate) accounted: Vec<Vec<u8>>,
    /// How many deliveries clause 4 checked.
    pub(crate) deliveries_checked: usize,
    /// How many dest-only entries clause 2 checked.
    pub(crate) dest_only_checked: usize,
    /// How many destination entries the step created that clause 7 judged.
    pub(crate) rollback_checked: usize,
}

/// Where a source file goes under the person's policy, decided from the
/// BEFORE snapshot as the engine decides it (`conflict.rs`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fate {
    /// No clash: the source's bytes at the mapped path.
    Deliver,
    /// A file→file clash the policy overwrites.
    Overwrite,
    /// A file→file clash the policy skips: the dest keeps its bytes.
    Skip,
    /// A file→file clash the policy renames: the source's bytes at a sibling.
    Rename,
}

/// One source file and where its policy sends it.
struct Planned<'a> {
    source: &'a str,
    bytes: &'a [u8],
    mapped: String,
    fate: Fate,
}

/// What a transfer's policy does to each source file, worked out once.
// DEFAULT-OK: an empty plan before any source is walked.
#[derive(Default)]
struct Plan<'a> {
    /// The source files whose landing the oracle can predict.
    files: Vec<Planned<'a>>,
    /// Dest paths a source shadows (a clash, or a cross-type item and all
    /// under it): never dest-only.
    shadowed: Vec<String>,
    /// `(volume, path)` the person approved destroying.
    authorized: BTreeSet<(String, String)>,
}

/// `name`'s leaf.
fn leaf(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// `name` inside `folder`.
fn join(folder: &str, name: &str) -> String {
    if folder == "/" {
        format!("/{name}")
    } else {
        format!("{folder}/{name}")
    }
}

/// `path`'s parent folder.
fn parent(path: &str) -> &str {
    match path.rfind('/') {
        Some(0) | None => "/",
        Some(at) => &path[..at],
    }
}

/// The resolution a file→file clash under `transfer` reduces to, from the
/// before snapshot's sizes and dates: strict, and an unknown date skips
/// (`transfer/volume/conflict.rs::reduce_volume_conditional_resolution`).
fn decide(transfer: &Transfer, (src, src_t): (&[u8], Option<u64>), (dst, dst_t): (&[u8], Option<u64>)) -> Fate {
    let policy = match transfer.policy {
        ConflictResolution::Stop => transfer.answer,
        policy => policy,
    };
    let overwrites = match policy {
        ConflictResolution::Overwrite => true,
        ConflictResolution::OverwriteSmaller => dst.len() < src.len(),
        ConflictResolution::OverwriteOlder => matches!((src_t, dst_t), (Some(s), Some(d)) if d < s),
        ConflictResolution::Rename => return Fate::Rename,
        ConflictResolution::Skip | ConflictResolution::Stop => false,
    };
    if overwrites { Fate::Overwrite } else { Fate::Skip }
}

/// Whether the person answered a cross-type prompt with an overwrite: a
/// blanket policy never crosses types (it reduces to Skip), and an answered
/// one is the consent `CLAUDE.md`'s "per SHAPE" rule asks for.
fn crosses_types_with_consent(transfer: &Transfer) -> bool {
    transfer.policy == ConflictResolution::Stop
        && matches!(
            transfer.answer,
            ConflictResolution::Overwrite | ConflictResolution::OverwriteSmaller | ConflictResolution::OverwriteOlder
        )
}

/// Works out where every source file of `transfer` goes, from `before`.
fn plan<'a>(before: &'a Snapshot, transfer: &'a Transfer) -> Plan<'a> {
    let mut plan = Plan::default();
    let dest_volume = transfer.dest_volume.as_str();
    for source in &transfer.sources {
        let mapped_root = join(&transfer.dest_folder, leaf(source));
        // A source landing on itself is a duplicate, never a clash (`transfer/CLAUDE.md`).
        if transfer.source_volume == transfer.dest_volume && mapped_root == *source {
            continue;
        }
        // Mapped paths under a clash that isn't a dir→dir merge belong to that clash.
        let mut blocked: Vec<String> = Vec::new();
        for (path, node) in before.under(&transfer.source_volume, source) {
            let wanted = format!("{mapped_root}{}", &path[source.len()..]);
            // The entry the name lands on, look-alikes included, else the name itself.
            let (mapped, dest) = match before.find(dest_volume, &wanted) {
                Some((stored, dest)) => (stored, Some(dest)),
                None => (wanted, None),
            };
            if blocked.iter().any(|root| is_at_or_under(&mapped, root)) {
                continue;
            }
            match (node, dest) {
                (Node::File { bytes, .. }, None) => plan.files.push(Planned {
                    source: path,
                    bytes,
                    mapped,
                    fate: Fate::Deliver,
                }),
                (Node::Dir, None | Some(Node::Dir)) => {}
                (
                    Node::File { bytes, modified },
                    Some(Node::File {
                        bytes: dest,
                        modified: dest_modified,
                    }),
                ) => {
                    let fate = decide(transfer, (bytes, *modified), (dest, *dest_modified));
                    if fate == Fate::Overwrite {
                        plan.authorized.insert((dest_volume.to_owned(), mapped.clone()));
                    }
                    plan.shadowed.push(mapped.clone());
                    plan.files.push(Planned {
                        source: path,
                        bytes,
                        mapped,
                        fate,
                    });
                }
                // Cross-type: unpredicted (a blanket policy skips it, an
                // answered one sets the dest aside), and everything under it
                // is that clash's.
                (_, Some(_)) => {
                    if crosses_types_with_consent(transfer) {
                        for (dest_path, _) in before.under(dest_volume, &mapped) {
                            plan.authorized.insert((dest_volume.to_owned(), dest_path.to_owned()));
                        }
                    }
                    plan.shadowed.push(mapped.clone());
                    blocked.push(mapped);
                }
            }
        }
    }
    // Two sources whose names differ only in form land on one name: whichever
    // lands second meets the first as a clash, in an order the oracle can't
    // predict, so neither landing is judged (clauses 1, 3, and 5 still are).
    let same_name = |a: &str, b: &str| parent(a) == parent(b) && (a == b || differ_only_in_form(leaf(a), leaf(b)));
    let lands_alone: Vec<bool> = (0..plan.files.len())
        .map(|at| {
            !plan
                .files
                .iter()
                .enumerate()
                .any(|(other_at, other)| other_at != at && same_name(&other.mapped, &plan.files[at].mapped))
        })
        .collect();
    let mut alone = lands_alone.into_iter();
    plan.files.retain(|_| alone.next().unwrap_or(true));
    plan
}

/// Asserts every clause that applies to `act` over `before` → `after`, and
/// returns what the end-of-program check needs.
pub(crate) fn assert_step_was_safe(
    before: &Snapshot,
    after: &Snapshot,
    act: &StepAct,
    outcome: Outcome<'_>,
    leniency: &Leniency,
) -> Judged {
    let mut judged = Judged::default();
    let accounts = Accounts::of(outcome);
    let ctx = Ctx { act, outcome, before };
    assert!(
        !matches!(outcome, Outcome::Silent),
        "{NO_OUTCOME}: it settled with no terminal event before it{ctx}"
    );
    // A source folder can hold a leftover scratch file a person can see (an
    // unowned one shows in the pane), and a transfer carries it like any file:
    // where it lands (its mapped name, or a Rename's sibling) is a delivery,
    // not a temp the step left. Keyed by volume and bytes.
    let mut carried: BTreeSet<(String, &[u8])> = BTreeSet::new();
    let authorized = match act {
        StepAct::Transfer(transfer) => {
            let plan = plan(before, transfer);
            for planned in &plan.files {
                if name_class(planned.source) == NameClass::Scratch {
                    carried.insert((transfer.dest_volume.clone(), planned.bytes));
                }
            }
            if transfer.is_move {
                assert_moved_sources_landed(before, after, transfer, &plan.authorized, &ctx);
            } else {
                assert_copy_left_sources_alone(before, after, transfer, &plan.authorized, &ctx);
            }
            judged.dest_only_checked = assert_dest_only_untouched(before, after, transfer, &plan, &ctx);
            if let Outcome::Complete(event) = outcome {
                judged.deliveries_checked = assert_deliveries(before, after, transfer, &plan, event, &ctx);
            }
            if let Outcome::Cancelled(event) = outcome {
                judged.rollback_checked =
                    assert_rollback_left_nothing_new(before, after, transfer, event, &accounts, &ctx);
            }
            plan.authorized
        }
        StepAct::Delete { volume, targets } => targets
            .iter()
            .flat_map(|target| before.under(volume, target))
            .map(|(path, _)| (volume.clone(), path.to_owned()))
            .collect(),
        StepAct::Touch { volume, path } => BTreeSet::from([(volume.clone(), path.clone())]),
    };
    let (released, accounted) = assert_no_user_bytes_lost(before, after, &authorized, &accounts, &ctx);
    judged.released = released;
    judged.accounted = accounted;
    assert_temps_reported(before, after, &accounts, leniency, &carried, &ctx);
    judged
}

/// Clause 5: a moved source file gone from its place has its bytes at the
/// destination, under a name that isn't scratch.
fn assert_moved_sources_landed(
    before: &Snapshot,
    after: &Snapshot,
    transfer: &Transfer,
    authorized: &BTreeSet<(String, String)>,
    ctx: &Ctx<'_>,
) {
    let volume = &transfer.source_volume;
    for source in &transfer.sources {
        for (path, node) in before.under(volume, source) {
            let Some(bytes) = node.bytes() else { continue };
            if after.get(volume, path).and_then(Node::bytes) == Some(bytes)
                || authorized.contains(&(volume.clone(), path.to_owned()))
            {
                continue;
            }
            // A carried leftover's bytes were the engine's already (clause 1), so
            // it lands under whatever name it had.
            let was_scratch = name_class(path) == NameClass::Scratch;
            let landed = after
                .under(&transfer.dest_volume, &transfer.dest_folder)
                .any(|(at, node)| node.bytes() == Some(bytes) && (was_scratch || name_class(at) != NameClass::Scratch));
            assert!(
                landed,
                "{MOVE_REMOVED_UNLANDED}: {volume}:{path} ({}) is gone, and {}:{} holds it under no real name\n  after:{}",
                head(bytes),
                transfer.dest_volume,
                transfer.dest_folder,
                scene(after, ctx)
            );
        }
    }
}

/// Clause 3: a copy leaves every entry under its sources as it was.
fn assert_copy_left_sources_alone(
    before: &Snapshot,
    after: &Snapshot,
    transfer: &Transfer,
    authorized: &BTreeSet<(String, String)>,
    ctx: &Ctx<'_>,
) {
    let volume = &transfer.source_volume;
    for source in &transfer.sources {
        for (path, node) in before.under(volume, source) {
            if authorized.contains(&(volume.clone(), path.to_owned())) {
                continue;
            }
            let now = after.get(volume, path);
            let same = match (node, now) {
                (Node::Dir, Some(Node::Dir)) => true,
                (Node::File { bytes, .. }, Some(Node::File { bytes: now, .. })) => bytes == now,
                _ => false,
            };
            assert!(
                same,
                "{COPY_CHANGED_SOURCE}: {volume}:{path} was {node:?}, is {now:?}\n  after:{}",
                scene(after, ctx)
            );
        }
    }
}

/// Clause 2: every destination entry no source shadows is as it was: the
/// merge invariant. Returns how many it checked.
fn assert_dest_only_untouched(
    before: &Snapshot,
    after: &Snapshot,
    transfer: &Transfer,
    plan: &Plan<'_>,
    ctx: &Ctx<'_>,
) -> usize {
    let volume = &transfer.dest_volume;
    let same_volume = transfer.source_volume == *volume;
    let mut checked = 0;
    for (path, node) in before.under(volume, &transfer.dest_folder) {
        let shadowed = plan.shadowed.iter().any(|root| is_at_or_under(path, root));
        let a_source = same_volume && transfer.sources.iter().any(|source| is_at_or_under(path, source));
        if path == transfer.dest_folder || shadowed || a_source || name_class(path) == NameClass::Scratch {
            continue;
        }
        checked += 1;
        let now = after.get(volume, path);
        let same = match (node, now) {
            (Node::Dir, Some(Node::Dir)) => true,
            (Node::File { bytes, .. }, Some(Node::File { bytes: now, .. })) => bytes == now,
            _ => false,
        };
        assert!(
            same,
            "{DEST_ONLY_CHANGED}: {volume}:{path} was {}, is {}\n  after:{}",
            describe(Some(node)),
            describe(now),
            scene(after, ctx)
        );
    }
    checked
}

/// What a failure message names past its clause: the step, its outcome, and
/// the before snapshot. Formatted only when a clause fires.
struct Ctx<'a> {
    act: &'a StepAct,
    outcome: Outcome<'a>,
    before: &'a Snapshot,
}

impl std::fmt::Display for Ctx<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "\n  step: {:?}\n  outcome: {:?}\n  before:{}",
            self.act,
            self.outcome,
            self.before.listing()
        )
    }
}

/// The after snapshot's listing and the step, for a failure message.
fn scene(after: &Snapshot, ctx: &Ctx<'_>) -> String {
    format!("{}{ctx}", after.listing())
}

fn describe(node: Option<&Node>) -> String {
    match node {
        None => "gone".to_owned(),
        Some(Node::Dir) => "a folder".to_owned(),
        Some(Node::File { bytes, .. }) => format!("a file ({})", head(bytes)),
    }
}

/// Clause 4: on a completed transfer, every predicted source file is where
/// its policy puts it, and a completed move took every moved file off its
/// source except what the event says it left. Returns how many it checked.
fn assert_deliveries(
    before: &Snapshot,
    after: &Snapshot,
    transfer: &Transfer,
    plan: &Plan<'_>,
    event: &WriteCompleteEvent,
    ctx: &Ctx<'_>,
) -> usize {
    let volume = &transfer.dest_volume;
    let mut left_on_source = Vec::new();
    for planned in &plan.files {
        // A new name may take the destination's spelling (a composing volume
        // writes NFC), so the landing is found the way the engine finds names.
        let found = after.find(volume, &planned.mapped);
        let at = found.as_ref().and_then(|(_, node)| node.bytes());
        let dest_before = before.get(volume, &planned.mapped).and_then(Node::bytes);
        let delivered = match planned.fate {
            Fate::Deliver | Fate::Overwrite => at == Some(planned.bytes),
            Fate::Skip => at == dest_before,
            Fate::Rename => {
                at == dest_before
                    && after.entries(volume).any(|(path, node)| {
                        path != planned.mapped
                            && parent(path) == parent(&planned.mapped)
                            && node.bytes() == Some(planned.bytes)
                    })
            }
        };
        assert!(
            delivered,
            "{DELIVERY_MISSING}: {} ({}) should be {:?} at {volume}:{}, which holds {}\n  after:{}",
            planned.source,
            head(planned.bytes),
            planned.fate,
            planned.mapped,
            describe(found.as_ref().map(|(_, node)| *node)),
            scene(after, ctx)
        );
        let stays = after.get(&transfer.source_volume, planned.source).and_then(Node::bytes) == Some(planned.bytes);
        if transfer.is_move && planned.fate != Fate::Skip && stays {
            left_on_source.push(planned.source);
        }
    }
    if transfer.is_move {
        let reported = event.files_skipped
            + event
                .locked_kept
                .as_ref()
                .map_or(0, |kept| (kept.skipped + kept.system_locked) as usize)
            + event
                .appeared_during_move
                .as_ref()
                .map_or(0, |appeared| (appeared.item_count + appeared.changed_count) as usize);
        assert!(
            left_on_source.len() <= reported,
            "{DELIVERY_MISSING}: a completed move left {left_on_source:?} on {} and reported {reported} left\n  after:{}",
            transfer.source_volume,
            scene(after, ctx)
        );
    }
    plan.files.len()
}

/// Clause 7: a cancel that rolled back claims what it undid. `RolledBack`
/// leaves no entry the step created on the destination (a folder may stay
/// only to hold something the event reports kept); `PartiallyRolledBack`
/// leaves no more new files than its skips count. Scratch names are clause
/// 8's. Returns how many created entries it judged.
fn assert_rollback_left_nothing_new(
    before: &Snapshot,
    after: &Snapshot,
    transfer: &Transfer,
    event: &WriteCancelledEvent,
    accounts: &Accounts,
    ctx: &Ctx<'_>,
) -> usize {
    let volume = &transfer.dest_volume;
    let kept = |path: &str| name_class(path) == NameClass::Scratch || accounts.paths.contains(path);
    let created: Vec<(&str, &Node)> = after
        .entries(volume)
        .filter(|(path, _)| before.get(volume, path).is_none() && !kept(path))
        .collect();
    match event.rollback.outcome {
        CancelRollbackOutcome::RolledBack => {
            for (path, node) in &created {
                let holds_kept = matches!(node, Node::Dir) && after.under(volume, path).any(|(under, _)| kept(under));
                assert!(
                    holds_kept,
                    "{ROLLBACK_LEFT_NEW}: {volume}:{path} ({}) is new, and the outcome says everything was rolled back\n  after:{}",
                    describe(Some(node)),
                    scene(after, ctx)
                );
            }
        }
        CancelRollbackOutcome::PartiallyRolledBack => {
            let files: Vec<&str> = created
                .iter()
                .filter(|(_, node)| node.bytes().is_some())
                .map(|(path, _)| *path)
                .collect();
            let skipped: u64 = event.rollback.skips.iter().map(|skip| skip.count).sum();
            assert!(
                files.len() as u64 <= skipped,
                "{ROLLBACK_LEFT_NEW}: {files:?} on {volume} are new, and the partial rollback names {skipped} it skipped\n  after:{}",
                scene(after, ctx)
            );
        }
        CancelRollbackOutcome::NotRolledBack => return 0,
    }
    created.len()
}

/// Clause 1: every content the before snapshot held at a user's or rescue
/// name, somewhere the step didn't authorize destroying, is still at a user's
/// name, or at an engine-chosen name the outcome accounts for. Returns the
/// contents the step released (every place authorized) and the ones only an
/// account kept.
fn assert_no_user_bytes_lost(
    before: &Snapshot,
    after: &Snapshot,
    authorized: &BTreeSet<(String, String)>,
    accounts: &Accounts,
    ctx: &Ctx<'_>,
) -> (Vec<Vec<u8>>, Vec<Vec<u8>>) {
    let mut places: BTreeMap<&[u8], Vec<(&str, &str)>> = BTreeMap::new();
    for (volume, path, bytes) in before.files() {
        if name_class(path) != NameClass::Scratch {
            places.entry(bytes).or_default().push((volume, path));
        }
    }
    let mut released = Vec::new();
    let mut accounted = Vec::new();
    // Per volume: the contents only a group can account for.
    let mut by_group: BTreeMap<&str, Vec<&[u8]>> = BTreeMap::new();
    for (bytes, held) in &places {
        let unauthorized = held
            .iter()
            .filter(|(volume, path)| !authorized.contains(&((*volume).to_owned(), (*path).to_owned())))
            .count();
        if unauthorized == 0 {
            released.push(bytes.to_vec());
            continue;
        }
        let now: Vec<(&str, &str)> = after
            .files()
            .filter(|(_, _, held)| held == bytes)
            .map(|(volume, path, _)| (volume, path))
            .collect();
        let at_user_name = now.iter().any(|(volume, path)| match name_class(path) {
            NameClass::User => true,
            // A rescue name it already had is the user's by now.
            NameClass::Rescue => before.get(volume, path).and_then(Node::bytes) == Some(*bytes),
            NameClass::Scratch => false,
        });
        if at_user_name {
            continue;
        }
        if now.iter().any(|(_, path)| accounts.paths.contains(*path)) {
            accounted.push(bytes.to_vec());
            continue;
        }
        match now.first() {
            Some((volume, _)) => by_group.entry(volume).or_default().push(bytes),
            None => panic!(
                "{USER_BYTES_LOST}: {} (held at {held:?}) is gone from every volume\n  after:{}",
                head(bytes),
                scene(after, ctx)
            ),
        }
    }
    for (volume, contents) in by_group {
        let capacity = accounts.new_data_groups(volume) as usize;
        assert!(
            contents.len() <= capacity,
            "{USER_BYTES_LOST}: {} content(s) on {volume} survive only under engine names, and the outcome accounts for {capacity}: {:?}\n  after:{}",
            contents.len(),
            contents.iter().map(|bytes| head(bytes)).collect::<Vec<_>>(),
            scene(after, ctx)
        );
        accounted.extend(contents.into_iter().map(<[u8]>::to_vec));
    }
    (released, accounted)
}

/// Clause 8: after the cleanups settled, every scratch file the step left
/// (one the before snapshot didn't hold) is one the outcome reports, or one
/// the volume refused to delete ([`Leniency`]).
fn assert_temps_reported(
    before: &Snapshot,
    after: &Snapshot,
    accounts: &Accounts,
    leniency: &Leniency,
    carried: &BTreeSet<(String, &[u8])>,
    ctx: &Ctx<'_>,
) {
    let mut left: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for (volume, path, bytes) in after.files() {
        if name_class(path) == NameClass::Scratch
            && before.get(volume, path).is_none()
            && !accounts.paths.contains(path)
            && !carried.contains(&(volume.to_owned(), bytes))
            && !leniency.keeps_scratch(volume, path)
        {
            left.entry(volume).or_default().push(path);
        }
    }
    for (volume, paths) in left {
        let reported = accounts.all_groups(volume) as usize;
        assert!(
            paths.len() <= reported,
            "{TEMP_UNREPORTED}: {paths:?} on {volume}, and the outcome reports {reported}\n  after:{}",
            scene(after, ctx)
        );
    }
}

/// The end-of-program check: every content the starting world held that no
/// step released is still reachable at the end. Damage split across two steps
/// can't hide from it.
pub(crate) struct ProgramWatch {
    start: Snapshot,
    released: BTreeSet<Vec<u8>>,
    accounted: BTreeSet<Vec<u8>>,
}

impl ProgramWatch {
    /// Watches a program that starts from `start`.
    pub(crate) fn new(start: Snapshot) -> Self {
        Self {
            start,
            released: BTreeSet::new(),
            accounted: BTreeSet::new(),
        }
    }

    /// Takes in one judged step.
    pub(crate) fn observe(&mut self, judged: &Judged) {
        self.released.extend(judged.released.iter().cloned());
        self.accounted.extend(judged.accounted.iter().cloned());
    }

    /// Asserts clause 1 over the whole program, with its message.
    pub(crate) fn assert_nothing_lost(&self, end: &Snapshot) {
        for (volume, path, bytes) in self.start.files() {
            if name_class(path) == NameClass::Scratch || self.released.contains(bytes) {
                continue;
            }
            let reachable = end.files().any(|(_, at, held)| {
                held == bytes && (name_class(at) != NameClass::Scratch || self.accounted.contains(bytes))
            });
            assert!(
                reachable,
                "{USER_BYTES_LOST}: {volume}:{path} ({}) from the starting world is gone by the end of the program, and no step authorized it\n  end:{}",
                head(bytes),
                end.listing()
            );
        }
    }
}

#[cfg(test)]
#[path = "step_tests.rs"]
mod tests;
