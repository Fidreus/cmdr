<script lang="ts">
    import SectionCard from '#lib/ui/SectionCard.svelte'
    import KeyValueList from '#lib/ui/KeyValueList.svelte'
    import type { KeyValueRow } from '#lib/ui/key-value-list-types'

    let next = 0
    const newRowId = () => `demo-${String(++next)}`
    const removeLabel = (name: string) => (name ? `Remove ${name}` : 'Remove this header')

    let empty = $state<KeyValueRow[]>([])
    let headers = $state<KeyValueRow[]>([
        { id: 'a', name: 'Ocp-Apim-Subscription-Key', value: '', valuePlaceholder: 'Saved, type to replace' },
        { id: 'b', name: 'x-portkey-config', value: 'pc-12345678' },
    ])
    let withError = $state<KeyValueRow[]>([
        { id: 'c', name: 'Host', value: 'testnas.local', error: 'Cmdr sets this header itself, so it can’t go here.' },
    ])
    let plain = $state<KeyValueRow[]>([{ id: 'd', name: 'RUST_LOG', value: 'info' }])
</script>

<SectionCard id="components-key-value-list" label="Key-value list">
    <div class="grid">
        <div class="cell">
            <p class="caption type-fine-print">Empty: the add button alone</p>
            <KeyValueList
                idPrefix="demo-empty"
                rows={empty}
                onchange={(rows: KeyValueRow[]) => (empty = rows)}
                {newRowId}
                nameLabel="Header name"
                valueLabel="Header value"
                namePlaceholder="Name"
                valuePlaceholder="Value"
                addLabel="Add header"
                {removeLabel}
            />
        </div>

        <div class="cell">
            <p class="caption type-fine-print">
                <code>secretValues</code>: masked values with a reveal toggle, one row saved and unseen
            </p>
            <KeyValueList
                idPrefix="demo-secret"
                rows={headers}
                onchange={(rows: KeyValueRow[]) => (headers = rows)}
                {newRowId}
                nameLabel="Header name"
                valueLabel="Header value"
                namePlaceholder="Name"
                valuePlaceholder="Value"
                addLabel="Add header"
                {removeLabel}
                showValueLabel="Show value"
                hideValueLabel="Hide value"
                secretValues
            />
        </div>

        <div class="cell">
            <p class="caption type-fine-print">A row with an <code>error</code></p>
            <KeyValueList
                idPrefix="demo-error"
                rows={withError}
                onchange={(rows: KeyValueRow[]) => (withError = rows)}
                {newRowId}
                nameLabel="Header name"
                valueLabel="Header value"
                addLabel="Add header"
                {removeLabel}
            />
        </div>

        <div class="cell">
            <p class="caption type-fine-print">Plain values (an environment variable)</p>
            <KeyValueList
                idPrefix="demo-plain"
                rows={plain}
                onchange={(rows: KeyValueRow[]) => (plain = rows)}
                {newRowId}
                nameLabel="Variable name"
                valueLabel="Variable value"
                addLabel="Add variable"
                removeLabel={(name: string) => (name ? `Remove ${name}` : 'Remove this variable')}
            />
        </div>
    </div>
</SectionCard>

<style>
    .grid {
        display: grid;
        grid-template-columns: 1fr;
        gap: var(--spacing-lg);
    }

    .caption {
        margin: 0 0 var(--spacing-sm);
    }
</style>
