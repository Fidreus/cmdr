<!--
  Test-only host that wires a dialog the way the app's dialog hosts do: it renders
  under `{#if slot}{#key slot}`, and its props are live getters into the slot (`props`
  builds them over `current`, like `get card() { return current().card }`). Clearing
  the slot from inside the dialog then runs the production teardown order, including a
  portaled `Select` or `Menu` re-running before the `{#if}` goes.

  `held: false` reads the slot bare, the hazard; `held: true` reads it through
  `heldSlot`, the fix. `#lib/ui/DETAILS.md` § "A slot-fed dialog holds its last props".
-->
<script lang="ts">
    import type { Component } from 'svelte'
    import { heldSlot } from '#lib/ui/held-slot.svelte.js'

    interface Props {
        // eslint-disable-next-line @typescript-eslint/no-explicit-any -- any dialog under test
        component: Component<any>
        /** The slot the `{#if}` and `{#key}` watch. */
        slot: () => unknown
        /** The dialog's props, as live getters over `current` (typed by the test, so `any` here). */
        // eslint-disable-next-line @typescript-eslint/no-explicit-any -- each test types the slot its dialog takes
        props: (current: () => any) => Record<string, unknown>
        held: boolean
    }

    const { component: Dialog, slot, props, held }: Props = $props()

    const shown = heldSlot(() => slot())
    const read = (): unknown => (held ? shown.current : slot())
    const dialogProps = props(read)
</script>

{#if slot()}
    {#key slot()}
        {#if read()}
            <Dialog {...dialogProps} />
        {/if}
    {/key}
{/if}
