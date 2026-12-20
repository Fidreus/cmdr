//! The MAC'd file store: `<data_dir>/agent-grants.json`, for Windows, Linux with a Secret Service, and
//! `E2E_HONORED` builds (§ 7 of the plan).
//!
//! The promise is "a grant limits what this agent does through Cmdr", never tamper-proof: a program running as the
//! person can read the key beside it (`docs/notes/agent-access/unforgeable-grants-windows-linux.md`). What the MAC
//! catches is corruption and casual editing.
//!
//! Layout: one header line `cmdr-grants-v1 <hex HMAC-SHA256 of the body>`, then the body (the set's JSON), so the
//! MAC covers the exact bytes written and no re-serialization has to agree with anything.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use cmdr_grants::{GrantSet, GrantStore, StoreFault, StorePromise};
use hmac::{Hmac, KeyInit, Mac};
use rand::Rng;
use sha2::Sha256;

use crate::ignore_poison::IgnorePoison;

const LOG_TARGET: &str = "grants";
pub(super) const FILE_NAME: &str = "agent-grants.json";
const HEADER_TAG: &str = "cmdr-grants-v1";
/// The key's name in `crate::secrets`.
pub(super) const KEY_NAME: &str = "agent-grants-key";
const KEY_LEN: usize = 32;

type HmacSha256 = Hmac<Sha256>;

/// Where the MAC key lives. A seam so the cells fake the OS secret store.
pub(super) trait KeySource: Send + Sync {
    /// The key, `Ok(None)` when none was ever made, `Err` when the store couldn't answer.
    fn get(&self) -> Result<Option<Vec<u8>>, ()>;
    fn put(&self, key: &[u8]) -> Result<(), ()>;
}

/// The key in `crate::secrets` (Windows' Credential Manager, Linux's Secret Service, dev's `secrets.json`).
///
/// ❌ Only constructed once `select` chose the file store: on a macOS build with no entitlement and no
/// `E2E_HONORED` this is the legacy login keychain, whose ACL prompts hang an unattended core.
pub(super) struct SecretsKey;

impl KeySource for SecretsKey {
    fn get(&self) -> Result<Option<Vec<u8>>, ()> {
        match crate::secrets::store().get(KEY_NAME) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(crate::secrets::SecretStoreError::NotFound(_)) => Ok(None),
            Err(_) => Err(()),
        }
    }

    fn put(&self, key: &[u8]) -> Result<(), ()> {
        crate::secrets::store().set(KEY_NAME, key).map_err(|_| ())
    }
}

pub(super) struct FileStore {
    path: PathBuf,
    key: Box<dyn KeySource>,
    /// One load or save at a time, so a save never races the set-aside of a load.
    busy: Mutex<()>,
}

impl FileStore {
    pub(super) fn new(data_dir: &Path, key: Box<dyn KeySource>) -> FileStore {
        FileStore {
            path: data_dir.join(FILE_NAME),
            key,
            busy: Mutex::new(()),
        }
    }

    /// Moves the file we can't trust beside itself under a timestamped name, so a person (or a bug report) can
    /// look at it, and the next launch starts clean. Best effort: the fault is reported either way.
    fn set_aside(&self) {
        let millis = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_millis());
        let mut name = self.path.file_name().map(|n| n.to_os_string()).unwrap_or_default();
        name.push(format!(".set-aside-{millis}"));
        if let Err(e) = std::fs::rename(&self.path, self.path.with_file_name(name)) {
            log::warn!(target: LOG_TARGET, "The grant file we couldn't trust didn't move aside: {e}");
        }
    }
}

fn mac_of(key: &[u8], body: &[u8]) -> Option<HmacSha256> {
    let mut mac = HmacSha256::new_from_slice(key).ok()?;
    mac.update(body);
    Some(mac)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) || !text.is_ascii() {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).ok())
        .collect()
}

/// Splits a stored file into its MAC and body. `None` for anything not shaped like our file.
fn split(bytes: &[u8]) -> Option<(Vec<u8>, &[u8])> {
    let newline = bytes.iter().position(|b| *b == b'\n')?;
    let header = std::str::from_utf8(&bytes[..newline]).ok()?;
    let mac_hex = header.strip_prefix(HEADER_TAG)?.strip_prefix(' ')?;
    Some((unhex(mac_hex)?, &bytes[newline + 1..]))
}

