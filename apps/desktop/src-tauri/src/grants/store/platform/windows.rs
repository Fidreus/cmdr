//! Windows: always the file store (its key in Credential Manager). No keychain.

use std::path::Path;
use std::sync::Arc;

use cmdr_grants::GrantStore;

use crate::grants::store::select::{GroupFact, Os};

pub(crate) fn os() -> Os {
    Os::Windows
}

pub(crate) fn own_group() -> GroupFact {
    GroupFact::NotHeld
}

pub(crate) fn secret_service_answers() -> bool {
    false
}

pub(crate) fn keychain_store(_data_dir: &Path) -> Option<Arc<dyn GrantStore>> {
    None
}

pub(crate) fn forget_keychain_item(_data_dir: &Path) {}
