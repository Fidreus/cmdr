<script lang="ts">
    import { onDestroy, onMount } from 'svelte'
    import { commands, type SmbDiagnosticsDto, type SmbVolumeRef } from '#lib/ipc/bindings.js'
    import { tooltip } from '#lib/tooltip/tooltip.js'
    import { dependOn } from '#lib/utils/reactivity.js'
    import Checkbox from '#lib/ui/Checkbox.svelte'
    import Select, { type SelectItem } from '#lib/ui/Select.svelte'
    import { formatInteger } from '#lib/intl/number-format.js'
    import { formatByteSize } from '#lib/units/index.js'
    import SmbCard from './SmbCard.svelte'
    import SmbMetric from './SmbMetric.svelte'

    type Loadable = 'idle' | 'loading' | 'ready' | 'error'

    let volumes = $state<SmbVolumeRef[]>([])
    let selectedVolumeId = $state<string | null>(null)
    let diag = $state<SmbDiagnosticsDto | null>(null)
    let loadState: Loadable = $state('idle')
    let errorMessage = $state<string>('')
    let autoRefresh = $state(true)
    let intervalMs = $state(1000)
    let lastPollAt = $state(0)
    let pollHandle: ReturnType<typeof setInterval> | undefined

    onMount(async () => {
        await refreshVolumes()
        startPolling()
    })

    onDestroy(() => { stopPolling(); })

    function startPolling() {
        stopPolling()
        if (!autoRefresh) return
        pollHandle = setInterval(() => void poll(), intervalMs)
    }

    function stopPolling() {
        if (pollHandle) {
            clearInterval(pollHandle)
            pollHandle = undefined
        }
    }

    $effect(() => {
        // Restart polling when the toggle or the interval changes.
        dependOn(autoRefresh, intervalMs)
        startPolling()
    })

    async function refreshVolumes() {
        const next = await commands.listSmbVolumes()
        volumes = next
        if (!selectedVolumeId && next.length > 0) {
            selectedVolumeId = next[0].volume_id
        }
        if (selectedVolumeId && !next.some((v) => v.volume_id === selectedVolumeId)) {
            selectedVolumeId = next[0]?.volume_id ?? null
        }
        await poll()
    }

    async function poll() {
        if (!selectedVolumeId) {
            diag = null
            loadState = 'idle'
            return
        }
        loadState = loadState === 'ready' ? 'ready' : 'loading'
        try {
            const result = await commands.getSmbDiagnostics(selectedVolumeId)
            // tauri-specta wraps Result<T, E> as { status: "ok" | "error", data | error }.
            // The typed binding already narrows this, so the type-cast check is unnecessary.
            if (typeof result === 'object' && 'status' in result) {
                if (result.status === 'ok') {
                    diag = result.data
                    loadState = 'ready'
                    errorMessage = ''
                } else {
                    diag = null
                    loadState = 'error'
                    errorMessage = result.error
                }
            } else {
                // Some specta versions return the value directly on Ok and throw on Err.
                diag = result
                loadState = 'ready'
                errorMessage = ''
            }
        } catch (e) {
            diag = null
            loadState = 'error'
            errorMessage = String(e)
        } finally {
            lastPollAt = Date.now()
        }
    }

    const volumeItems = $derived<SelectItem[]>(
        volumes.map((v) => ({
            value: v.volume_id,
            label: `${v.name} (${v.server})${v.disconnected ? ' — disconnected' : ''}`,
        })),
    )

    const intervalItems: SelectItem[] = [
        { value: '250', label: '250 ms' },
        { value: '500', label: '500 ms' },
        { value: '1000', label: '1 s' },
        { value: '2000', label: '2 s' },
        { value: '5000', label: '5 s' },
    ]

    async function handleVolumeChange(volumeId: string) {
        selectedVolumeId = volumeId || null
        await poll()
    }

    /** Wire counters and negotiated limits, in the user's chosen base. */
    function fmtBytes(n: number): string {
        return formatByteSize(n)
    }

    function fmtNum(n: number): string {
        return formatInteger(n)
    }

    function fmtRtt(ms: number | null | undefined): string {
        if (ms === null || ms === undefined) return '—'
        return `${ms.toFixed(1)} ms`
    }

    function fmtAgo(ts: number): string {
        if (!ts) return ''
        const dt = Date.now() - ts
        if (dt < 1000) return 'just now'
        if (dt < 60000) return `${String(Math.floor(dt / 1000))}s ago`
        return `${String(Math.floor(dt / 60000))}m ago`
    }

    // Tick once a second so "Updated Xs ago" stays fresh between polls.
    let nowTick = $state(0)
    let tickInterval: ReturnType<typeof setInterval> | undefined
    onMount(() => {
        tickInterval = setInterval(() => nowTick++, 1000)
    })
    onDestroy(() => {
        if (tickInterval) clearInterval(tickInterval)
    })
    // Reference nowTick so the $effect recomputes "Updated Xs ago" each tick.
    $effect(() => {
        dependOn(nowTick)
    })
