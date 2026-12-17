<script lang="ts">
    /**
     * The warning beside a trash that took some items and had to leave the rest,
     * when a cloud drive is what kept them: the sentence, then "Ask Finder to
     * delete" (`AskFinderOffer.svelte`, cmdr-reports#164). Any other partial
     * refusal stays a plain-text toast.
     */
    import { dismissToast } from '#lib/ui/toast/index.js'
    import AskFinderOffer from './AskFinderOffer.svelte'

    interface Props {
        /** Dedup id of this toast; the click takes it down. */
        toastId: string
        /** `composeTrashRefusedToast`'s sentence, already localized. */
        message: string
        /** Starts the trash of the refused items through Finder. */
        onAsk: () => void
    }

    const { toastId, message, onAsk }: Props = $props()

    function handleAsk() {
        dismissToast(toastId)
        onAsk()
    }
</script>

<div>
    <p class="message">{message}</p>
    <AskFinderOffer onAsk={handleAsk} />
</div>

<style>
    .message {
        margin: 0;
    }
</style>
