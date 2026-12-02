<script lang="ts">
    /**
     * One-time INFO toast shown the first time a double-click on the pane
     * background navigates to the parent folder. Explains what happened and
     * lets the user keep the behavior ("I like it", primary) or turn it off
     * ("Never do this again", which flips
     * `behavior.doubleClickPaneNavigatesToParent` to false and live-applies).
     *
     * The pane sets `behavior.doubleClickOnPaneNotificationSeen` to true when it
     * raises this toast, so it only ever appears once.
     */
    import { dismissToast } from '#lib/ui/toast/index.js'
    import Button from '#lib/ui/Button.svelte'
    import ToastActions from '#lib/ui/toast/ToastActions.svelte'
    import { setSetting } from '#lib/settings/index.js'
    import { tString } from '#lib/intl/messages.svelte.js'

    interface Props {
        toastId: string
    }

    const { toastId }: Props = $props()

    function handleNeverAgain(): void {
        setSetting('behavior.doubleClickPaneNavigatesToParent', false)
        dismissToast(toastId)
    }

    function handleILikeIt(): void {
        dismissToast(toastId)
    }
</script>

<div class="content">
    <strong class="title type-small-heading">{tString('fileExplorer.doubleClickHint.title')}</strong>
    <span class="body">{tString('fileExplorer.doubleClickHint.body')}</span>
    <ToastActions>
        <span class="prompt">{tString('fileExplorer.doubleClickHint.dontLikeIt')}</span>
        <Button size="mini" variant="secondary" onclick={handleNeverAgain}
            >{tString('fileExplorer.doubleClickHint.neverAgain')}</Button
        >
        <Button size="mini" variant="primary" onclick={handleILikeIt}
            >{tString('fileExplorer.doubleClickHint.iLikeIt')}</Button
        >
    </ToastActions>
</div>

<style>
    .content {
        font-size: var(--font-size-sm); /* allowed-typography: toast copy is deliberately 12px, a step under the toast's 14px body */
    }

    .prompt {
        margin-right: auto;
        color: var(--color-text-secondary);
    }
</style>
