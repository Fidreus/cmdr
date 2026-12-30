//! Where [`UpdateRecord`]s live: the person's own under `update_windows` in `license.json`, one per
//! license, and the organization's inside its own record (`managed_slot.rs`).
//!
//! ❗ A record is found by the license it's about, so a different key starts with nothing: no window,
//! no choice.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Runtime};
use tauri_specta::Event;

use crate::ignore_poison::IgnorePoison;
use crate::licensing::key_storage::{self, save_license_file};
use crate::licensing::managed_key::{self, KeyBinding};
use crate::licensing::managed_slot;
use crate::licensing::update_window::UpdateRecord;
#[cfg(any(debug_assertions, feature = "playwright-e2e"))]
use crate::licensing::update_window::UpdateWindow;

const STORE_KEY: &str = "update_windows";

type Records = BTreeMap<String, UpdateRecord>;

/// Until when updates are included, or what the person wants afterwards, changed. A window asks for
/// both again (`get_license_status`, `get_update_terms`).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, specta::Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct UpdateTermsChanged {
    /// The person just chose, so the main window checks for updates right away.
    pub chosen: bool,
}

pub(super) fn tell_windows<R: Runtime>(app: &AppHandle<R>, chosen: bool) {
    if let Err(e) = (UpdateTermsChanged { chosen }).emit(app) {
        log::warn!("Couldn't tell the windows about the license's updates: {e}");
    }
}

/// Names one license the person entered. A hash, since `license.json` holds nothing of the key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct LicenseBinding(String);

impl LicenseBinding {
    pub(super) fn of(transaction_id: &str) -> Self {
        let digest = Sha256::digest(transaction_id.as_bytes());
        Self(digest.iter().map(|byte| format!("{byte:02x}")).collect())
    }
}

/// The record of the license in force.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum UpdateSlot {
    Own(LicenseBinding),
    Managed(KeyBinding),
    /// A `CMDR_MOCK_LICENSE` with a window of its own.
    #[cfg(any(debug_assertions, feature = "playwright-e2e"))]
    Mock(UpdateWindow),
}

/// Where a mock keeps what's chosen under it.
#[cfg(any(debug_assertions, feature = "playwright-e2e"))]
fn mock_binding() -> LicenseBinding {
    LicenseBinding("mock".to_string())
}

impl UpdateSlot {
    pub(super) fn is_managed(&self) -> bool {
        matches!(self, Self::Managed(_))
    }

    pub(super) fn read<R: Runtime>(&self, app: &AppHandle<R>) -> UpdateRecord {
        match self {
            Self::Own(binding) => read_own(app, binding),
            Self::Managed(binding) => managed_slot::read(app, binding)
                .map(|record| record.update)
                .unwrap_or_default(),
            #[cfg(any(debug_assertions, feature = "playwright-e2e"))]
            Self::Mock(window) => UpdateRecord {
                window: *window,
                ..read_own(app, &mock_binding())
            },
        }
    }

    /// Changes the record in one step, so an answer and a click that land together both count.
    pub(super) fn change<R: Runtime, T>(&self, app: &AppHandle<R>, change: impl FnOnce(&mut UpdateRecord) -> T) -> T {
        let memory = managed_key::memory(app);
        let _writing = memory.writing_updates.lock_ignore_poison();
        let mut record = self.read(app);
        let answer = change(&mut record);
        match self {
            Self::Own(binding) => write_own(app, binding, record),
            Self::Managed(binding) => {
                if let Some(mut managed) = managed_slot::read(app, binding) {
                    managed.update = record;
                    managed_slot::write(app, &managed);
                }
            }
            #[cfg(any(debug_assertions, feature = "playwright-e2e"))]
            Self::Mock(_) => write_own(app, &mock_binding(), record),
        }
        answer
    }
}

fn records<R: Runtime>(store: &tauri_plugin_store::Store<R>) -> Records {
    store
        .get(STORE_KEY)
        .and_then(|stored| serde_json::from_value(stored).ok())
        .unwrap_or_default()
}

fn read_own<R: Runtime>(app: &AppHandle<R>, binding: &LicenseBinding) -> UpdateRecord {
    key_storage::license_store(app)
        .ok()
        .and_then(|store| records(&store).remove(&binding.0))
        .unwrap_or_default()
}

fn write_own<R: Runtime>(app: &AppHandle<R>, binding: &LicenseBinding, record: UpdateRecord) {
    if let Ok(store) = key_storage::license_store(app) {
        let mut records = records(&store);
        records.insert(binding.0.clone(), record);
        store.set(STORE_KEY, serde_json::json!(records));
        save_license_file(&store);
    }
}

/// Remembers `record` about `binding`, unless something is remembered about it already.
pub(super) fn start_own<R: Runtime>(app: &AppHandle<R>, binding: &LicenseBinding, record: UpdateRecord) {
    let is_new = key_storage::license_store(app).is_ok_and(|store| !records(&store).contains_key(&binding.0));
    if is_new {
        write_own(app, binding, record);
    }
}

/// Forgets every license of the person's but `keep`: the one they just entered, or none at all. The
/// one kept has a record from now on, which tells it from one an older Cmdr stored.
pub(super) fn forget_own_but<R: Runtime>(app: &AppHandle<R>, keep: Option<&LicenseBinding>) {
    if let Ok(store) = key_storage::license_store(app) {
        let mut records = records(&store);
        records.retain(|binding, _| keep.is_some_and(|keep| *binding == keep.0));
        if let Some(keep) = keep {
            records.entry(keep.0.clone()).or_default();
        }
        if records.is_empty() {
            store.delete(STORE_KEY);
        } else {
            store.set(STORE_KEY, serde_json::json!(records));
        }
        save_license_file(&store);
    }
}
