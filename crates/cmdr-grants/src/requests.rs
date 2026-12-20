//! The pending-request state machine: how an agent's first call becomes one question for a person, and every bound
//! that keeps a flood of minted agents from wearing that person down or filling the store.
//!
//! Pure over `(state, event, now)`: no clock, no I/O, no random. The caller reads the time, supplies a random
//! [`RequestId`], and saves `set()` before adopting a change (clone, step, save, swap; a refused step leaves the
//! state exactly as it was).
//!
//! Two identity classes (strong, weak) never share a pending slot or an auto-open budget. The record slots are one
//! pool with one guarantee: weak agents can't take the last 64 denial slots (the 64 allowed slots are shared). Every
//! cap refuses a new ask; none evicts a record.

use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::grant::{AgentRecord, Grant, GrantSet, InsertRefused, Until};
use crate::identity::{AgentId, AgentKey, AgentLabel, IdentityClass};
use crate::limits::GrantLimits;
use crate::places::Allowance;
use crate::time::UnixMillis;

/// At most this many pending requests per identity class.
pub const CLASS_PENDING_CAP: usize = 3;
/// A pending request ends this long after its agent's last connection closes.
pub const DISCONNECT_GRACE: Duration = Duration::from_secs(60);
/// A class's requests open by themselves (or notify) at most once per this long.
pub const AUTO_OPEN_GAP: Duration = Duration::from_secs(10 * 60);
/// ...and at most this many per hour.
pub const AUTO_OPEN_PER_HOUR: usize = 3;
/// After two weak "Don't allow"s within an hour, weak requests stop opening by themselves for this long.
pub const WEAK_PAUSE: Duration = Duration::from_secs(24 * 60 * 60);

const HOUR: Duration = Duration::from_secs(60 * 60);
const WEAK_DENIALS_BEFORE_PAUSE: usize = 2;

/// A request's id: 128 random bits the caller supplies. ❌ Never a counter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RequestId([u8; 16]);

impl RequestId {
    /// An id from 16 random bytes.
    pub fn from_bytes(bytes: [u8; 16]) -> RequestId {
        RequestId(bytes)
    }
}

impl fmt::Display for RequestId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
    }
}

impl FromStr for RequestId {
    type Err = ();

    fn from_str(text: &str) -> Result<Self, ()> {
        // The same shape as an agent id: 32 lowercase hex characters.
        let id: AgentId = text.parse().map_err(|_| ())?;
        let mut bytes = [0u8; 16];
        for (slot, pair) in bytes.iter_mut().zip(id.to_string().as_bytes().chunks(2)) {
            *slot = u8::from_str_radix(std::str::from_utf8(pair).map_err(|_| ())?, 16).map_err(|_| ())?;
        }
        Ok(RequestId(bytes))
    }
}

impl Serialize for RequestId {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for RequestId {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.parse()
            .map_err(|()| serde::de::Error::custom("a request id is 32 lowercase hex characters"))
    }
}

/// A question waiting for a person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingRequest {
    /// Its id.
    pub id: RequestId,
    /// The agent asking.
    pub key: AgentKey,
    /// What the dialog shows (the latest the agent presented).
    pub label: AgentLabel,
    /// When it was raised.
    pub raised: UnixMillis,
    /// Raised after a person's Remove: it never opens by itself or notifies, and waits in Settings.
    pub silent: bool,
    /// Whether it has used an auto-open slot (opening it again is free, so a notification doesn't cost the dialog).
    pub announced: bool,
    /// When it ends because its agent is gone, set while no connection with the key is open.
    pub ends_at: Option<UnixMillis>,
}

/// What raising a request came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RaiseOutcome {
    /// A new request is pending.
    Raised(RequestId),
    /// This agent already has one pending.
    AlreadyPending(RequestId),
    /// There's nothing to ask: the agent has a live grant or a "Don't allow" (its own, or a weak copy's).
    NotNeeded,
}

