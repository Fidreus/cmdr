//! Managing the CLIP model on disk: the settings install state, the on-demand download,
//! and the delete-and-reclaim. Semantic search itself is in [`search`](super::search).

use std::sync::Arc;

use tauri::{AppHandle, Manager};

use super::kick_all_ready_passes_for;
use cmdr_index::media_index::clip;
use cmdr_index::media_index::gate;
use cmdr_index::media_index::scheduler::MediaScheduler;

use super::reclaim::ReclaimError;

/// The CLIP model's install state, for the settings download affordance. Crosses the IPC
/// boundary, so it derives `Serialize` + `specta::Type` (camelCase).
#[derive(Debug, Clone, serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ClipModelStatus {
    /// Whether the device can run CLIP at all (Apple Silicon — the Neural Engine path).
    /// The download affordance hides on unsupported hardware.
    pub supported: bool,
    /// Whether both towers are installed on disk (ready for semantic search).
    pub installed: bool,
    /// Whether a real artifact is configured (a pinned, non-placeholder checksum). `false`
    /// means the model isn't published yet, so the UI shows "coming soon", not a download.
    pub configured: bool,
    /// The total download size in bytes, for the honest "~X MB" copy.
    pub download_bytes: u64,
}

/// Report the CLIP model install state for the settings download affordance. Cheap (a few
/// `is_dir` checks); still hops off the IPC thread to be safe.
#[tauri::command]
#[specta::specta]
pub async fn media_index_clip_model_status(app: AppHandle) -> Result<ClipModelStatus, String> {
    let data_dir = crate::config::resolved_app_data_dir(&app)?;
    let supported = crate::ai::is_local_ai_supported();
    tauri::async_runtime::spawn_blocking(move || {
        let state = clip::install::state(&data_dir);
        Ok(ClipModelStatus {
            supported,
            installed: state.installed,
            configured: state.configured,
            download_bytes: state.download_bytes,
        })
    })
    .await
    .map_err(|e| format!("clip status task panicked: {e}"))?
}

/// Download + checksum-verify + install the CLIP towers on demand (media_index Decision 9),
/// then kick a pass so already-enriched images gain CLIP embeddings. Each tower is fetched
/// via the shared resumable HTTP GET (`ai::download`), verified against its pinned SHA-256
/// BEFORE unpacking (a truncated download never installs), and unzipped into the model dir.
/// The intermediate zip is removed after a successful unpack.
#[tauri::command]
#[specta::specta]
pub async fn media_index_download_clip_model(app: AppHandle) -> Result<(), String> {
    if !crate::ai::is_local_ai_supported() {
        return Err("CLIP semantic search needs Apple silicon".to_string());
    }
    let data_dir = crate::config::resolved_app_data_dir(&app)?;
    let downloads = plan_downloads(data_dir).await?;
    fetch_and_swap_in(&app, downloads, || false).await
}

/// Which towers to fetch, OFF the IPC thread: an install from before identity markers
/// hashes its weights once. An unpublished model comes back as `NotConfigured`.
async fn plan_downloads(data_dir: std::path::PathBuf) -> Result<Vec<clip::install::ClipDownload>, String> {
    tauri::async_runtime::spawn_blocking(move || clip::install::downloads(&data_dir))
        .await
        .map_err(|e| format!("clip download plan task panicked: {e}"))?
        .map_err(|e| e.to_string())
}

/// Fetch each planned tower, stage and verify it beside the live model (the install that
/// completes the set swaps the new model in), and kick the ready passes so images embed
/// under it. The live model keeps serving search and enrichment until the swap. The index
/// decides which artifacts exist and where they land; the app only carries the bytes.
async fn fetch_and_swap_in(
    app: &AppHandle,
    downloads: Vec<clip::install::ClipDownload>,
    is_cancelled: impl Fn() -> bool + Copy,
) -> Result<(), String> {
    for download in downloads {
        // Fetch (resumable). No progress goes anywhere: `ai-download-progress` is the local
        // LLM's event, and the CLIP card shows no transfer progress.
        crate::ai::download::download_file(
            download.url,
            &download.destination,
            download.size_bytes,
            is_cancelled,
            |_| {},
        )
        .await?;
        if is_cancelled() {
            return Ok(());
        }
        // Verify + unzip into staging OFF the IPC thread (blocking hashes + extract).
        tauri::async_runtime::spawn_blocking(move || download.install().map_err(|e| e.to_string()))
            .await
            .map_err(|e| format!("clip install task panicked: {e}"))??;
    }

    // Newly installed ⇒ every already-enriched image is CLIP-stale: kick the ready passes so
    // they embed CLIP now (Vision stays current — two-part staleness), like a threshold drop.
    if gate::is_enabled() {
        kick_all_ready_passes_for(app);
    }
    Ok(())
}

