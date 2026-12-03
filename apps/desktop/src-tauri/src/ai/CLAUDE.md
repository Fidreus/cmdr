# AI subsystem

AI for folder-name suggestions and natural-language search, over a local LLM or a remote provider. Three modes: Off,
Cloud AI (BYOK, any OpenAI-compatible endpoint), and Local LLM (on-device llama-server, Apple Silicon only).
`ai.provider` is the single source of truth for whether AI is on.

Frontend counterpart: `apps/desktop/src/lib/ai/CLAUDE.md`.

## Module map

The local-AI lifecycle is split by concern around ONE shared singleton: `state.rs` owns the
`Mutex<Option<ManagerState>>` and `ai-state.json`, and `manager.rs` (facade), `install.rs`, `server.rs`,
`connection_check.rs`, `on_demand.rs` (idle unload), and `stream_registry.rs` borrow through its `MANAGER` lock; ❌ no second copy of that
state. `download.rs` / `extract.rs` / `process.rs` are its stateless leaves. Layers: `client` → `on_demand` → `server` → `state`, ❌ never upward.

Cloud-side: `client.rs` is the `genai` chat client (`AiBackend`; routing and error classing in `client/{routing,classify}.rs`), logged via `llm_log/CLAUDE.md`;
`cloud_consent.rs` ("Allow cloud AI"), `managed.rs` (the MDM policy's AI side), `model_capabilities.rs` (provider-reported
model windows; a cache), `api_keys.rs`, `suggestions.rs`,
`translate_error.rs`, and the test-only `smoke_providers.rs` sit beside it. Per-file detail: DETAILS.md.

## Must-knows

- **Every LLM backend comes from `resolve_backend(app)` (managed policy, then cloud consent)**, and every request
  re-asks the policy (`check_managed_policy`): a backend outlives its resolution. `AiBackend::remote` stays
  `pub(in crate::ai)`. Bump `CLOUD_AI_CONSENT_VERSION` on a material copy change. DETAILS.md § Managed policy.
- **Only local AI requires Apple Silicon (and macOS 14+).** Gate only local paths (`start_ai_server`,
  `start_ai_download`, `begin_start`, `compute_ai_status`'s `Offer`) on `is_local_ai_supported()`: cloud AI runs on Intel.
- **Unrecognized model names fall onto OpenAI chat-completions, never Ollama.** `remote_model_iden` forces everything
  that isn't `claude-*` / `gemini-*` onto `openai::`; `genai`'s own default is its Ollama adapter, which 404s against an
  OpenAI endpoint.
- **A stored API key never crosses IPC to a webview.** Commands take a PROVIDER ID and read it backend-side. ❌ Never
  add a key-returning command or key param back. `docs/security.md` § "AI API keys".
- **Don't relax the `http://` base-URL gate.** `validate_ai_base_url` rejects plaintext `http://` to a non-loopback
  host when a key is set (exfil to a "free proxy"). Loopback keeps `http://`, and an empty key is allowed.
- **A model id lives in `smoke_providers.rs` only**; refresh pins there (recipe in its header).
- **A red `gemini-smoke` means the model is gone; its WARN means Google was flaky** (it flaps 200/503/bodyless 404).
  ❌ Never quiet a warn by loosening it.
- **Classify a provider failure by status and headers, never its sentence.** `map_genai_error` must cover BOTH
  `genai` shapes: `Web{Adapter,Model}Call` AND the `WebStream` boxing an `HttpError`. Missing the stream one makes
  every streaming failure a `ServerError` (the agent's path).
- **`genai` needs `base_url` ending in `/`**, or `Url::join` drops the last segment (a 404). `build_client` appends it.
- **Process spawn + `child_pid` assignment must be synchronous inside the MANAGER lock** (`spawn_and_track_server`):
  an async spawn orphans llama-servers on rapid provider switching. Keep `wait_for_server_health`'s cleanup, which
  stops the process on timeout or early death.
- **Every local request holds a `LocalLease`** (`on_demand`) to its end, a stream's too, or an idle unload cuts it
  short. Internal stops use `server::stop_server`: the `stop_ai_server` command is the sticky Stop. DETAILS.md § Idle unload.
- **Two install flags both required** (`installed` AND size-verified `model_download_complete`), so a truncated
  download never launches llama-server.
- **`configure_ai` must NOT block** (it freezes startup). It and `start_ai_server` use `tauri::async_runtime::spawn`,
  not `tokio::spawn`: both may run before tokio is ready.
- **Cancellation needs the explicit `cancel_folder_suggestions` command** + `CancellationToken`, never `Channel::send`
  failure: `send` succeeds silently after the JS handler is GC'd, so the backend streams on (billing cloud, pegging
  local compute) past dialog close.
- **A failed suggestion stream ends in `Failed`**, never `Err` (suggestions are optional).

Architecture, flows, and decisions: `DETAILS.md`. Read it before any non-trivial work here.
