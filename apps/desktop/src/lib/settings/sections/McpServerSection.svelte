<script lang="ts">
    import SettingsSection from '../components/SettingsSection.svelte'
    import CodeText from '../components/CodeText.svelte'
    import SettingRow from '../components/SettingRow.svelte'
    import SettingSwitch from '../components/SettingSwitch.svelte'
    import SettingNumberInput from '../components/SettingNumberInput.svelte'
    import Button from '#lib/ui/Button.svelte'
    import SectionCard from '#lib/ui/SectionCard.svelte'
    import { getSetting, getSettingDefinition, setSetting, onSpecificSettingChange } from '#lib/settings/index.js'
    import {
        checkPortAvailable,
        findAvailablePort,
        setAgentsEnabled,
        setMcpEnabled,
        setMcpPort,
        getAgentSocketListening,
        getMcpRunning,
        getMcpPort,
        type McpServerOutcome,
    } from '#lib/tauri-commands/index.js'
    import { createShouldShow, anyVisible } from '#lib/settings/settings-search.js'
    import { hasCapability } from '#lib/platform/index.js'
    import { getAppLogger } from '#lib/logging/logger.js'
    import { onMount } from 'svelte'
    import { tString } from '#lib/intl/messages.svelte.js'

    interface Props {
        searchQuery: string
    }

    const { searchQuery }: Props = $props()
    const log = getAppLogger('mcp-settings')

    const shouldShow = $derived(createShouldShow(searchQuery))
    const cardVisible = $derived(
        anyVisible(shouldShow, 'agents.enabled', 'developer.mcpEnabled', 'developer.mcpPort'),
    )

    const defaultDef = { label: '', description: '' }
    const agentsEnabledDef = getSettingDefinition('agents.enabled') ?? defaultDef
    const mcpEnabledDef = getSettingDefinition('developer.mcpEnabled') ?? defaultDef
    const mcpPortDef = getSettingDefinition('developer.mcpPort') ?? defaultDef

    /** Debug and E2E builds serve HTTP on a port too; release builds only the agent socket. */
    const httpDoor = hasCapability('mcpHttpDoor')
    /** The agent socket listens: `cmdr mcp` can reach this Cmdr. */
    let agentsListening = $state(false)
    /** The HTTP door runs. */
    let serverRunning = $state(false)
    /** The port the running server is actually bound to (may differ from the setting during changes) */
    let runningPort = $state<number | null>(null)
    let serverError = $state<string | null>(null)
    /** Warning shown when the server was stopped due to a port change failure */
    let serverWarning = $state<string | null>(null)
    let portStatus = $state<'checking' | 'available' | 'unavailable' | null>(null)
    let suggestedPort = $state<number | null>(null)
    let portDebounceTimer: ReturnType<typeof setTimeout> | undefined

    // Serialize all MCP operations so rapid toggling can't cause inconsistent state
    let operationQueue = Promise.resolve()

    function enqueue(fn: () => Promise<void>): void {
        operationQueue = operationQueue.then(fn, fn)
    }

    /** Sync the running state and port from the backend (display only: the stored switch is never touched). */
    async function syncState(): Promise<void> {
        const running = await getMcpRunning()
        serverRunning = running
        if (running) {
            runningPort = (await getMcpPort()) ?? getSetting('developer.mcpPort')
        } else {
            runningPort = null
        }
        // Never mirror `running` into `developer.mcpEnabled`: an environment-forced or default-on
        // door isn't the person's choice, and a stored value would outlive it.
    }

    onMount(() => {
        void syncState()
        void getAgentSocketListening().then((listening) => {
            agentsListening = listening
        })

        const unsubAgents = onSpecificSettingChange('agents.enabled', (value) => {
            enqueue(() => applyAgentsEnabled(value))
        })
        const unsubEnabled = onSpecificSettingChange('developer.mcpEnabled', (value) => {
            // Ignore echoes from our own syncState calls (sync + cross-window).
            // A real user toggle always changes the value away from the current server state.
            if (value === serverRunning) return
            enqueue(() => applyMcpEnabled(value))
        })
        const unsubPort = onSpecificSettingChange('developer.mcpPort', () => {
            debounceMcpPortChange()
        })
        return () => {
            unsubAgents()
            unsubEnabled()
            unsubPort()
            clearTimeout(portDebounceTimer)
        }
    })

    /**
     * Reflect a server lifecycle outcome in local UI state. A `portInUse` outcome means the
     * backend left the server as it was (zero disruption) and we surface the in-use notice
     * plus a suggested alternative — the same affordance the server-off preview offers.
     * `running` / `stopped` are picked up by the subsequent `syncState()`.
     */
    async function applyOutcome(outcome: McpServerOutcome): Promise<void> {
        if (outcome.kind === 'portInUse') {
            portStatus = 'unavailable'
            suggestedPort = await findAvailablePort(outcome.requested)
        }
    }

    /** The switch moved: the backend starts or stops the agent socket, and says whether it listens. */
    async function applyAgentsEnabled(enabled: boolean): Promise<void> {
        serverError = null
        try {
            agentsListening = await setAgentsEnabled(enabled)
        } catch (error: unknown) {
            const message = error instanceof Error ? error.message : String(error)
            log.error('Failed to switch agent access: {error}', { error: message })
            serverError = message
            agentsListening = await getAgentSocketListening()
        }
    }

    async function applyMcpEnabled(enabled: boolean): Promise<void> {
        serverError = null
        serverWarning = null
        portStatus = null
        suggestedPort = null
        const port = getSetting('developer.mcpPort')
        try {
            const outcome = await setMcpEnabled(enabled, port)
            await applyOutcome(outcome)
        } catch (error: unknown) {
            const message = error instanceof Error ? error.message : String(error)
            log.error('Failed to toggle MCP server: {error}', { error: message })
            serverError = message
        }
        await syncState()
    }

    function debounceMcpPortChange(): void {
        // While debouncing, clear stale status so "Server is running on port X" doesn't show the old port
        portStatus = null
        suggestedPort = null
        clearTimeout(portDebounceTimer)
        portDebounceTimer = setTimeout(() => {
            enqueue(() => applyMcpPort())
        }, 800)
    }

    async function applyMcpPort(): Promise<void> {
        const port = getSetting('developer.mcpPort')
        serverError = null
        serverWarning = null
        portStatus = null
        suggestedPort = null

        // Check actual backend state, not the possibly-stale local flag
        const wasRunning = await getMcpRunning()

        if (wasRunning) {
            // Server is running: rebind to the new port (zero-downtime; a busy port leaves
            // the server on its current port and reports portInUse).
            try {
                const outcome = await setMcpPort(port)
                await applyOutcome(outcome)
            } catch (error: unknown) {
                const message = error instanceof Error ? error.message : String(error)
                log.error('Failed to change MCP port: {error}', { error: message })
                serverError = message
            }
            await syncState()
            return
        }

        // Server is off: just check availability
        await checkPort()
    }

    async function checkPort(): Promise<void> {
        const port = getSetting('developer.mcpPort')

        // Port 0 means "ephemeral" — there's nothing to check, the kernel always finds one.
        if (port === 0) {
            portStatus = null
            return
        }
        // The port we're already bound to reads as "in use" to a fresh probe (we hold it).
        // That's not a conflict, so report it available instead of suggesting a move.
        if (serverRunning && runningPort === port) {
            portStatus = 'available'
            return
        }

        portStatus = 'checking'
        suggestedPort = null

        try {
            const available = await checkPortAvailable(port)
            portStatus = available ? 'available' : 'unavailable'

            if (!available) {
                suggestedPort = await findAvailablePort(port)
            }
        } catch {
            portStatus = null
        }
    }

    function useSuggestedPort(): void {
        if (suggestedPort) {
            setSetting('developer.mcpPort', suggestedPort)
            portStatus = null
            suggestedPort = null
        }
    }