/// At launch, settle the on-disk CLIP model, then upgrade an installed one that's older than
/// the pinned one, in the background and without asking.
///
/// 1. `install::recover` finishes (or rolls back) a swap a crash or I/O error left half
///    done, and clears leftovers once the pinned model is live.
/// 2. With semantic search off, the same call drops a staged download.
/// 3. Otherwise an installed, outdated model fetches the pinned one: the user opted in by
///    installing a model, and the old one keeps serving until the new one is verified and
///    swapped in. Stops if semantic search is turned off or the model is deleted. A failed
///    fetch is logged and retried on the next launch.
pub(crate) fn spawn_recover_and_upgrade(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let Ok(data_dir) = crate::config::resolved_app_data_dir(&app) else {
            return;
        };
        recover_off_ipc(data_dir.clone()).await;
        // Only an install the user already has: with nothing installed there's no opt-in.
        if !crate::ai::is_local_ai_supported()
            || !clip::install::state(&data_dir).installed
            || !gate::semantic_search_enabled()
        {
            return;
        }
        let downloads = match plan_downloads(data_dir.clone()).await {
            Ok(downloads) if downloads.is_empty() => return,
            Ok(downloads) => downloads,
            Err(e) => {
                log::warn!(target: "media_index", "couldn't check the CLIP model for an update: {e}");
                return;
            }
        };
        log::info!(target: "media_index", "the installed CLIP model is older than the pinned one; fetching the update");
        let gone = || !gate::semantic_search_enabled() || !clip::install::state(&data_dir).installed;
        match fetch_and_swap_in(&app, downloads, gone).await {
            Ok(()) => log::info!(target: "media_index", "CLIP model update finished"),
            Err(e) => log::warn!(target: "media_index", "CLIP model update didn't finish, retrying next launch: {e}"),
        }
    });
}

/// Settle the CLIP model on disk (`install::recover`), OFF the IPC thread. Turning semantic
/// search off calls it so a half-fetched upgrade's staged download goes; the live model stays.
pub(crate) async fn recover_off_ipc(data_dir: std::path::PathBuf) {
    match tauri::async_runtime::spawn_blocking(move || clip::install::recover(&data_dir)).await {
        Ok(Ok(_changed)) => {}
        Ok(Err(e)) => log::warn!(target: "media_index", "couldn't settle the CLIP model on disk: {e}"),
        Err(e) => log::warn!(target: "media_index", "CLIP model recovery task panicked: {e}"),
    }
}

/// Delete the installed CLIP model and reclaim its disk: remove the on-disk model
/// artifacts, then prune every enriched volume's `media_clip_embedding` rows (resetting
/// each `clip_stamp` so a later re-download re-embeds) and `VACUUM` to free the pages.
/// Vision data (OCR, tags, feature print) is untouched — semantic search and Vision are
/// independent halves, so this returns the CLIP model status to `configured`/`supported`
/// (installed → false) while keeping keyword + tag search working. Runs OFF the IPC
/// thread (it blocks on each volume's writer). Idempotent: with nothing installed and
/// nothing enriched it removes any stray artifacts and returns.
///
/// [`ReclaimError::NotDeleted`] when some of it is still on disk (a volume's prune didn't
/// land, or the artifacts wouldn't go), so the panel never says the data is gone when it isn't.
#[tauri::command]
#[specta::specta]
pub async fn media_index_delete_clip_model(app: AppHandle) -> Result<(), ReclaimError> {
    // No scheduler yet (nothing enriched) ⇒ just remove any on-disk artifacts.
    let Some(scheduler) = app.try_state::<Arc<MediaScheduler>>() else {
        let data_dir = crate::config::resolved_app_data_dir(&app).map_err(|e| {
            log::warn!(target: "media_index", "delete clip model: no data dir: {e}");
            ReclaimError::NotDeleted
        })?;
        return clip::install::remove(&data_dir).map_err(|e| {
            log::warn!(target: "media_index", "delete clip model: {e}");
            ReclaimError::NotDeleted
        });
    };
    let scheduler = Arc::clone(scheduler.inner());
    tauri::async_runtime::spawn_blocking(move || scheduler.delete_clip_model())
        .await
        .map_err(|e| {
            log::warn!(target: "media_index", "delete-clip-model task panicked: {e}");
            ReclaimError::NotDeleted
        })?
        // The scheduler already logged which volume's prune didn't land.
        .map(|_removed| ())
        .map_err(|_failure| ReclaimError::NotDeleted)
}
