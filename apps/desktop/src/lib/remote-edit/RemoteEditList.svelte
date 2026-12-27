<script lang="ts">
    /**
     * The files being edited, one row each. It follows the live list, so a button can go under the
     * person's finger (“Upload now” once the upload starts): focus then moves within the same file's
     * row, else to the list's first control, ❌ never to nowhere.
     *
     * What needs the person comes first as it opens. ❗ The order then stays while it's open, or a row
     * would move under somebody's pointer; a file that joins goes last.
     */
    import { onMount, tick, untrack } from 'svelte'
    import type { RemoteEdit } from '#lib/ipc/bindings.js'
    import { tString } from '#lib/intl/messages.svelte.js'
    import { dependOn } from '#lib/utils/reactivity.js'
    import { troubleFirst } from './edit-words'
    import RemoteEditRow from './RemoteEditRow.svelte'

    interface Props {
        edits: RemoteEdit[]
        /** The file to open on, `null` for the first. */
        focus: string | null
    }

    const { edits, focus }: Props = $props()

    const order = untrack(() => troubleFirst(edits).map((edit) => edit.sessionId))
    const placeOf = ({ sessionId }: RemoteEdit): number => {
        const place = order.indexOf(sessionId)
        return place === -1 ? order.length : place
    }
    const rows = $derived([...edits].sort((a, b) => placeOf(a) - placeOf(b)))

    let list = $state<HTMLUListElement>()
    /** The row focus was last in. */
    let focusedRow: string | null = null

    function rowOf(sessionId: string): HTMLElement | null {
        const rows = Array.from(list?.querySelectorAll<HTMLElement>('[data-edit-row]') ?? [])
        return rows.find((row) => row.dataset.editRow === sessionId) ?? null
    }

    function focusFirstIn(element: HTMLElement | null | undefined): boolean {
        const control = element?.querySelector<HTMLElement>('button:not(:disabled), input:not(:disabled)')
        control?.focus()
        return control !== null && control !== undefined
    }

    onMount(() => {
        if (focus === null) return
        const row = rowOf(focus)
        focusFirstIn(row)
        // Once the popover is placed: before that it's as tall as its rows, and nothing scrolls.
        const timer = setTimeout(() => {
            row?.scrollIntoView({ block: 'nearest' })
        }, 0)
        return () => {
            clearTimeout(timer)
        }
    })

    function noteFocus(event: FocusEvent): void {
        const row = event.target instanceof Element ? event.target.closest<HTMLElement>('[data-edit-row]') : null
        focusedRow = row?.dataset.editRow ?? null
    }

    $effect(() => {
        dependOn(edits)
        untrack(() => {
            void tick().then(() => {
                if (focusedRow === null || list === undefined) return
                const active = document.activeElement
                if (active !== null && active !== document.body) return
                if (!focusFirstIn(rowOf(focusedRow))) focusFirstIn(list)
            })
        })
    })
</script>

<div class="panel">
    <h2 class="type-group-heading">{tString('remoteEdit.list.title')}</h2>
    <ul bind:this={list} onfocusin={noteFocus}>
        {#each rows as edit (edit.sessionId)}
            <li data-edit-row={edit.sessionId}><RemoteEditRow {edit} /></li>
        {/each}
    </ul>
</div>

<style>
    .panel {
        width: 388px;
        max-width: calc(100vw - 2 * var(--spacing-xl));
        padding: var(--spacing-xs);
    }

    h2 {
        margin: 0 0 var(--spacing-xs);
    }

    ul {
        margin: 0;
        padding: 0;
        list-style: none;
    }

    li {
        padding: var(--spacing-sm) 0;
        border-top: 1px solid var(--color-border-subtle);
    }

    li:last-child {
        padding-bottom: 0;
    }
</style>
