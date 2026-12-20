//! macOS: the data protection keychain item when this code holds the access group (release builds), else the file
//! (debug and E2E builds), else none.

mod entitlements;
mod keychain_group;

use std::path::Path;
use std::sync::Arc;

use cmdr_grants::GrantStore;
use keychain_group::{ItemOps, KeychainStore, SecItem, account_for};

use crate::grants::store::select::{GroupFact, Os};

pub(crate) fn os() -> Os {
    Os::Mac
}

pub(crate) fn own_group() -> GroupFact {
    entitlements::own_group_fact()
}

pub(crate) fn secret_service_answers() -> bool {
    false
}

pub(crate) fn keychain_store(data_dir: &Path) -> Option<Arc<dyn GrantStore>> {
    Some(Arc::new(KeychainStore::new(SecItem::new(account_for(data_dir)))))
}

pub(crate) fn forget_keychain_item(data_dir: &Path) {
    if let Err(fault) = SecItem::new(account_for(data_dir)).delete() {
        log::warn!(target: "grants", "The grant store's keychain item didn't delete: {fault:?}");
    }
}
