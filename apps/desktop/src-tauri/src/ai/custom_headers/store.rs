//! Where a provider's custom headers live: ONE secret-store entry, `ai.customHeaders.<providerId>`,
//! holding the whole list as JSON. Nothing goes into `settings.json`, so the `cmdr://settings`
//! MCP resource and a settings export never see it, and "Delete all Cmdr data" finds it through
//! the store's `keys` listing like every other secret.
//!
//! **A value never crosses IPC back to a webview.** Mirrors `api_keys.rs`: the save command takes
//! values in, and the status command answers names plus a per-value fingerprint.

use serde::{Deserialize, Serialize};

use super::{CustomHeaderInput, CustomHeaderIssue, CustomHeaders, validate};
use crate::ai::api_keys::{self, AiApiKeyError};
use crate::pluralize::pluralize;
use crate::secrets::SecretStoreError;

pub(crate) fn store_key(provider_id: &str) -> String {
    format!("ai.customHeaders.{provider_id}")
}

/// One stored row. The name keeps the case the user typed.
#[derive(Serialize, Deserialize)]
struct StoredHeader {
    name: String,
    value: String,
}

/// The stored headers for a provider; none when nothing is stored. A row that no longer parses
/// (a hand-edited store) is dropped with a warning that names no value, so one bad row can't
/// take the provider's requests down.
fn read(provider_id: &str) -> Result<CustomHeaders, AiApiKeyError> {
    let data = match crate::secrets::store().get(&store_key(provider_id)) {
        Ok(data) => data,
        Err(SecretStoreError::NotFound(_)) => return Ok(CustomHeaders::default()),
        Err(e) => return Err(e.into()),
    };
    let stored: Vec<StoredHeader> = serde_json::from_slice(&data).map_err(|e| {
        // `serde_json`'s error names a line and column, never the input.
        AiApiKeyError::Other(format!("Stored custom headers aren't valid JSON: {e}"))
    })?;
    let rows: Vec<CustomHeaderInput> = stored
        .into_iter()
        .map(|header| CustomHeaderInput {
            name: header.name,
            value: Some(header.value),
        })
        .collect();
    // `api_key_set: false`: a stored `Authorization` stays here, and `CloudCredentials::new`
    // decides what wins against a key.
    match validate(&rows, &CustomHeaders::default(), false) {
        Ok(headers) => Ok(headers),
        Err(issues) => {
            log::warn!(
                "AI custom headers for provider {provider_id}: skipping {} that no longer parse",
                pluralize(issues.len() as u64, "stored row")
            );
            let bad: Vec<usize> = issues.iter().map(|issue| issue.row as usize).collect();
            let good: Vec<CustomHeaderInput> = rows
                .into_iter()
                .enumerate()
                .filter(|(index, _)| !bad.contains(index))
                .map(|(_, row)| row)
                .collect();
            Ok(validate(&good, &CustomHeaders::default(), false).unwrap_or_default())
        }
    }
}

/// Stores `headers` for the provider, replacing what was there; an empty set removes the entry.
fn write(provider_id: &str, headers: &CustomHeaders) -> Result<(), AiApiKeyError> {
    let key = store_key(provider_id);
    if headers.is_empty() {
        return match crate::secrets::store().delete(&key) {
            Ok(()) | Err(SecretStoreError::NotFound(_)) => {
                log::info!("AI custom headers cleared for provider {provider_id}");
                Ok(())
            }
            Err(e) => Err(e.into()),
        };
    }
    let stored: Vec<StoredHeader> = headers
        .entries()
        .filter_map(|(name, value)| {
            Some(StoredHeader {
                name: name.to_string(),
                value: value.to_str().ok()?.to_string(),
            })
        })
        .collect();
    let json = serde_json::to_vec(&stored).map_err(|e| AiApiKeyError::Other(e.to_string()))?;
    crate::secrets::store().set(&key, &json)?;
    // The change is the useful signal; names and values aren't.
    log::info!(
        "AI custom headers saved for provider {provider_id} ({})",
        pluralize(headers.len() as u64, "header")
    );
    Ok(())
}

