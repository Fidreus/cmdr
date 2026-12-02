<script lang="ts">
    /**
     * One quiet line at the top of the Servers list while networking is off, saying why no
     * nearby server shows and linking to the "Enable networking" switch. Self-gating (the
     * pane's kind plus the live setting), so `FilePane` renders it unconditionally, beside
     * `AdbHint`, whose look it shares. The footer's count still says "networking is off"
     * too (`list-kind-words.ts`); this line is the one that says how to turn it back on.
     *
     * ❌ No ×: it's state, not an offer, and it goes away by itself once networking is on.
     */
    import type { Snippet } from 'svelte'
    import Icon from '#lib/ui/Icon.svelte'
    import LinkButton from '#lib/ui/LinkButton.svelte'
    import Trans from '#lib/intl/Trans.svelte'
    import { getNetworkEnabled } from '#lib/settings/reactive-settings.svelte.js'
    import { openSettingsWindow, settingAnchorId } from '#lib/settings/settings-window.js'
    import { getAppLogger } from '#lib/logging/logger.js'
    import type { VolumeKind } from '../volume/volume-capabilities'

    interface Props {
        /** The pane's kind: the line shows on the Servers list (`network`) only. */
        kind: VolumeKind
    }

    const { kind }: Props = $props()

    const log = getAppLogger('fileExplorer')

    const visible = $derived(kind === 'network' && !getNetworkEnabled())

    async function openNetworkSetting(): Promise<void> {
        try {
            await openSettingsWindow(
                'servers-network-off-note',
                ['File systems', 'SMB/Network shares'],
                settingAnchorId('network.enabled'),
            )
        } catch (err) {
            log.warn('Failed to open Settings from the Servers list networking-off line: {err}', { err })
        }
    }
</script>

{#snippet settingsLink(children: Snippet)}<LinkButton onclick={() => void openNetworkSetting()}
        >{@render children()}</LinkButton
    >{/snippet}

{#if visible}
    <div class="network-off-note" data-network-off-note>
        <span class="note-icon"><Icon name="info" size={13} aria-hidden="true" /></span>
        <span class="note-text">
            <Trans key="fileExplorer.network.servers.networkOffNote" snippets={{ settingsLink }} />
        </span>
    </div>
{/if}

<style>
    /* Matches `AdbHint`: between the breadcrumb and the list, at a secondary label's weight. */
    .network-off-note {
        display: flex;
        align-items: center;
        gap: var(--spacing-xs);
        padding: var(--spacing-xs) var(--spacing-sm);
        font-size: var(--font-size-xs);
        color: var(--color-text-secondary);
        background-color: var(--color-bg-secondary);
        border-bottom: 1px solid var(--color-border);
    }

    .note-icon {
        display: inline-flex;
        align-items: center;
        color: var(--color-text-tertiary);
    }

    .note-text {
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
    }
</style>
