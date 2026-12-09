<script lang="ts">
    // The toast a picker macOS refused to show raises (`picker-refused.ts`): a restart fixes it.
    import { dismissToast } from '#lib/ui/toast/index.js'
    import Button from '#lib/ui/Button.svelte'
    import ToastActions from '#lib/ui/toast/ToastActions.svelte'
    import { relaunchApp } from '#lib/tauri-commands/index.js'
    import { tString } from '#lib/intl/messages.svelte.js'

    const { toastId }: { toastId: string } = $props()

    function handleRestart() {
        void relaunchApp()
    }

    function handleDismiss() {
        dismissToast(toastId)
    }
</script>

<div>
    <span>{tString('updates.pickerRefused.message')}</span>
    <ToastActions>
        <Button variant="secondary" size="mini" onclick={handleDismiss}>{tString('updates.toast.later')}</Button>
        <Button variant="primary" size="mini" onclick={handleRestart}>{tString('updates.toast.restart')}</Button>
    </ToastActions>
</div>