/// Reads the provider's headers for backend-internal use, mapping "none stored" to none.
/// Returns the store failure beside an empty set, like `api_keys::read_for_backend`.
pub(crate) fn read_for_backend(provider_id: &str) -> (CustomHeaders, Option<AiApiKeyError>) {
    match read(provider_id) {
        Ok(headers) => (headers, None),
        Err(e) => {
            log::warn!("Couldn't read the AI custom headers for provider {provider_id}: {e}");
            (CustomHeaders::default(), Some(e))
        }
    }
}

/// Whether the provider has a custom `Authorization` header stored, which a non-empty API key
/// may not join (`api_keys::save`).
pub(crate) fn has_authorization(provider_id: &str) -> Result<bool, AiApiKeyError> {
    Ok(read(provider_id)?.authorization().is_some())
}

/// What a renderer may know about one stored header: its name, and an opaque handle that changes
/// with its value. Never the value.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct CustomHeaderStatus {
    pub name: String,
    pub fingerprint: String,
}

/// What a renderer may know about a provider's custom headers.
#[derive(Debug, Clone, Default, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct CustomHeadersStatus {
    /// In the order the user entered them.
    pub headers: Vec<CustomHeaderStatus>,
    /// Changes whenever any name or value does; empty when none are stored. The settings UI folds
    /// it into its model-list cache key, which must miss when a gateway's credentials change.
    pub fingerprint: String,
}

fn status_of(headers: &CustomHeaders) -> CustomHeadersStatus {
    let mut all = Vec::new();
    let headers_status = headers
        .entries()
        .map(|(name, value)| {
            all.extend_from_slice(name.to_ascii_lowercase().as_bytes());
            all.push(0);
            all.extend_from_slice(value.as_bytes());
            all.push(0);
            CustomHeaderStatus {
                name: name.to_string(),
                fingerprint: api_keys::fingerprint(value.as_bytes()),
            }
        })
        .collect();
    CustomHeadersStatus {
        headers: headers_status,
        fingerprint: if all.is_empty() {
            String::new()
        } else {
            api_keys::fingerprint(&all)
        },
    }
}

/// What a save did: stored (with the new status), or refused with every row's reason, in which
/// case nothing changed.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum SaveCustomHeadersOutcome {
    Saved { status: CustomHeadersStatus },
    Refused { issues: Vec<CustomHeaderIssue> },
}

/// Validates and saves. Split from the command so tests can drive it.
pub(crate) fn save(provider_id: &str, rows: &[CustomHeaderInput]) -> Result<SaveCustomHeadersOutcome, AiApiKeyError> {
    let stored = read(provider_id)?;
    let api_key_set = api_keys::status(provider_id)?.is_set;
    match validate(rows, &stored, api_key_set) {
        Ok(headers) => {
            write(provider_id, &headers)?;
            Ok(SaveCustomHeadersOutcome::Saved {
                status: status_of(&headers),
            })
        }
        Err(issues) => Ok(SaveCustomHeadersOutcome::Refused { issues }),
    }
}

pub(crate) fn status(provider_id: &str) -> Result<CustomHeadersStatus, AiApiKeyError> {
    Ok(status_of(&read(provider_id)?))
}

// --- Tauri commands ---

/// Replaces the provider's custom headers with `headers`. A row with `value: None` keeps the
/// value stored under its name. Refused rows come back typed, and then nothing is saved.
#[tauri::command]
#[specta::specta]
pub fn save_ai_custom_headers(
    provider_id: String,
    headers: Vec<CustomHeaderInput>,
) -> Result<SaveCustomHeadersOutcome, AiApiKeyError> {
    save(&provider_id, &headers)
}

/// Names plus per-value fingerprints. ❌ Don't add a command that returns a value: the backend
/// reads them itself wherever a request needs them.
#[tauri::command]
#[specta::specta]
pub fn get_ai_custom_headers_status(provider_id: String) -> Result<CustomHeadersStatus, AiApiKeyError> {
    status(&provider_id)
}

/// The provider's key and custom headers together, for every backend path that sends a request
/// (`configure_ai`, the connection check, the capability refresh). A store failure on either
/// comes back beside whatever could be read.
pub(crate) fn read_credentials_for_backend(provider_id: &str) -> (super::CloudCredentials, Option<AiApiKeyError>) {
    let (api_key, key_error) = api_keys::read_for_backend(provider_id);
    let (headers, headers_error) = read_for_backend(provider_id);
    (
        super::CloudCredentials::new(api_key, headers),
        key_error.or(headers_error),
    )
}
