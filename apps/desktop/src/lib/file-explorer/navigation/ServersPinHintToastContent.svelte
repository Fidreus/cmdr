<script lang="ts">
    /**
     * The once-ever INFO toast that fires when the switcher's Network group first
     * holds five pinned servers: how to shorten it, and the promise that
     * unpinning loses nothing.
     *
     * `#lib/stores/volume-store` raises it and sets
     * `behavior.serversPinHintSeen`, so this component only has to say "Got it".
     *
     * ❗ The palette entry is named through its OWN catalog key, ❌ never a second
     * copy of the words: a translated toast pointing at an English command name
     * sends the reader looking for something they can't find.
     */
    import Button from '#lib/ui/Button.svelte'
    import ToastActions from '#lib/ui/toast/ToastActions.svelte'
    import { dismissToast } from '#lib/ui/toast/index.js'
    import { getMessage, tString } from '#lib/intl/messages.svelte.js'

    interface Props {
        /** Dedup id of this toast, so "Got it" can retire it. */
        toastId: string
    }

    const { toastId }: Props = $props()

    const body = $derived(
        tString('servers.pinHint.body', { command: getMessage('commands.serversTogglePin.label') }),
    )
</script>

<div class="content">
    <strong class="title type-small-heading">{tString('servers.pinHint.title')}</strong>
    <span class="body">{body}</span>
    <ToastActions>
        <Button
            size="mini"
            variant="primary"
            onclick={() => {
                dismissToast(toastId)
            }}>{tString('servers.pinHint.gotIt')}</Button
        >
    </ToastActions>
</div>

<style>
    .content {
        font-size: var(--font-size-sm); /* allowed-typography: toast copy is deliberately 12px, a step under the toast's 14px body */
    }
</style>
