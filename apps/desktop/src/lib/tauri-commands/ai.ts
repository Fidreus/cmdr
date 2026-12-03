// AI lifecycle event listeners. Typed `on*` wrappers over the `tauri-specta`
// `events.ai*` helpers. The install flow emits these in sequence
// (`ai-extracting` → repeated `ai-download-progress` → `ai-verifying` →
// `ai-installing` → `ai-install-complete`); `ai-starting` / `ai-server-ready`
// bracket a server boot (at launch, or a request loading the model on demand), and
// `ai-server-down` marks it going away (an idle unload, a Stop, or a start that didn't work).

import { commands, events, type CloudAiConsentStatus } from '#lib/ipc/bindings.js'
import { forwardIpc, listenEvent, listenVoidEvent, unwrapVoidIpc } from './ipc-types'

export type { CloudAiConsentStatus }

/** Model-download progress (bytes, total, speed, ETA), throttled to ~200 ms. */
export const onAiDownloadProgress = listenEvent(() => events.aiDownloadProgress)

/** The local server is starting up: at launch, on Start, or a request loading the model. */
export const onAiStarting = listenVoidEvent(() => events.aiStarting)

/** The local server became healthy and ready. */
export const onAiServerReady = listenVoidEvent(() => events.aiServerReady)

/** The local server went down: unloaded after idling, stopped, or its start didn't work. */
export const onAiServerDown = listenVoidEvent(() => events.aiServerDown)

/** Post-download file-size verification started. */
export const onAiVerifying = listenVoidEvent(() => events.aiVerifying)

/** Server startup (health-check polling) began. */
export const onAiInstalling = listenVoidEvent(() => events.aiInstalling)

/** The server is healthy and the install completed. */
export const onAiInstallComplete = listenVoidEvent(() => events.aiInstallComplete)

/** Binary extraction from the bundled archive started (usually instant). */
export const onAiExtracting = listenVoidEvent(() => events.aiExtracting)

// ── Cloud AI consent ────────────────────────────────────────────────────────────
// The "Allow cloud AI" record lives in `main.db`, behind these commands. State and the held "no"
// live in `#lib/ai/cloud-consent.svelte.ts`.

/** Whether the user allowed cloud AI. A missing or unreadable store reads as not accepted. */
export const cloudAiConsentStatus = forwardIpc(() => commands.cloudAiConsentStatus)

/**
 * Record "Allow cloud AI". Throws when the store didn't take it (unavailable or refused).
 *
 * ❌ Only the switch's own click may reach this, through `#lib/ai/cloud-consent.svelte.ts`,
 * whose accept only `AiCloudConsentToggle.svelte` imports (`cloud-consent-call-sites.test.ts`).
 */
export const acceptCloudAiConsent = unwrapVoidIpc(() => commands.acceptCloudAiConsent)

/** Turn cloud AI off and stop every in-flight cloud call. Throws when the store refused the clear. */
export const revokeCloudAiConsent = unwrapVoidIpc(() => commands.revokeCloudAiConsent)

/** Tell the cloud gates a held "no" (`ai.cloudConsentRevokePending`) was just set or let go of. */
export const cloudAiConsentRevokePendingChanged = forwardIpc(() => commands.cloudAiConsentRevokePendingChanged)

/**
 * Every consent write and held-"no" change, from any window. No payload: re-read the status.
 * Every window that shows a cloud gate subscribes, so the Settings switch and the main window's
 * gates stay in step.
 */
export const onCloudAiConsentChanged = listenVoidEvent(() => events.cloudAiConsentChanged)