</script>

<section class="debug-section">
    <h2>SMB diagnostics</h2>

    <div class="smb-toolbar">
        <label class="smb-control">
            <span class="smb-control-label">Volume</span>
            {#if volumes.length === 0}
                <span class="smb-empty">No SMB volumes mounted</span>
            {:else}
                <div class="smb-select-wrap">
                    <Select
                        items={volumeItems}
                        value={selectedVolumeId ?? ''}
                        onChange={(v: string) => void handleVolumeChange(v)}
                        ariaLabel="SMB volume"
                    />
                </div>
            {/if}
        </label>
        <div class="smb-control smb-control-inline">
            <Checkbox bind:checked={autoRefresh}>Auto-refresh</Checkbox>
        </div>
        <label class="smb-control smb-control-inline">
            <span>every</span>
            <div class="smb-select-wrap smb-select-narrow">
                <Select
                    items={intervalItems}
                    value={String(intervalMs)}
                    onChange={(v: string) => (intervalMs = Number(v))}
                    disabled={!autoRefresh}
                    ariaLabel="Refresh interval"
                />
            </div>
        </label>
        <button class="index-button" onclick={() => void refreshVolumes()}>Refresh volumes</button>
        <button class="index-button" onclick={() => void poll()}>Snapshot now</button>
        <span class="smb-poll-status type-fine-print">
            {#if loadState === 'loading'}Loading…
            {:else if loadState === 'error'}<span class="smb-poll-err">Error: {errorMessage}</span>
            {:else if loadState === 'ready' && lastPollAt}Updated {fmtAgo(lastPollAt)}
            {:else if loadState === 'idle'}Idle
            {/if}
        </span>
    </div>

    {#if diag}
        {@const p = diag.primary}
        {@const m = p.metrics}
        {@const cm = diag.client.metrics}

        <div class="smb-panel">
            <div class="smb-summary">
                <div class="smb-summary-server">
                    <span class="smb-summary-arrow">→</span>
                    <span class="smb-summary-host">{p.server || '(no host)'}</span>
                    {#if p.disconnected}
                        <span class="smb-badge smb-badge-warn">disconnected</span>
                    {:else}
                        <span class="smb-badge smb-badge-ok">connected</span>
                    {/if}
                </div>
                <div class="smb-summary-line type-caption">
                    {#if p.negotiated}
                        <span class="smb-summary-dialect">{p.negotiated.dialect.replace(/^Smb/, 'SMB ').replace('_', '.').replace('_', '.')}</span>
                        <span class="smb-summary-sep">·</span>
                    {/if}
                    <span>RTT {fmtRtt(p.rtt_estimate_ms)}</span>
                    <span class="smb-summary-sep">·</span>
                    <span
                        class="smb-summary-mode"
                        use:tooltip={{
                            text: p.signing.active
                                ? `Outgoing requests are signed with ${p.signing.algorithm ?? 'unknown'}. Server can detect tampering. Signing is required when the server sets SMB2_NEGOTIATE_SIGNING_REQUIRED — otherwise it activates when the session isn't guest/null.`
                                : 'Signing is off. Either guest session, or the server doesn’t require it.',
                        }}
                    >sig {p.signing.active ? 'on' : 'off'}</span>
                    <span class="smb-summary-sep">·</span>
                    <span
                        class="smb-summary-mode"
                        use:tooltip={{
                            text: p.encryption.active
                                ? `End-to-end SMB encryption with ${p.encryption.cipher ?? 'unknown'}. Each request/response is wrapped in a TRANSFORM_HEADER with an AEAD-authenticated payload. Signing is skipped when encrypting (AEAD handles authentication).`
                                : 'Encryption is off. Activated when the session flag or share flag carries SMB2_SHAREFLAG_ENCRYPT_DATA.',
                        }}
                    >enc {p.encryption.active ? 'on' : 'off'}</span>
                    {#if p.compression.requested || p.compression.negotiated}
                        <span class="smb-summary-sep">·</span>
                        <span class="smb-summary-mode">
                            comp {p.compression.negotiated ? 'on' : 'off'}
                        </span>
                    {/if}
                </div>
            </div>

            <div class="smb-grid">
                <!-- Flow gauges -->
                <SmbCard title="Flow">
                    <SmbMetric label="Credits available" value={fmtNum(p.credits.available)} tip="Credits the server has granted but we haven’t spent yet. Every request consumes credit_charge credits; the server replenishes per response. When this hits zero, new requests block until responses come back." />
                    <SmbMetric label="In flight" value={fmtNum(p.credits.in_flight)} tip="Number of MessageIds currently waiting for a response (waiters.len() in smb2). For a parallel download of 7 files via compound CREATE+READ+CLOSE, this peaks at 7×3 = 21." />
                    <SmbMetric label="Next message id" value={fmtNum(p.credits.next_message_id)} tip="The MessageId the next request will be assigned. Monotonic per connection — resets only on reconnect (a new Connection means a fresh Inner with msg_id 0)." />
                    <SmbMetric label="Send queue" value={fmtNum(p.credits.send_queue_depth)} tip="Frames handed to smb2’s writer task and not yet written to the socket. Steadily non-zero while “Sent” bytes stand still is a stuck send side — the wedge is on our side of the wire, and the server was never asked." />
                    <SmbMetric label="Credit waits" value={fmtNum(m.credit_waits)} tip="Sends that parked because every granted credit was already in flight. A trickle is normal on a saturated pipeline; a flood means the server’s window is small relative to our chunk size, so throughput is bounded by credits rather than the network." />
                    <SmbMetric label="Starvations" value={fmtNum(m.credit_starvations)} tip="Sends that gave up waiting for a grant that never came (Error::CreditStarvation). A subset of credit waits — don’t sum them. Non-zero means the server stopped answering while its socket stayed up." dimmed={m.credit_starvations === 0} />
                </SmbCard>

                <!-- Deadlines and keepalive: the "slow vs. dead" panel -->
                <SmbCard title="Deadlines and keepalive">
                    <SmbMetric label="Probes sent" value={fmtNum(m.keepalive_probes_sent)} tip="SMB2 ECHO probes the keepalive put on the wire. Zero on a healthy busy connection, and that’s correct: probing only starts once the server goes quiet with work outstanding, since responses flowing are already proof of life." />
                    <SmbMetric label="Probes skipped" value={fmtNum(m.keepalive_probes_skipped)} tip="Probe rounds that asked the server nothing (no credit on hand), so they’re evidence of nothing. A steady stream means the window is fully spent whenever the server goes quiet, which leaves the connection without a liveness signal." />
                    <SmbMetric label="Probes unanswered" value={fmtNum(m.keepalive_failures)} tip="Probes that reached the wire and never came back. NOT a death count: a busy NAS drops ECHO probes precisely while it writes. All a dropped probe costs is the deadline extension it would have earned. Watch it next to “Deadline extensions”." />
                    <SmbMetric label="Deadline extensions" value={fmtNum(m.response_deadline_extensions)} tip="Requests that went past the response deadline without being abandoned, because an ECHO had just proven the server alive. Each one is a slow-but-healthy operation the deadline alone would have killed — a large write to a loaded NAS, typically." />
                    <SmbMetric label="Response timeouts" value={fmtNum(m.response_timeouts)} tip="Requests abandoned because the server went silent past the response deadline. The clock measures total silence, not slowness — every interim STATUS_PENDING restarts it — so this is a server that said nothing at all, not one that took its time." dimmed={m.response_timeouts === 0} />
                    <SmbMetric label="Send failures" value={fmtNum(m.send_failures)} tip="Frames the transport refused to write: a send that timed out or errored. Non-zero means the request never reached the server, so nothing about the server follows from it — read this before blaming the NAS." dimmed={m.send_failures === 0} />
                    <SmbMetric label="Scheduling stalls" value={fmtNum(m.scheduling_stalls)} tip="Stretches Cmdr itself spent unscheduled: a laptop sleep, an App Nap, a machine starved by another build. The only number here about us rather than the server — read it first when timeouts or reconnects spike, because silence measured while the app was frozen says nothing about the network." dimmed={m.scheduling_stalls === 0} />
                </SmbCard>

                <!-- smb2's own reconnects (Cmdr runs auto_reconnect: false, so these stay at zero) -->
                <SmbCard title="Session revivals">
                    <SmbMetric label="Attempts" value={fmtNum(m.reconnect_attempts)} tip="Dials smb2 made trying to revive this connection in place. Cmdr runs its own reconnect state machine and sets auto_reconnect: false, so these stay at zero unless that changes." />
                    <SmbMetric label="Succeeded" value={fmtNum(m.reconnects_succeeded)} tip="Revivals that ended with a live, authenticated session on a fresh socket. The after-the-fact answer to “was this link quietly flaky?” — non-zero means a transfer survived something the user never saw." />
                    <SmbMetric label="Failed" value={fmtNum(m.reconnects_failed)} tip="Revivals that ran out of the reconnect policy’s budget, each surfaced to its caller as Error::ReconnectFailed." dimmed={m.reconnects_failed === 0} />
                </SmbCard>

                <!-- Wire traffic -->
                <SmbCard title="Wire traffic">
                    <SmbMetric label="Sent" value={fmtBytes(m.wire_bytes_sent)} tip="Bytes handed to the TCP socket — after any sign/encrypt/compress. The byte count a packet capture would see leaving this client." valueTip={`${fmtNum(m.wire_bytes_sent)} B`} />
                    <SmbMetric label="Received" value={fmtBytes(m.wire_bytes_received)} tip="Bytes read from the TCP socket — before any decrypt/decompress. The byte count a packet capture would see arriving at this client." valueTip={`${fmtNum(m.wire_bytes_received)} B`} />
                </SmbCard>

                <!-- Requests -->
                <SmbCard title="Requests">
                    <SmbMetric label="Sent" value={fmtNum(m.requests_sent)} tip="Every MessageId allocated for a request: negotiate, session-setup, every execute / execute_with_credits / dispatch, plus every sub-op of every execute_compound. (CANCEL reuses an existing id and isn’t counted here.)" />
                    <SmbMetric label="Compound chains" value={fmtNum(m.compound_requests_sent)} tip="Number of execute_compound() calls — the chains themselves, not the sub-ops inside (those tick &quot;Sent&quot;). A 3-op compound is 1 chain + 3 sent." />
                    <SmbMetric label="Returned err" value={fmtNum(m.requests_returned_err)} tip="execute/execute_compound returned an outer Err to a caller that polled to completion. Per-call, not per-sub-op. Caller-drop is captured separately as &quot;Late (drop)&quot; below." />
                    <SmbMetric label="Explicit cancels" value={fmtNum(m.explicit_cancels_sent)} tip="send_cancel() invocations. Cancellation-by-drop (the spawn/abort pattern) is invisible to the wire and counted under &quot;Late (drop)&quot; below instead." />
                </SmbCard>

                <!-- Responses -->
                <SmbCard title="Responses">
                    <SmbMetric label="Routed ok" value={fmtNum(m.responses_routed_ok)} tip="Sub-frame found the waiter in the map and delivered Ok(frame). The happy path." />
                    <SmbMetric label="Wire err" value={fmtNum(m.responses_routed_err)} tip="Sub-frame routed Err(_) to the waiter. Today the only sources are signature_failures + session_expired_events (shown under &quot;Errors&quot; below). The connection survives — only the failed op sees Err." />
                    <SmbMetric label="Late (caller dropped)" value={fmtNum(m.responses_late_after_drop)} tip="Response arrived but the caller’s future had been dropped (typical for tokio::spawn + abort()). Credits are still applied so throughput isn’t starved. Should match the cancel-by-drop pattern’s frequency." />
                    <SmbMetric label="Stray" value={fmtNum(m.responses_stray)} tip="Server sent a frame for a MessageId we never allocated. Should be near-zero in normal operation. Non-zero means a buggy server or a send-error cleanup race." />
                </SmbCard>

                <!-- Protocol events -->
                <SmbCard title="Protocol events">
                    <SmbMetric label="STATUS_PENDING" value={fmtNum(m.status_pending_loops)} tip="Interim STATUS_PENDING sub-frames the receiver kept the waiter alive on. CHANGE_NOTIFY long-polls and slow IOCTLs typically tick this. Each interim carries fresh credits." />
                    <SmbMetric label="Unsolicited" value={fmtNum(m.unsolicited_notifications_received)} tip="Sub-frames with MessageId::UNSOLICITED (0xFFFF…). Today these are oplock breaks; the spec reserves the magic id for future server-initiated notifications (lease breaks, etc.). We log + skip." />
                </SmbCard>

                <!-- Errors -->
                <SmbCard title="Errors">
                    <SmbMetric label="Signature" value={fmtNum(m.signature_failures)} tip="Signature verification failed on an inbound frame. The error is routed to the matching waiter; the connection continues. A non-zero count usually means a key-derivation bug, message corruption, or a server that signed with a different algorithm than we expect." dimmed={m.signature_failures === 0} />
                    <SmbMetric label="Decrypt" value={fmtNum(m.decrypt_failures)} tip="AES-GCM/CCM auth-tag mismatch, missing key, or malformed TRANSFORM_HEADER. Tears down the connection — every pending waiter gets Err(Disconnected). Counted once before the fan-out; survives teardown." dimmed={m.decrypt_failures === 0} />
                    <SmbMetric label="Decompress" value={fmtNum(m.decompress_failures)} tip="LZ4 decompression failed on a COMPRESSION_HEADER frame. Same teardown behaviour as decrypt failures." dimmed={m.decompress_failures === 0} />
                    <SmbMetric label="Malformed" value={fmtNum(m.malformed_frames)} tip="Compound split failure or sub-frame header parse failure. Connection tears down. Should be 0 against compliant servers." dimmed={m.malformed_frames === 0} />
                    <SmbMetric label="Session expired" value={fmtNum(m.session_expired_events)} tip="STATUS_NETWORK_SESSION_EXPIRED sub-frames. Counted per sub-frame, not per session event — a compound of N expired sub-ops ticks N times. For the event signal &quot;did we reconnect&quot;, see Client → Reconnects below." dimmed={m.session_expired_events === 0} />
                </SmbCard>

                <!-- Session -->
                {#if p.session}
                    <SmbCard title="Session">
                        <SmbMetric label="Session id" value={`0x${p.session.session_id_hex}`} />
                        <SmbMetric label="Should sign" value={p.session.should_sign ? 'yes' : 'no'} />
                        <SmbMetric label="Should encrypt" value={p.session.should_encrypt ? 'yes' : 'no'} />
                        <SmbMetric label="Algorithm" value={p.session.signing_algorithm} />
                    </SmbCard>
                {/if}

                <!-- Negotiated -->
                {#if p.negotiated}
                    {@const n = p.negotiated}
                    <SmbCard title="Negotiated">
                        <SmbMetric label="Max read" value={fmtBytes(n.max_read_size)} />
                        <SmbMetric label="Max write" value={fmtBytes(n.max_write_size)} />
                        <SmbMetric label="Max transact" value={fmtBytes(n.max_transact_size)} />
                        <SmbMetric label="Signing" value={n.signing_algorithm} tip="The algorithm this connection signs with. SMB 2.x uses HMAC-SHA256 and SMB 3.0/3.0.2 AES-CMAC; on SMB 3.1.1 the server picks from what Cmdr offers in SMB2_SIGNING_CAPABILITIES (AES-GMAC, AES-CMAC, or HMAC-SHA256)." />
                        <SmbMetric label="Cipher" value={n.cipher ?? 'none'} />
                        <SmbMetric label="Server GUID" value={n.server_guid_hex} valueTip={n.server_guid_hex} truncate />
                    </SmbCard>
                {/if}
            </div>

            <!-- Client + DFS -->
            <div class="smb-grid">
                <SmbCard title="Client">
                    <SmbMetric label="Reconnects" value={fmtNum(cm.reconnects)} tip="SmbClient::reconnect() invocations across the client’s lifetime. Survives reconnect (per-connection counters reset, this one doesn’t)." />
                    <SmbMetric label="DFS referrals resolved" value={fmtNum(cm.dfs_referrals_resolved)} tip="Cache misses that resulted in a DFS_GET_REFERRALS IOCTL to the server." />
                    <SmbMetric label="DFS cache hits" value={fmtNum(cm.dfs_cache_hits)} tip="Cache hits served from the in-process DFS referral cache (no server round-trip)." />
                    <SmbMetric label="Auto-reconnect" value={diag.client.auto_reconnect ? 'on' : 'off'} />
                    <SmbMetric label="DFS" value={diag.client.dfs_enabled ? 'enabled' : 'disabled'} />
                </SmbCard>

                {#if diag.dfs_cache.length > 0}
                    <SmbCard wide title={`DFS cache (${String(diag.dfs_cache.length)})`}>
                        <ul class="smb-list">
                            {#each diag.dfs_cache as entry (entry.path_prefix)}
                                <li>
                                    <span class="smb-mono">{entry.path_prefix}</span>
                                    <span class="type-fine-print"
                                        >{entry.target_count} target{entry.target_count === 1 ? '' : 's'}
                                        ·
                                        {#if entry.expires_in_ms === null}
                                            <span class="smb-expired">expired</span>
                                        {:else}
                                            expires in {(entry.expires_in_ms / 1000).toFixed(0)} s
                                        {/if}
                                    </span>
                                </li>
                            {/each}
                        </ul>
                    </SmbCard>
                {/if}
            </div>

            <!-- DFS extra connections -->
            {#if diag.extra_connections.length > 0}
                <div class="smb-extras-title type-group-heading">DFS extra connections ({diag.extra_connections.length})</div>
                <div class="smb-grid">
                    {#each diag.extra_connections as extra (extra.server)}
                        <SmbCard title={`↳ ${extra.server}`}>
                            <SmbMetric label="Credits" value={`${fmtNum(extra.credits.available)} avail · ${fmtNum(extra.credits.in_flight)} in flight`} />
                            <SmbMetric label="Requests sent" value={fmtNum(extra.metrics.requests_sent)} />
                            <SmbMetric label="Routed ok" value={fmtNum(extra.metrics.responses_routed_ok)} />
                            <SmbMetric label="Wire bytes" value={`↑${fmtBytes(extra.metrics.wire_bytes_sent)} · ↓${fmtBytes(extra.metrics.wire_bytes_received)}`} />
                        </SmbCard>
                    {/each}
                </div>
            {/if}
        </div>
    {:else if loadState === 'error'}
        <div class="smb-panel smb-panel-empty type-hint">
            <p>{errorMessage}</p>
            <p class="smb-empty-hint type-fine-print">Pick a different volume above, or open an SMB share first.</p>
        </div>
    {:else if loadState === 'idle' && volumes.length === 0}
        <div class="smb-panel smb-panel-empty type-hint">
            <p>No SMB volumes are mounted right now.</p>
            <p class="smb-empty-hint type-fine-print">Open one in the main window — this dashboard will pick it up on the next refresh.</p>
        </div>
    {:else}
        <div class="smb-panel smb-panel-empty type-hint">
            <p>Loading…</p>
        </div>
    {/if}
</section>

<style>
    /* stylelint-disable declaration-property-value-disallowed-list -- Dev utility panel */

    .smb-toolbar {
        display: flex;
        flex-wrap: wrap;
        align-items: center;
        gap: 12px;
        margin-bottom: 12px;
        font-size: var(--font-size-sm); /* allowed-typography: debug window panel: dense dev one-off */
    }

    .smb-control {
        display: inline-flex;
        align-items: center;
        gap: 6px;
        color: var(--color-text-secondary);
    }

    .smb-control-inline {
        gap: 4px;
    }

    .smb-control-label {
        color: var(--color-text-tertiary);
    }

    .smb-select-wrap {
        display: inline-flex;
        min-width: 160px;
    }

    .smb-select-narrow {
        min-width: 90px;
    }

    .smb-empty {
        color: var(--color-text-tertiary);
        font-style: italic;
    }

    .smb-poll-status {
        margin-left: auto;
    }

    .smb-poll-err {
        color: var(--color-text-secondary);
    }

    .smb-panel {
        display: flex;
        flex-direction: column;
        gap: 12px;
    }

    .smb-panel-empty {
        padding: 16px;
        background: var(--color-bg-secondary);
        border-radius: var(--radius-md);
    }

    .smb-empty-hint {
        margin: 6px 0 0;
    }

    .smb-summary {
        background: var(--color-bg-secondary);
        border-radius: var(--radius-md);
        padding: 10px 12px;
        display: flex;
        flex-direction: column;
        gap: 4px;
    }

    .smb-summary-server {
        display: flex;
        align-items: center;
        gap: 8px;
        font-size: var(--font-size-md); /* allowed-typography: debug window panel: dense dev one-off */
        color: var(--color-text-primary); /* allowed-typography: debug window panel: dense dev one-off */
    }

    .smb-summary-arrow {
        color: var(--color-text-tertiary);
    }

    .smb-summary-host {
        font-weight: var(--font-weight-semibold);
    }

    .smb-summary-line {
        display: flex;
        gap: 6px;
        align-items: baseline;
        flex-wrap: wrap;
    }

    .smb-summary-sep {
        color: var(--color-text-tertiary);
    }

    .smb-summary-dialect {
        font-weight: var(--font-weight-semibold);
        color: var(--color-text-primary);
    }

    .smb-summary-mode {
        font-family: var(--font-mono);
        cursor: help;
    }

    .smb-badge {
        font-size: var(--font-size-xs); /* allowed-typography: debug window panel: dense dev one-off */
        padding: 1px 6px;
        border-radius: var(--radius-sm);
        font-weight: var(--font-weight-semibold); /* allowed-typography: debug window panel: dense dev one-off */
        text-transform: uppercase;
        letter-spacing: 0.5px;
    }

    .smb-badge-ok {
        background: var(--color-bg-tertiary);
        color: var(--color-text-secondary);
    }

    .smb-badge-warn {
        background: var(--color-bg-tertiary);
        color: var(--color-text-primary);
        outline: 1px solid var(--color-border-strong);
    }

    .smb-grid {
        display: grid;
        grid-template-columns: repeat(auto-fit, minmax(220px, 1fr));
        gap: 8px;
    }

    .smb-extras-title {
        text-transform: uppercase;
        letter-spacing: 0.5px;
        margin-top: 6px;
    }

    .smb-list {
        list-style: none;
        margin: 0;
        padding: 0;
        font-size: var(--font-size-sm); /* allowed-typography: debug window panel: dense dev one-off */
        display: flex;
        flex-direction: column;
        gap: 4px;
    }

    .smb-list li {
        display: flex;
        align-items: baseline;
        justify-content: space-between;
        gap: 8px;
    }

    .smb-mono {
        font-family: var(--font-mono);
        color: var(--color-text-secondary);
    }

    .smb-expired {
        color: var(--color-text-primary);
        font-style: italic;
    }
</style>
