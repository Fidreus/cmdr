<script lang="ts">
    /**
     * Asks what to do about a new version the license doesn't include. Opens once per version, from a background check
     * too, so the keyboard waits until nobody types (`opensOnItsOwn`), nothing is preselected, and Return presses
     * nothing: a stray key must not choose.
     */
    import ModalDialog from '#lib/ui/ModalDialog.svelte'
    import Button from '#lib/ui/Button.svelte'
    import { tString } from '#lib/intl/messages.svelte.js'
    import { formatLastDay } from '#lib/settings/sections/license-section-utils.js'
    import type { UpdateChoice as Choice } from '#lib/tauri-commands/index.js'
    import UpdateChoice from './UpdateChoice.svelte'
    import RenewOffer from './RenewOffer.svelte'

    interface Props {
        /** The new version. */
        version: string
        /** The last UTC day of the license's updates, `YYYY-MM-DD`. */
        lastDay: string
        managed: boolean
        onChoose: (choice: Choice) => void
        onClose: () => void
    }

    const { version, lastDay, managed, onChoose, onClose }: Props = $props()

    let choice = $state<Choice | null>(null)

    function pick(picked: Choice) {
        choice = picked
    }

    function handleContinue() {
        if (choice !== null) onChoose(choice)
    }
</script>

<ModalDialog
    titleId="update-choice-title"
    blur
    opensOnItsOwn
    dialogId="update-choice"
    onclose={onClose}
    containerStyle="min-width: 440px; max-width: 520px"
>
    {#snippet title()}{tString('licensing.updates.questionTitle')}{/snippet}

    <div class="dialog-body">
        <p>{tString('licensing.updates.questionIntro', { version, date: formatLastDay(lastDay) })}</p>
        <UpdateChoice
            {choice}
            coversRunningVersion
            {managed}
            ariaLabel={tString('licensing.updates.questionTitle')}
            onChoose={pick}
        />
        <RenewOffer {managed} coversRunningVersion />
        <p class="quiet">{tString('licensing.updates.changeLater')}</p>
    </div>

    {#snippet footer()}
        <Button variant="secondary" onclick={onClose}>{tString('licensing.updates.later')}</Button>
        <Button variant="primary" onclick={handleContinue} disabled={choice === null}
            >{tString('licensing.dialog.continue')}</Button
        >
    {/snippet}
</ModalDialog>

<style>
    .dialog-body {
        display: flex;
        flex-direction: column;
        gap: var(--spacing-md);
        line-height: var(--font-line-height-prose);
    }

    p {
        margin: 0;
    }

    .quiet {
        color: var(--color-text-secondary);
    }
</style>
