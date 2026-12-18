<script lang="ts">
    /**
     * The way through a cloud drive's trash refusal: a prominent "Ask Finder to
     * delete" with "Always do this" under it (`ask-finder.ts`). The click is the
     * person's deliberate step, so macOS's one-time automation prompt that follows
     * it is no surprise. Rendered by the refusal's error dialog and its toast.
     */
    import Button from '#lib/ui/Button.svelte'
    import Checkbox from '#lib/ui/Checkbox.svelte'
    import { tString } from '#lib/intl/messages.svelte.js'
    import { rememberAskFinderAnswer } from './ask-finder'

    interface Props {
        /** Starts the trash of the refused items through Finder; the caller owns how. */
        onAsk: () => void
    }

    const { onAsk }: Props = $props()

    let always = $state(false)

    function handleAsk() {
        rememberAskFinderAnswer(always)
        onAsk()
    }
</script>

<div class="ask-finder">
    <Button variant="primary" onclick={handleAsk}>{tString('fileOperations.askFinder.button')}</Button>
    <Checkbox checked={always} onCheckedChange={(checked: boolean) => (always = checked)}>
        <span class="type-caption">{tString('fileOperations.askFinder.always')}</span>
    </Checkbox>
</div>

<style>
    .ask-finder {
        display: flex;
        flex-direction: column;
        align-items: flex-start;
        gap: var(--spacing-sm);
        margin-top: var(--spacing-md);
    }
</style>
