//! The fuzz-only RAR key derivation the `archive_index` target turns on
//! (`crate::fuzzing::cheap_rar_kdf`), so header decryption fuzzes at a useful
//! rate. Compiled only with the `fuzzing` feature, and even there off until a
//! target asks, so this crate's own tests (which build with `fuzzing`) derive
//! the production way.
//!
//! Two changes, neither touching what a derivation answers:
//! - **Memoized across operations**: every input derives the same handful of
//!   `(password, salt, cost)` keys (2^15 PBKDF2 rounds for RAR 5, 2^18 SHA-1 for
//!   RAR 4, milliseconds each), so the real key is derived once per process and
//!   served from here after. A mutated salt costs one fresh derivation.
//! - **A lower cost cap**: a RAR 5 exponent past [`FUZZ_MAX_LG2_COUNT`] (what
//!   `rar` writes) refuses `TooLarge`, the same refusal production gives past
//!   its own cap, so one mutated byte can't cost seconds.

use std::collections::HashMap;
use std::sync::Mutex;

use super::super::error::ArchiveError;
use super::crypto::{Rar4Key, Rar5Keys, rar4_key, rar5_keys};

/// The highest RAR 5 key-derivation exponent while the fuzz KDF is on: 2^15,
/// what `rar` writes and every fixture uses.
pub(crate) const FUZZ_MAX_LG2_COUNT: u8 = 15;

/// Memoized keys kept before the memo starts over. A fuzz run sees few distinct
/// salts, so this only bounds a run that keeps mutating them.
const MEMO_CAP: usize = 4096;

/// `Some` once a fuzz target turned the cheap KDF on.
static ACTIVE: Mutex<Option<Memo>> = Mutex::new(None);

/// Turns the cheap KDF on for the rest of the process.
pub(crate) fn enable() {
    lock().get_or_insert_with(Memo::default);
}

/// The RAR 5 exponent cap in force: [`FUZZ_MAX_LG2_COUNT`] while the fuzz KDF is
/// on, else `production`.
pub(super) fn max_lg2_count(production: u8) -> u8 {
    if lock().is_some() {
        FUZZ_MAX_LG2_COUNT.min(production)
    } else {
        production
    }
}

/// RAR 5's keys through the memo, or `None` while the fuzz KDF is off.
pub(super) fn rar5(
    password: &str,
    salt: &[u8; 16],
    lg2_count: u8,
    cancelled: &dyn Fn() -> bool,
) -> Option<Result<Rar5Keys, ArchiveError>> {
    lock()
        .as_mut()
        .map(|memo| memo.rar5(password, salt, lg2_count, cancelled))
}

/// RAR 4's key through the memo, or `None` while the fuzz KDF is off.
pub(super) fn rar4(
    password: &str,
    salt: &[u8; 8],
    cancelled: &dyn Fn() -> bool,
) -> Option<Result<Rar4Key, ArchiveError>> {
    lock().as_mut().map(|memo| memo.rar4(password, salt, cancelled))
}

fn lock() -> std::sync::MutexGuard<'static, Option<Memo>> {
    // A panic mid-derivation (a fuzz finding) leaves only whole entries behind.
    ACTIVE.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Keys already derived, by everything that decides them.
#[derive(Default)]
struct Memo {
    rar5: HashMap<(String, [u8; 16], u8), Rar5Keys>,
    rar4: HashMap<(String, [u8; 8]), Rar4Key>,
}

impl Memo {
    fn rar5(
        &mut self,
        password: &str,
        salt: &[u8; 16],
        lg2_count: u8,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Rar5Keys, ArchiveError> {
        let key = (password.to_owned(), *salt, lg2_count);
        if let Some(keys) = self.rar5.get(&key) {
            return Ok(keys.clone());
        }
        let keys = rar5_keys(password, salt, lg2_count, cancelled)?;
        if self.rar5.len() >= MEMO_CAP {
            self.rar5.clear();
        }
        self.rar5.insert(key, keys.clone());
        Ok(keys)
    }

    fn rar4(&mut self, password: &str, salt: &[u8; 8], cancelled: &dyn Fn() -> bool) -> Result<Rar4Key, ArchiveError> {
        let key = (password.to_owned(), *salt);
        if let Some(found) = self.rar4.get(&key) {
            return Ok(found.clone());
        }
        let derived = rar4_key(password, salt, cancelled)?;
        if self.rar4.len() >= MEMO_CAP {
            self.rar4.clear();
        }
        self.rar4.insert(key, derived.clone());
        Ok(derived)
    }

    /// Keys this memo holds, for its tests.
    #[cfg(test)]
    fn len(&self) -> usize {
        self.rar5.len() + self.rar4.len()
    }
}

#[cfg(test)]
#[path = "fuzz_kdf_test.rs"]
mod tests;