/// Why no request was raised. The call goes on under the un-granted rule, and the answer says
/// `grantRequestsFull` with the `scope` for the two "full" ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RaiseRefused {
    /// Policy forbids grants: no requests exist.
    GrantsOff,
    /// No connection with this key is open, so there's nobody to ask for.
    NotConnected,
    /// The class already has [`CLASS_PENDING_CAP`] pending requests (`scope: "class"`).
    ClassFull,
    /// The class's record slots are full (`scope: "records"`).
    RecordsFull,
}

/// Why a request wasn't announced (opened by itself or notified).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnnounceRefused {
    /// No such request is open.
    Unknown,
    /// It waits silently in Settings until a person opens it.
    Silent,
    /// The weak class is paused after repeated "Don't allow"s.
    Paused {
        /// When the pause ends.
        until: UnixMillis,
    },
    /// The class's budget is spent.
    Budget {
        /// When a slot frees.
        retry_at: UnixMillis,
    },
}

/// A person's answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    /// "Allow", with the person's (validated) choice.
    Allow {
        /// What they allowed.
        allowance: Allowance,
        /// For how long.
        until: Until,
    },
    /// "Don't allow".
    DontAllow,
}

/// Why an answer wasn't taken. Nothing changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnswerRefused {
    /// No such request is open (it ended, or was answered).
    NotOpen,
    /// Policy forbids grants.
    GrantsOff,
    /// 64 agents are already allowed: the dialog's Allow is disabled.
    AllowedFull,
    /// The denial records are full: "Clear the not-allowed list" first.
    DenialsFull,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct ClassBudget {
    /// When requests of this class were announced in the last hour.
    announced: Vec<UnixMillis>,
    /// "Don't allow" answers in the last hour (weak only).
    denials: Vec<UnixMillis>,
    paused_until: Option<UnixMillis>,
}

/// The whole machine: the grant set, the pending requests, who's connected, and each class's budget.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Requests {
    set: GrantSet,
    pending: Vec<PendingRequest>,
    connections: BTreeMap<AgentId, u32>,
    strong: ClassBudget,
    weak: ClassBudget,
}

impl Requests {
    /// A machine over the loaded `set`, with nothing pending.
    pub fn new(set: GrantSet) -> Requests {
        Requests {
            set,
            ..Requests::default()
        }
    }

    /// The grant set. Save this before adopting a changed machine.
    pub fn set(&self) -> &GrantSet {
        &self.set
    }

    /// The pending requests, oldest first.
    pub fn pending(&self) -> &[PendingRequest] {
        &self.pending
    }

    fn budget(&self, class: IdentityClass) -> &ClassBudget {
        match class {
            IdentityClass::Strong => &self.strong,
            IdentityClass::Weak => &self.weak,
        }
    }

    fn budget_mut(&mut self, class: IdentityClass) -> &mut ClassBudget {
        match class {
            IdentityClass::Strong => &mut self.strong,
            IdentityClass::Weak => &mut self.weak,
        }
    }

    /// A connection with `key` opened.
    pub fn connected(&mut self, key: &AgentKey) {
        let id = AgentId::of(key);
        *self.connections.entry(id).or_insert(0) += 1;
        for request in self
            .pending
            .iter_mut()
            .filter(|request| AgentId::of(&request.key) == id)
        {
            request.ends_at = None;
        }
    }

    /// A connection with `key` closed. When it was the last, the key's pending request ends [`DISCONNECT_GRACE`]
    /// later, unanswered and unrecorded.
    pub fn disconnected(&mut self, key: &AgentKey, now: UnixMillis) {
        let id = AgentId::of(key);
        let Some(open) = self.connections.get_mut(&id) else {
            return;
        };
        *open = open.saturating_sub(1);
        if *open > 0 {
            return;
        }
        self.connections.remove(&id);
        for request in self
            .pending
            .iter_mut()
            .filter(|request| AgentId::of(&request.key) == id)
        {
            request.ends_at = Some(now.plus(DISCONNECT_GRACE));
        }
    }

