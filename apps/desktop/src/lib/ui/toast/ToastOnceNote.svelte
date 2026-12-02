<script lang="ts">
    /** The "You'll only see this once." line of a once-ever toast (`toast-once-note.svelte.ts`). */
    import { tString } from '#lib/intl/messages.svelte.js'
</script>

<p class="toast-once-note type-fine-print" data-toast-once-note>{tString('ui.toast.onceNote')}</p>

<style>
    .toast-once-note {
        margin: var(--spacing-md) 0 0;
        /* Right, like the action row it sits on, so the two read as one group. Also when the
           toast has no row, so the note sits in the same spot on every once-ever toast. */
        text-align: right;
    }
</style>