impl GrantStore for FileStore {
    fn load(&self) -> Result<Option<GrantSet>, StoreFault> {
        let _busy = self.busy.lock_ignore_poison();
        let bytes = match std::fs::read(&self.path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err(StoreFault::Unreadable),
        };
        // A key store that can't answer says nothing about the file, so the file stays where it is.
        let key = self.key.get().map_err(|()| StoreFault::Unreadable)?;
        let verified = match (&key, split(&bytes)) {
            (Some(key), Some((mac, body))) if key.len() == KEY_LEN => mac_of(key, body)
                .is_some_and(|expected| expected.verify_slice(&mac).is_ok())
                .then_some(body),
            _ => None,
        };
        let Some(body) = verified else {
            self.set_aside();
            return Err(StoreFault::NotVerified);
        };
        match serde_json::from_slice::<GrantSet>(body) {
            Ok(set) => Ok(Some(set)),
            Err(_) => {
                self.set_aside();
                Err(StoreFault::Unparsable)
            }
        }
    }

    fn save(&self, set: &GrantSet) -> Result<(), StoreFault> {
        let _busy = self.busy.lock_ignore_poison();
        let body = serde_json::to_vec(set).map_err(|_| StoreFault::SaveFailed)?;
        let key = match self.key.get().map_err(|()| StoreFault::SaveFailed)? {
            Some(key) if key.len() == KEY_LEN => key,
            // No key yet, or a key that isn't ours to trust: a fresh one, which no old file verifies under.
            _ => {
                let mut fresh = [0u8; KEY_LEN];
                rand::rng().fill_bytes(&mut fresh);
                self.key.put(&fresh).map_err(|()| StoreFault::SaveFailed)?;
                fresh.to_vec()
            }
        };
        let mac = mac_of(&key, &body).ok_or(StoreFault::SaveFailed)?;
        let mut contents = format!("{HEADER_TAG} {}\n", hex(&mac.finalize().into_bytes())).into_bytes();
        contents.extend_from_slice(&body);
        cmdr_fs::private_file::write_atomically(&self.path, &contents).map_err(|_| StoreFault::SaveFailed)
    }

    fn promise(&self) -> StorePromise {
        StorePromise::ResistsCasualEditing
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::grants::store::test_sets::{full_set, one_allowed};
    use crate::test_support::TestDir;

    /// An in-memory secret store the cells can empty, break, or read.
    #[derive(Default)]
    struct FakeKey {
        key: Mutex<Option<Vec<u8>>>,
        broken: Mutex<bool>,
        put_fails: Mutex<bool>,
    }

    impl KeySource for Arc<FakeKey> {
        fn get(&self) -> Result<Option<Vec<u8>>, ()> {
            if *self.broken.lock().unwrap() {
                return Err(());
            }
            Ok(self.key.lock().unwrap().clone())
        }
        fn put(&self, key: &[u8]) -> Result<(), ()> {
            if *self.put_fails.lock().unwrap() {
                return Err(());
            }
            *self.key.lock().unwrap() = Some(key.to_vec());
            Ok(())
        }
    }

    fn store_in(dir: &TestDir) -> (FileStore, Arc<FakeKey>) {
        let key = Arc::new(FakeKey::default());
        (FileStore::new(dir.as_ref(), Box::new(Arc::clone(&key))), key)
    }

    fn file(dir: &TestDir) -> PathBuf {
        dir.as_ref().join(FILE_NAME)
    }

    fn set_aside_copies(dir: &TestDir) -> Vec<PathBuf> {
        cmdr_fs::dir_read::read_dir(dir.as_ref())
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.file_name().unwrap().to_string_lossy().contains(".set-aside-"))
            .collect()
    }

    #[test]
    fn nothing_saved_loads_as_none_and_makes_no_key() {
        let dir = TestDir::new("grants-file");
        let (store, key) = store_in(&dir);
        assert_eq!(store.load(), Ok(None));
        assert!(key.key.lock().unwrap().is_none(), "a load never creates the key");
    }

    #[test]
    fn a_save_round_trips_and_the_first_save_makes_the_key() {
        let dir = TestDir::new("grants-file");
        let (store, key) = store_in(&dir);
        let set = one_allowed("a");
        store.save(&set).unwrap();
        assert_eq!(key.key.lock().unwrap().as_ref().map(Vec::len), Some(KEY_LEN));
        assert_eq!(store.load(), Ok(Some(set)));
    }

    #[test]
    fn a_full_set_round_trips() {
        let dir = TestDir::new("grants-file");
        let (store, _key) = store_in(&dir);
        let set = full_set();
        store.save(&set).unwrap();
        assert_eq!(store.load(), Ok(Some(set)));
    }

