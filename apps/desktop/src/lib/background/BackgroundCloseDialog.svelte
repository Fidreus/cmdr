<script lang="ts">
    /**
     * "Cmdr keeps running in the menu bar": the one-time sheet the first time the main window
     * closes while Cmdr stays running: background mode on, or agents switched on (`agents.enabled`), so
     * some people won't expect the window to go and the process to stay. A toast can't say it:
     * its window is closing. Later closes are silent.
     *
     * Prop-driven and inert: it renders and calls back (`background-close.svelte.ts` answers).
     */
    import ModalDialog from '#lib/ui/ModalDialog.svelte'
    import Button from '#lib/ui/Button.svelte'
    import { tString } from '#lib/intl/messages.svelte.js'

    interface Props {
        /** "Got it", and what Escape and the × do: the window closes, Cmdr keeps running. */
        onKeepRunning: () => void
        /** "Quit Cmdr". */
        onQuit: () => void
        /** Agents are the reason Cmdr stays (background mode is off): the body says so. */
        forAgents?: boolean
    }

    const { onKeepRunning, onQuit, forAgents = false }: Props = $props()
</script>

<ModalDialog
    titleId="background-close-title"
    ariaDescribedby="background-close-body"
    role="alertdialog"
    dialogId="background-close"
    topmost
    onclose={onKeepRunning}
    containerStyle="width: 440px"
>
    {#snippet title()}{tString('main.backgroundClose.title')}{/snippet}

    <p id="background-close-body" class="body type-description">{tString(forAgents ? 'main.backgroundClose.bodyAgents' : 'main.backgroundClose.body')}</p>

    {#snippet footer()}
        <Button variant="secondary" onclick={onQuit}>{tString('main.backgroundClose.quit')}</Button>
        <!-- The default button: Return presses it (`ModalDialog`). -->
        <Button variant="primary" isDefault onclick={onKeepRunning}>{tString('main.backgroundClose.gotIt')}</Button>
    {/snippet}
</ModalDialog>

<style>
    .body {
        margin: 0;
        line-height: var(--font-line-height-prose);
    }
</style>