    /// The agent's first call (or resource read): raise one request if it needs one and the caps allow.
    /// `initialize` and `tools/list` never call this.
    pub fn raise(
        &mut self,
        key: &AgentKey,
        label: AgentLabel,
        id: RequestId,
        now: UnixMillis,
        limits: &GrantLimits,
    ) -> Result<RaiseOutcome, RaiseRefused> {
        if !limits.grants_allowed() {
            return Err(RaiseRefused::GrantsOff);
        }
        let agent = AgentId::of(key);
        if !self.connections.contains_key(&agent) {
            return Err(RaiseRefused::NotConnected);
        }
        let own = self.set.get(agent);
        let silent = matches!(own, Some(AgentRecord::Removed { .. }));
        match own {
            Some(AgentRecord::Allowed(grant)) if !grant.until.has_passed(now) => return Ok(RaiseOutcome::NotNeeded),
            Some(AgentRecord::NotAllowed { .. }) => return Ok(RaiseOutcome::NotNeeded),
            None if self.set.covering(key).is_some() => return Ok(RaiseOutcome::NotNeeded),
            _ => {}
        }
        if let Some(existing) = self
            .pending
            .iter_mut()
            .find(|request| AgentId::of(&request.key) == agent)
        {
            existing.label = label;
            return Ok(RaiseOutcome::AlreadyPending(existing.id));
        }
        let class = key.class();
        let in_class = self
            .pending
            .iter()
            .filter(|request| request.key.class() == class)
            .count();
        if in_class >= CLASS_PENDING_CAP {
            return Err(RaiseRefused::ClassFull);
        }
        // A key with a record of its own (Removed, or an expired grant) isn't a new record when allowed. (An expired
        // grant answered "Don't allow" is one more denial and may meet `DenialsFull` then: it fails closed.)
        if own.is_none() && !self.set.has_denial_room(class) {
            return Err(RaiseRefused::RecordsFull);
        }
        self.pending.push(PendingRequest {
            id,
            key: key.clone(),
            label,
            raised: now,
            silent,
            announced: false,
            ends_at: None,
        });
        Ok(RaiseOutcome::Raised(id))
    }

    /// Whether `class` may announce another request at `now`, or when it may.
    fn budget_check(&self, class: IdentityClass, now: UnixMillis) -> Result<(), AnnounceRefused> {
        let budget = self.budget(class);
        if let Some(until) = budget.paused_until.filter(|until| now < *until) {
            return Err(AnnounceRefused::Paused { until });
        }
        let recent: Vec<UnixMillis> = budget
            .announced
            .iter()
            .copied()
            .filter(|at| now.since(*at) < HOUR)
            .collect();
        let gap_ends = recent
            .iter()
            .max()
            .map(|last| last.plus(AUTO_OPEN_GAP))
            .filter(|ends| now < *ends);
        let hour_ends = (recent.len() >= AUTO_OPEN_PER_HOUR)
            .then(|| recent.iter().min().map(|first| first.plus(HOUR)))
            .flatten();
        match gap_ends.into_iter().chain(hour_ends).max() {
            Some(retry_at) => Err(AnnounceRefused::Budget { retry_at }),
            None => Ok(()),
        }
    }

    /// The pending request that may be announced at `now` (strong first, oldest first), without spending anything.
    pub fn next_announceable(&self, now: UnixMillis) -> Option<RequestId> {
        [IdentityClass::Strong, IdentityClass::Weak]
            .into_iter()
            .find_map(|class| {
                self.pending
                    .iter()
                    .find(|request| request.key.class() == class && !request.silent && !request.announced)
                    .filter(|_| self.budget_check(class, now).is_ok())
                    .map(|request| request.id)
            })
    }

    /// Spends one auto-open slot of the request's class: the dialog opens by itself or a notification goes out.
    /// A request announced before is free to open again.
    pub fn announce(&mut self, id: RequestId, now: UnixMillis) -> Result<(), AnnounceRefused> {
        let request = self
            .pending
            .iter()
            .find(|request| request.id == id)
            .ok_or(AnnounceRefused::Unknown)?;
        if request.silent {
            return Err(AnnounceRefused::Silent);
        }
        if request.announced {
            return Ok(());
        }
        let class = request.key.class();
        self.budget_check(class, now)?;
        let budget = self.budget_mut(class);
        budget.announced.retain(|at| now.since(*at) < HOUR);
        budget.announced.push(now);
        if let Some(request) = self.pending.iter_mut().find(|request| request.id == id) {
            request.announced = true;
        }
        Ok(())
    }

