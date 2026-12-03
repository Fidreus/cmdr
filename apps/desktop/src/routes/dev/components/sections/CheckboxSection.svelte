<script lang="ts">
    import SectionCard from '#lib/ui/SectionCard.svelte'
    import Checkbox from '#lib/ui/Checkbox.svelte'

    let unchecked = $state(false)
    let checked = $state(true)
    const indeterminate = $state(true)
    let withLabel = $state(false)
    let required = $state(false)
</script>

<SectionCard id="components-checkbox" label="Checkbox">
    <div class="grid">
        <div class="cell">
            <p class="caption type-fine-print">Unchecked</p>
            <Checkbox bind:checked={unchecked} ariaLabel="Unchecked example" />
        </div>

        <div class="cell">
            <p class="caption type-fine-print">Checked</p>
            <Checkbox bind:checked ariaLabel="Checked example" />
        </div>

        <div class="cell">
            <p class="caption type-fine-print">Indeterminate</p>
            <Checkbox {indeterminate} ariaLabel="Indeterminate example" />
        </div>

        <div class="cell">
            <p class="caption type-fine-print">Disabled, unchecked</p>
            <Checkbox checked={false} disabled ariaLabel="Disabled unchecked example" />
        </div>

        <div class="cell">
            <p class="caption type-fine-print">Disabled, checked</p>
            <Checkbox checked disabled ariaLabel="Disabled checked example" />
        </div>

        <div class="cell">
            <p class="caption type-fine-print">With an inline label</p>
            <Checkbox bind:checked={withLabel}>Remember this device</Checkbox>
        </div>

        <div class="cell">
            <p class="caption type-fine-print">Required (aria-required; the asterisk is the caller's own decoration)</p>
            <Checkbox bind:checked={required} required>I agree to the terms</Checkbox>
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