    #[test]
    fn a_second_save_replaces_the_first_whole() {
        let dir = TestDir::new("grants-file");
        let (store, _key) = store_in(&dir);
        store.save(&one_allowed("a")).unwrap();
        store.save(&one_allowed("b")).unwrap();
        assert_eq!(store.load(), Ok(Some(one_allowed("b"))));
    }

    #[test]
    fn a_flipped_byte_in_the_body_is_not_verified_and_a_copy_is_kept() {
        let dir = TestDir::new("grants-file");
        let (store, _key) = store_in(&dir);
        store.save(&one_allowed("a")).unwrap();
        let mut bytes = std::fs::read(file(&dir)).unwrap();
        let last = bytes.len() - 2;
        bytes[last] ^= 0x01;
        std::fs::write(file(&dir), &bytes).unwrap();
        assert_eq!(store.load(), Err(StoreFault::NotVerified));
        assert!(!file(&dir).exists(), "the untrusted file is moved aside");
        let copies = set_aside_copies(&dir);
        assert_eq!(copies.len(), 1);
        assert_eq!(
            std::fs::read(&copies[0]).unwrap(),
            bytes,
            "the copy is the file as found"
        );
        assert_eq!(store.load(), Ok(None), "the next launch starts clean");
    }

    #[test]
    fn a_swapped_mac_is_not_verified() {
        let dir = TestDir::new("grants-file");
        let (store, _key) = store_in(&dir);
        store.save(&one_allowed("a")).unwrap();
        let mut bytes = std::fs::read(file(&dir)).unwrap();
        let first_mac_char = HEADER_TAG.len() + 1;
        bytes[first_mac_char] = if bytes[first_mac_char] == b'0' { b'1' } else { b'0' };
        std::fs::write(file(&dir), bytes).unwrap();
        assert_eq!(store.load(), Err(StoreFault::NotVerified));
        assert_eq!(set_aside_copies(&dir).len(), 1);
    }

    #[test]
    fn the_header_of_one_save_over_the_body_of_another_is_not_verified() {
        let dir = TestDir::new("grants-file");
        let (store, _key) = store_in(&dir);
        store.save(&one_allowed("a")).unwrap();
        let other = std::fs::read(file(&dir)).unwrap();
        store.save(&one_allowed("b")).unwrap();
        let mine = std::fs::read(file(&dir)).unwrap();
        let split_at = |bytes: &[u8]| bytes.iter().position(|b| *b == b'\n').unwrap();
        let mut forged = other[..=split_at(&other)].to_vec();
        forged.extend_from_slice(&mine[split_at(&mine) + 1..]);
        std::fs::write(file(&dir), forged).unwrap();
        assert_eq!(store.load(), Err(StoreFault::NotVerified));
    }

    #[test]
    fn truncated_and_empty_and_headerless_files_are_not_verified() {
        for damage in [0usize, 5, 40] {
            let dir = TestDir::new("grants-file");
            let (store, _key) = store_in(&dir);
            store.save(&one_allowed("a")).unwrap();
            let bytes = std::fs::read(file(&dir)).unwrap();
            std::fs::write(file(&dir), &bytes[..damage]).unwrap();
            assert_eq!(store.load(), Err(StoreFault::NotVerified), "{damage} bytes kept"); // allowed-pluralize-noun: assertion message
            assert_eq!(set_aside_copies(&dir).len(), 1);
        }
        let dir = TestDir::new("grants-file");
        let (store, _key) = store_in(&dir);
        std::fs::write(file(&dir), b"{\"version\":1,\"records\":[]}").unwrap();
        assert_eq!(
            store.load(),
            Err(StoreFault::NotVerified),
            "plain JSON with no MAC grants nothing"
        );
    }

    #[test]
    fn a_missing_key_with_a_file_present_is_not_verified() {
        let dir = TestDir::new("grants-file");
        let (store, key) = store_in(&dir);
        store.save(&one_allowed("a")).unwrap();
        *key.key.lock().unwrap() = None;
        assert_eq!(store.load(), Err(StoreFault::NotVerified));
        assert_eq!(set_aside_copies(&dir).len(), 1);
    }

    #[test]
    fn a_different_key_is_not_verified() {
        let dir = TestDir::new("grants-file");
        let (store, key) = store_in(&dir);
        store.save(&one_allowed("a")).unwrap();
        *key.key.lock().unwrap() = Some(vec![7; KEY_LEN]);
        assert_eq!(store.load(), Err(StoreFault::NotVerified));
    }

