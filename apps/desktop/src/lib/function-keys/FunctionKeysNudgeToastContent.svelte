<script lang="ts">
    /**
     * The once-ever INFO toast that asks whether Cmdr may make the F-row send
     * F1–F12 while it's in front. `function-keys-nudge.ts` raises it and stamps
     * the nudge ledger; this carries the copy and the two answers over the
     * shared `#lib/nudges/NudgeToastContent.svelte`.
     */
    import NudgeToastContent from '#lib/nudges/NudgeToastContent.svelte'
    import { tString } from '#lib/intl/messages.svelte.js'
    import { acceptFunctionKeys, declineFunctionKeys } from './function-keys-nudge-answer'

    interface Props {
        /** Dedup id of this toast, so either answer can retire it. */
        toastId: string
    }

    const { toastId }: Props = $props()
</script>

<NudgeToastContent
    title={tString('main.functionKeysNudge.title')}
    body={tString('main.functionKeysNudge.body')}
    note={tString('main.functionKeysNudge.note')}
    declineLabel={tString('main.functionKeysNudge.decline')}
    acceptLabel={tString('main.functionKeysNudge.accept')}
    onDecline={() => {
        declineFunctionKeys(toastId)
    }}
    onAccept={() => {
        acceptFunctionKeys(toastId)
    }}
/>
