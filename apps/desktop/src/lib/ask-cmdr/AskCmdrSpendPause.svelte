<!--
  The card a running answer shows when its estimated spend passed the user's threshold (Settings
  › AI › Ask Cmdr): what it has used so far, Keep going or Stop, and a quieter link to the threshold's
  own row in Settings. The turn waits between rounds until the user answers, and the link doesn't
  answer it. The figure is the same estimate the cost footer shows: list prices, with cached tokens
  counted at their lower rate, which the note under it says. A model with no price gets no figure (`null`):
  the backend checks in on an assumption, so the card says the answer MAY have passed the limit, and why.
-->
<script lang="ts">
    import Icon from '#lib/ui/Icon.svelte'
    import Button from '#lib/ui/Button.svelte'
    import LinkButton from '#lib/ui/LinkButton.svelte'
    import { tString } from '#lib/intl/messages.svelte.js'
    import { getAppLogger } from '#lib/logging/logger.js'
    import { openSettingsWindow, settingAnchorId } from '#lib/settings/settings-window.js'
    import { formatUsdMicros } from './ask-cmdr-cost'

    interface Props {
        /** `null` when the model has no price. */
        costMicros: number | null
        onKeepGoing: () => void
        onStop: () => void
    }
    const { costMicros, onKeepGoing, onStop }: Props = $props()

    const question = $derived(
        costMicros === null
            ? tString('askCmdr.spendPause.questionNoPrice')
            : tString('askCmdr.spendPause.question', { cost: formatUsdMicros(costMicros) }),
    )
    const note = $derived(
        costMicros === null ? tString('askCmdr.spendPause.noPriceNote') : tString('askCmdr.spendPause.estimateNote'),
    )

    const log = getAppLogger('askCmdr')

    function openThresholdSetting(): void {
        // The section path is `askCmdr.spendPause`'s registered home, asserted in `settings-registry.test.ts`.
        openSettingsWindow('ask-cmdr-spend-pause', ['AI', 'Ask Cmdr'], settingAnchorId('askCmdr.spendPause')).catch(
            (e: unknown) => {
                log.warn('opening the spend check-in setting failed: {error}', { error: e })
            },
        )
    }
</script>

<div class="spend-pause type-caption" role="group" aria-label={question}>
    <Icon name="circle-pause" size={14} aria-hidden="true" />
    <div class="stack">
        <span role="status">{question}</span>
        <span class="note type-fine-print">{note}</span>
        <div class="actions">
            <Button size="mini" variant="primary" onclick={onKeepGoing}>{tString('askCmdr.spendPause.keepGoing')}</Button>
            <Button size="mini" variant="secondary" onclick={onStop}>{tString('askCmdr.spendPause.stop')}</Button>
            <LinkButton onclick={openThresholdSetting}>{tString('askCmdr.spendPause.adjust')}</LinkButton>
        </div>
    </div>
</div>

<style>
    .spend-pause {
        display: flex;
        align-items: flex-start;
        gap: var(--spacing-xs);
        padding: var(--spacing-xs) var(--spacing-sm);
        background: var(--color-bg-tertiary);
        border-radius: var(--radius-md);
    }

    .spend-pause > :global(svg) {
        flex-shrink: 0;
        margin-top: var(--spacing-xxs);
    }

    .stack {
        display: flex;
        flex-direction: column;
        gap: var(--spacing-xxs);
        min-width: 0;
    }

    /* Wraps: the rail is narrow, and the link's words run long in some languages. */
    .actions {
        display: flex;
        flex-wrap: wrap;
        align-items: center;
        gap: var(--spacing-xs) var(--spacing-sm);
        margin-top: var(--spacing-xxs);
    }
</style>
