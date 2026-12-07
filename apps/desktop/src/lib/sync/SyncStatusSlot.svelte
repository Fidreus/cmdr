<script lang="ts">
    /**
     * The Show row's status slot in the Synchronize folders dialog: a lasting problem first
     * (warning-toned, the session's `notice`), else the walk's progress, the content pass, its
     * "Compare N by content" link, or "Both folders match". A refused row key is no status: the
     * dialog shows it on the row.
     *
     * It takes the row's leftover width and no more, cutting its text with an ellipsis and an
     * overflow tooltip, so the row never wraps and Refresh beside it never moves.
     */
    import LinkButton from '#lib/ui/LinkButton.svelte'
    import Spinner from '#lib/ui/Spinner.svelte'
    import { tooltip } from '#lib/tooltip/tooltip.js'
    import { tString } from '#lib/intl/messages.svelte.js'
    import { formatInteger } from '#lib/intl/number-format.js'
    import type { SyncSide } from '#lib/tauri-commands/sync.js'
    import type { SyncState } from './sync-state.svelte'

    interface Props {
        tool: SyncState
    }

    const { tool }: Props = $props()

    const counts = $derived(tool.counts)
    const differences = $derived(counts === null ? 0 : counts.leftToRight + counts.differs + counts.rightToLeft)

    function walkCount(side: SyncSide): string {
        const progress = tool.walk[side]
        const count = progress === null ? 0 : progress.files + progress.folders
        return tString('sync.walk.side', { count, countText: formatInteger(count) })
    }
</script>

<!-- One line of the slot, cut at its edge, the whole line in its tooltip when cut. -->
{#snippet line(text: string, problem = false)}
    <span class="status-text" class:is-problem={problem} use:tooltip={{ text, overflowOnly: true }}>{text}</span>
{/snippet}

<span class="status type-caption" role="status">
    {#if tool.notice !== null}
        {@render line(tool.notice, true)}
    {:else if tool.phase === 'opening' || tool.phase === 'walking'}
        <Spinner size="sm" />
        {@render line(tString('sync.walk.progress', { leftCount: walkCount('left'), rightCount: walkCount('right') }))}
    {:else if tool.phase === 'comparing'}
        <Spinner size="sm" />
        {#if tool.content !== null}
            {@render line(tString('sync.content.progress', { settledText: formatInteger(tool.content.settled), totalText: formatInteger(tool.content.total) }))}
        {/if}
    {:else if tool.phase === 'ready' && counts !== null && counts.contentPending > 0}
        {@const compareWords = tString('sync.content.compare', { count: counts.contentPending, countText: formatInteger(counts.contentPending) })}
        <span class="status-link" use:tooltip={{ text: compareWords, overflowOnly: true }}>
            <LinkButton onclick={() => { void tool.compareContents() }}>{compareWords}</LinkButton>
        </span>
    {:else if tool.phase === 'ready' && counts !== null && differences === 0 && tool.grid.count > 0}
        {@render line(tString('sync.empty.match'))}
    {/if}
</span>

<style>
    /* The leftover width of the row and no more: a zero basis, so however long its text, the slot
       never wraps the row or pushes Refresh along. */
    .status {
        display: flex;
        align-items: center;
        gap: var(--spacing-xs);
        flex: 1 1 0;
        justify-content: flex-end;
        min-width: 0;
        color: var(--color-text-secondary);
        white-space: nowrap;
        overflow: hidden;
    }

    .status :global(.spinner) {
        flex-shrink: 0;
    }

    .status-text,
    .status-link {
        min-width: 0;
        overflow: hidden;
        text-overflow: ellipsis;
    }

    .status-link {
        display: flex;
    }

    .status-link :global(.link-button) {
        min-width: 0;
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
    }

    .status-text.is-problem {
        color: var(--color-warning-text);
    }
</style>