    #[test]
    fn a_key_store_that_cant_answer_is_unreadable_and_leaves_the_file_alone() {
        let dir = TestDir::new("grants-file");
        let (store, key) = store_in(&dir);
        store.save(&one_allowed("a")).unwrap();
        *key.broken.lock().unwrap() = true;
        assert_eq!(store.load(), Err(StoreFault::Unreadable));
        assert!(file(&dir).exists());
        assert!(set_aside_copies(&dir).is_empty());
        *key.broken.lock().unwrap() = false;
        assert_eq!(
            store.load(),
            Ok(Some(one_allowed("a"))),
            "a transient fault loses nothing"
        );
    }

    #[test]
    fn a_verified_body_that_isnt_a_grant_set_is_unparsable_and_kept() {
        let dir = TestDir::new("grants-file");
        let (store, key) = store_in(&dir);
        store.save(&one_allowed("a")).unwrap();
        let key_bytes = key.key.lock().unwrap().clone().unwrap();
        // A properly MAC'd body of another version: it verifies, so only the parse refuses it.
        let body = br#"{"version":99,"records":[]}"#;
        let mac = mac_of(&key_bytes, body).unwrap().finalize().into_bytes();
        let mut contents = format!("{HEADER_TAG} {}\n", hex(&mac)).into_bytes();
        contents.extend_from_slice(body);
        std::fs::write(file(&dir), contents).unwrap();
        assert_eq!(store.load(), Err(StoreFault::Unparsable));
        assert_eq!(set_aside_copies(&dir).len(), 1);
    }

    /// The real store's own write fails (a data dir it can't create the temp file in), and the old file and its
    /// load are exactly as they were.
    #[cfg(unix)]
    #[test]
    fn a_save_that_fails_leaves_the_old_file() {
        use std::os::unix::fs::PermissionsExt;
        let dir = TestDir::new("grants-file");
        let (store, _key) = store_in(&dir);
        store.save(&one_allowed("a")).unwrap();
        let before = std::fs::read(file(&dir)).unwrap();
        std::fs::set_permissions(dir.as_ref(), std::fs::Permissions::from_mode(0o555)).unwrap();
        let saved = store.save(&one_allowed("b"));
        std::fs::set_permissions(dir.as_ref(), std::fs::Permissions::from_mode(0o755)).unwrap();
        // A process that can write through a read-only dir (root) can't make this write fail: nothing to prove.
        if saved.is_ok() {
            return;
        }
        assert_eq!(saved, Err(StoreFault::SaveFailed));
        assert_eq!(std::fs::read(file(&dir)).unwrap(), before);
        assert_eq!(store.load(), Ok(Some(one_allowed("a"))));
    }

    /// An accepted limit of the file store (debug and E2E builds, Windows, Linux): one key for the file's whole
    /// life, so an older valid copy put back verifies and revives what was since revoked. The keychain store has
    /// no such copy to replay. Pinned so it stays a known property (`docs/security.md` § Files only the user can
    /// open).
    #[test]
    fn an_older_valid_copy_put_back_loads_which_is_the_accepted_rollback_limit() {
        let dir = TestDir::new("grants-file");
        let (store, _key) = store_in(&dir);
        store.save(&one_allowed("a")).unwrap();
        let older = std::fs::read(file(&dir)).unwrap();
        store.save(&GrantSet::new()).unwrap();
        assert_eq!(store.load(), Ok(Some(GrantSet::new())));
        std::fs::write(file(&dir), older).unwrap();
        assert_eq!(store.load(), Ok(Some(one_allowed("a"))));
    }

    #[test]
    fn a_save_with_no_key_and_no_way_to_make_one_fails_and_writes_nothing() {
        let dir = TestDir::new("grants-file");
        let (store, key) = store_in(&dir);
        *key.put_fails.lock().unwrap() = true;
        assert_eq!(store.save(&one_allowed("a")), Err(StoreFault::SaveFailed));
        assert!(!file(&dir).exists());
        *key.broken.lock().unwrap() = true;
        assert_eq!(store.save(&one_allowed("a")), Err(StoreFault::SaveFailed));
    }

    #[test]
    fn the_file_is_private_to_the_person() {
        let dir = TestDir::new("grants-file");
        let (store, _key) = store_in(&dir);
        store.save(&one_allowed("a")).unwrap();
        assert!(cmdr_fs::private_file::is_private_to_current_user(&file(&dir)).unwrap());
    }

    #[test]
    fn it_promises_only_casual_resistance() {
        let dir = TestDir::new("grants-file");
        let (store, _key) = store_in(&dir);
        assert_eq!(store.promise(), StorePromise::ResistsCasualEditing);
    }
}
