<script lang="ts">
    import Checkbox from '#lib/ui/Checkbox.svelte'
    import { tString } from '#lib/intl/messages.svelte.js'
    import type { MessageKey } from '#lib/intl/keys.gen.js'
    import { PERMISSION_ROWS, shown, type AttributesForm } from './attributes-form'

    /**
     * The 3×3 permissions grid (Owner / Group / Others × Read / Write / Execute) as ONE Tab stop:
     * a composite whose arrow keys move between the boxes (roving `tabindex`), Space cycles the
     * focused one. Controlled: each box shows the form's state and a press calls `onCycle`, which
     * ignores Ark's boolean (Ark has no way back to mixed).
     */
    interface Props {
        form: AttributesForm
        onCycle: (bit: number) => void
    }

    const { form, onCycle }: Props = $props()

    const ROW_KEYS: MessageKey[] = [
        'fileOperations.attributes.owner',
        'fileOperations.attributes.group',
        'fileOperations.attributes.others',
    ]
    const COLUMN_KEYS: MessageKey[] = [
        'fileOperations.attributes.read',
        'fileOperations.attributes.write',
        'fileOperations.attributes.execute',
    ]

    /** The box that takes Tab, as `row * 3 + column`. */
    let active = $state(0)
    let grid: HTMLDivElement | undefined = $state()

    function focusBox(index: number) {
        active = index
        grid?.querySelectorAll<HTMLInputElement>('input[type="checkbox"]')[index]?.focus()
    }

    // The arrows are the grid's own keys: claimed, so the dialog and the panes never see them.
    function handleKeydown(event: KeyboardEvent) {
        const row = Math.floor(active / 3)
        const column = active % 3
        const moves: Record<string, number | undefined> = {
            ArrowRight: column < 2 ? active + 1 : undefined,
            ArrowLeft: column > 0 ? active - 1 : undefined,
            ArrowDown: row < 2 ? active + 3 : undefined,
            ArrowUp: row > 0 ? active - 3 : undefined,
            Home: row * 3,
            End: row * 3 + 2,
        }
        if (!(event.key in moves)) return
        event.preventDefault()
        event.stopPropagation()
        const next = moves[event.key]
        if (next !== undefined) focusBox(next)
    }
</script>

<!-- svelte-ignore a11y_interactive_supports_focus -->
<!-- The keys live on the grid: each box is a real checkbox (focusable, Space toggles), and
     the grid only moves focus between them with the arrows. -->
<div
    class="permission-grid"
    role="grid"
    aria-label={tString('fileOperations.attributes.permissions')}
    bind:this={grid}
    onkeydown={handleKeydown}
>
    <div class="grid-row" role="row">
        <span role="presentation"></span>
        {#each COLUMN_KEYS as key (key)}
            <span class="column-header type-section-label" role="columnheader">{tString(key)}</span>
        {/each}
    </div>
    {#each PERMISSION_ROWS as bits, row (row)}
        <div class="grid-row" role="row">
            <span class="row-header type-field-label" role="rowheader">{tString(ROW_KEYS[row])}</span>
            {#each bits as bit, column (bit)}
                {@const index = row * 3 + column}
                {@const state = shown(form, { kind: 'mode', bit })}
                <span
                    class="cell"
                    role="gridcell"
                    onfocusin={() => {
                        active = index
                    }}
                >
                    <Checkbox
                        checked={state === 'on'}
                        indeterminate={state === 'mixed'}
                        tabindex={index === active ? 0 : -1}
                        ariaLabel={tString('fileOperations.attributes.boxLabel', {
                            who: tString(ROW_KEYS[row]),
                            permission: tString(COLUMN_KEYS[column]),
                        })}
                        onCheckedChange={() => {
                            onCycle(bit)
                        }}
                    />
                </span>
            {/each}
        </div>
    {/each}
</div>

<style>
    .permission-grid {
        display: grid;
        grid-template-columns: auto repeat(3, minmax(56px, auto));
        row-gap: var(--spacing-sm);
        column-gap: var(--spacing-md);
        align-items: center;
    }

    /* Rows join the parent grid's tracks, so headers and boxes line up in columns. */
    .grid-row {
        display: contents;
    }

    .column-header,
    .cell {
        justify-self: center;
    }

    .row-header {
        padding-right: var(--spacing-sm);
    }

    .cell {
        display: inline-flex;
    }
</style>
