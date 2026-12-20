//! The seam to wherever grants are kept. The app implements it per OS (a keychain item, a MAC'd file, or no store at
//! all); this crate owns the vocabulary and a fake for tests.

use std::sync::Mutex;

use crate::grant::GrantSet;

/// Why a store couldn't load or save. Typed tokens, no paths.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoreFault {
    /// There is no store in this copy of Cmdr: grants are off.
    Unavailable,
    /// The code's entitlement for the keychain group is missing.
    MissingEntitlement,
    /// The store couldn't be read.
    Unreadable,
    /// What was read didn't verify (a MAC mismatch, a missing key).
    NotVerified,
    /// What was read verified but isn't a grant set this version can hold.
    Malformed(crate::grant::GrantSetError),
    /// What was read isn't a grant set at all (it doesn't parse, or breaks a cap the parser enforces).
    Unparsable,
    /// The save didn't happen. The old contents stand.
    SaveFailed,
}

/// What a store honestly promises. Docs and the Settings page say exactly this, never more.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StorePromise {
    /// Only code carrying Cmdr's access group can read, write, or delete it (a macOS release build's keychain item).
    CantBeForged,
    /// A grant limits what this agent does through Cmdr; a program running as the person could still edit it.
    ResistsCasualEditing,
}

/// Where the grant set lives. One set, loaded whole and saved whole.
pub trait GrantStore: Send + Sync {
    /// The saved set: `Ok(None)` when nothing was ever saved, a fault when it can't be trusted (the caller then
    /// grants nothing and says so once).
    fn load(&self) -> Result<Option<GrantSet>, StoreFault>;
    /// Saves `set`, replacing the old one whole. On `Err` the old set stands.
    fn save(&self, set: &GrantSet) -> Result<(), StoreFault>;
    /// What this store promises.
    fn promise(&self) -> StorePromise;
}

/// An in-memory store for tests: starts empty, can be told to fail the next loads or saves.
#[derive(Debug)]
pub struct MemoryStore {
    state: Mutex<MemoryState>,
    promise: StorePromise,
}

#[derive(Debug, Default)]
struct MemoryState {
    saved: Option<GrantSet>,
    load_fault: Option<StoreFault>,
    save_fault: Option<StoreFault>,
    saves: usize,
}

impl MemoryStore {
    /// An empty store making `promise`.
    pub fn new(promise: StorePromise) -> MemoryStore {
        MemoryStore {
            state: Mutex::new(MemoryState::default()),
            promise,
        }
    }

    fn state(&self) -> std::sync::MutexGuard<'_, MemoryState> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Makes every load fail with `fault` (or work again with `None`).
    pub fn fail_loads_with(&self, fault: Option<StoreFault>) {
        self.state().load_fault = fault;
    }

    /// Makes every save fail with `fault` (or work again with `None`).
    pub fn fail_saves_with(&self, fault: Option<StoreFault>) {
        self.state().save_fault = fault;
    }

    /// How many saves succeeded.
    pub fn saves(&self) -> usize {
        self.state().saves
    }
}

impl GrantStore for MemoryStore {
    fn load(&self) -> Result<Option<GrantSet>, StoreFault> {
        let state = self.state();
        match state.load_fault {
            Some(fault) => Err(fault),
            None => Ok(state.saved.clone()),
        }
    }

    fn save(&self, set: &GrantSet) -> Result<(), StoreFault> {
        let mut state = self.state();
        if let Some(fault) = state.save_fault {
            return Err(fault);
        }
        state.saved = Some(set.clone());
        state.saves += 1;
        Ok(())
    }

    fn promise(&self) -> StorePromise {
        self.promise
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{allowed, strong};

    #[test]
    fn a_new_store_is_empty_and_a_save_is_what_the_next_load_returns() {
        let store = MemoryStore::new(StorePromise::ResistsCasualEditing);
        assert_eq!(store.load(), Ok(None));
        let mut set = GrantSet::new();
        set.insert(allowed(&strong("a"))).unwrap();
        store.save(&set).unwrap();
        assert_eq!(store.load(), Ok(Some(set)));
        assert_eq!(store.saves(), 1);
        assert_eq!(store.promise(), StorePromise::ResistsCasualEditing);
    }

    #[test]
    fn a_failed_save_leaves_the_old_set_and_a_failed_load_says_why() {
        let store = MemoryStore::new(StorePromise::CantBeForged);
        let mut old = GrantSet::new();
        old.insert(allowed(&strong("a"))).unwrap();
        store.save(&old).unwrap();
        store.fail_saves_with(Some(StoreFault::SaveFailed));
        assert_eq!(store.save(&GrantSet::new()), Err(StoreFault::SaveFailed));
        store.fail_saves_with(None);
        assert_eq!(store.load(), Ok(Some(old)));
        store.fail_loads_with(Some(StoreFault::NotVerified));
        assert_eq!(store.load(), Err(StoreFault::NotVerified));
    }
}
