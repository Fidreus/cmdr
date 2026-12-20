//! Linux: a file store when a Secret Service answers, else none. No keychain.

use std::path::Path;
use std::sync::Arc;

use cmdr_grants::GrantStore;

use crate::grants::store::select::{GroupFact, Os};

pub(crate) fn os() -> Os {
    Os::Linux
}

pub(crate) fn own_group() -> GroupFact {
    GroupFact::NotHeld
}

/// `secrets::is_file_backed` is true when the store fell back to a file for lack of a Secret Service (a file store
/// chosen on purpose, in dev and E2E through `CMDR_SECRET_STORE=file`, reads false: that key store is fine).
pub(crate) fn secret_service_answers() -> bool {
    !crate::secrets::is_file_backed()
}

pub(crate) fn keychain_store(_data_dir: &Path) -> Option<Arc<dyn GrantStore>> {
    None
}

pub(crate) fn forget_keychain_item(_data_dir: &Path) {}