</script>

<SettingsSection title={tString('settings.section.mcpServer')}>
    {#if cardVisible}
        <SectionCard>
            {#if shouldShow('agents.enabled')}
                <SettingRow
                    id="agents.enabled"
                    label={agentsEnabledDef.label}
                    description={agentsEnabledDef.description}
                    {searchQuery}
                >
                    <SettingSwitch id="agents.enabled" />
                </SettingRow>
            {/if}

            {#if shouldShow('developer.mcpEnabled')}
                <SettingRow
                    id="developer.mcpEnabled"
                    label={mcpEnabledDef.label}
                    description={mcpEnabledDef.description}
                    {searchQuery}
                >
                    <SettingSwitch id="developer.mcpEnabled" />
                </SettingRow>
            {/if}

            {#if httpDoor && shouldShow('developer.mcpPort')}
                <SettingRow
                    id="developer.mcpPort"
                    label={mcpPortDef.label}
                    description={mcpPortDef.description}
                    {searchQuery}
                >
                    <div class="port-setting">
                        <SettingNumberInput id="developer.mcpPort" />
                        <Button variant="secondary" size="mini" onclick={checkPort}
                            >{tString('settings.mcp.checkPort')}</Button
                        >
                    </div>
                </SettingRow>
            {/if}

            {#if serverError}
                <div class="port-status unavailable">{serverError}</div>
            {:else}
                {#if serverWarning}
                    <div class="port-status warning">{serverWarning}</div>
                {/if}
                {#if agentsListening}
                    <div class="port-status active"><CodeText text={tString('settings.mcp.listeningForAgents')} /></div>
                {/if}
                {#if serverRunning && runningPort}
                    <div class="port-status active">
                        {tString('settings.mcp.runningOnPort', { runningPort })}
                        {#if getSetting('developer.mcpPort') === 0}
                            {tString('settings.mcp.ephemeral')}
                        {:else if runningPort !== getSetting('developer.mcpPort') && portStatus !== 'unavailable'}
                            {tString('settings.mcp.portInUseFallback', { port: getSetting('developer.mcpPort') })}
                        {/if}
                    </div>
                {/if}
                <!-- The availability notice coexists with the running line: a failed port change
                     (portInUse) shows both "running on the old port" and "the new one is busy". -->
                {#if portStatus === 'checking'}
                    <div class="port-status checking">{tString('settings.mcp.checkingPort')}</div>
                {:else if portStatus === 'available' && !serverRunning}
                    <div class="port-status available">
                        {tString('settings.mcp.portAvailable', { port: getSetting('developer.mcpPort') })}
                    </div>
                {:else if portStatus === 'unavailable'}
                    <div class="port-status unavailable">
                        {#if serverRunning && runningPort}
                            {tString('settings.mcp.portInUseStillRunning', {
                                port: getSetting('developer.mcpPort'),
                                runningPort,
                            })}
                        {:else}
                            {tString('settings.mcp.portInUse', { port: getSetting('developer.mcpPort') })}
                        {/if}
                        {#if suggestedPort}
                            <Button variant="primary" size="mini" onclick={useSuggestedPort}>
                                {tString('settings.mcp.usePortInstead', { suggestedPort })}
                            </Button>
                        {/if}
                    </div>
                {/if}
            {/if}
        </SectionCard>
    {/if}
</SettingsSection>

<style>
    .port-setting {
        display: flex;
        align-items: center;
        gap: var(--spacing-sm);
    }

    /* The status line belongs to the Port row above it, so no rule between them. */
    :global(.setting-row):has(+ .port-status) {
        border-bottom: none;
    }

    .port-status {
        padding: var(--spacing-xs) var(--spacing-sm);
        border-radius: var(--radius-sm);
        margin-top: var(--spacing-xs);
    }

    .port-status.checking {
        background: var(--color-bg-secondary);
        color: var(--color-text-tertiary);
    }

    .port-status.available,
    .port-status.active {
        background: color-mix(in srgb, var(--color-allow) 7%, transparent);
        color: var(--color-allow);
    }

    .port-status.warning {
        background: color-mix(in srgb, var(--color-warning) 7%, transparent);
        color: var(--color-warning-text);
    }

    .port-status.unavailable {
        background: color-mix(in srgb, var(--color-error) 7%, transparent);
        color: var(--color-error-text);
        display: flex;
        align-items: center;
        gap: var(--spacing-sm);
    }
</style>