    /// A person's answer. The key and label come from the request, ❌ never from the answer; the choice is cut to
    /// `limits`. Refused with the state untouched.
    pub fn answer(
        &mut self,
        id: RequestId,
        answer: Answer,
        now: UnixMillis,
        limits: &GrantLimits,
    ) -> Result<(), AnswerRefused> {
        if !limits.grants_allowed() {
            return Err(AnswerRefused::GrantsOff);
        }
        let request = self
            .pending
            .iter()
            .find(|request| request.id == id)
            .ok_or(AnswerRefused::NotOpen)?;
        let (key, label) = (request.key.clone(), request.label.clone());
        let record = match &answer {
            Answer::Allow { allowance, until } => AgentRecord::Allowed(Grant {
                key: key.clone(),
                label,
                allowance: limits.clamp(allowance),
                until: *until,
                made: now,
                changed: now,
            }),
            Answer::DontAllow => AgentRecord::NotAllowed {
                key: key.clone(),
                label,
                since: now,
            },
        };
        self.set.insert(record).map_err(|refused| match refused {
            InsertRefused::AllowedFull => AnswerRefused::AllowedFull,
            InsertRefused::DenialsFull => AnswerRefused::DenialsFull,
        })?;
        self.pending.retain(|request| request.id != id);
        if matches!(answer, Answer::DontAllow) && key.class() == IdentityClass::Weak {
            let budget = &mut self.weak;
            budget.denials.retain(|at| now.since(*at) < HOUR);
            budget.denials.push(now);
            if budget.denials.len() >= WEAK_DENIALS_BEFORE_PAUSE {
                budget.paused_until = Some(now.plus(WEAK_PAUSE));
            }
        }
        Ok(())
    }

    /// A person removed `id`'s grant: the record becomes `Removed`, so the agent's next request waits silently. When
    /// the denial slots are full the record is dropped instead (a person's Remove always works). Whether a grant was
    /// there to remove.
    pub fn remove_grant(&mut self, id: AgentId, now: UnixMillis) -> bool {
        let Some(AgentRecord::Allowed(grant)) = self.set.get(id) else {
            return false;
        };
        let removed = AgentRecord::Removed {
            key: grant.key.clone(),
            label: grant.label.clone(),
            since: now,
        };
        if self.set.insert(removed).is_err() {
            self.set.remove(id);
        }
        true
    }

    /// "Ask me again": forgets a `NotAllowed` or `Removed` record. Whether there was one.
    pub fn ask_again(&mut self, id: AgentId) -> bool {
        match self.set.get(id) {
            Some(AgentRecord::NotAllowed { .. } | AgentRecord::Removed { .. }) => {
                self.set.remove(id);
                true
            }
            _ => false,
        }
    }

    /// "Clear the not-allowed list".
    pub fn clear_denials(&mut self) {
        self.set.clear_denials();
    }

    /// Time moves: grants that ended are deleted (an expired grant asks again normally) and requests whose agent
    /// has been gone for the grace period end. What ended.
    pub fn tick(&mut self, now: UnixMillis) -> Ended {
        let grants = self.set.expire(now);
        let requests: Vec<RequestId> = self
            .pending
            .iter()
            .filter(|request| request.ends_at.is_some_and(|ends| now >= ends))
            .map(|request| request.id)
            .collect();
        self.pending.retain(|request| !requests.contains(&request.id));
        Ended { grants, requests }
    }
}

/// What a [`Requests::tick`] ended.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Ended {
    /// Grants that ran out.
    pub grants: Vec<AgentId>,
    /// Requests whose agent went away.
    pub requests: Vec<RequestId>,
}

#[cfg(test)]
mod tests;
