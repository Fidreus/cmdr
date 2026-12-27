<!-- One metric of an `SmbCard`: its label (with an ⓘ saying what it counts) and its value, two cells of the card's grid. -->
<script lang="ts">
    import { tooltip } from '#lib/tooltip/tooltip.js'

    interface Props {
        label: string
        value: string
        /** What the metric counts, behind the ⓘ. */
        tip?: string
        /** The value in full, on hover. */
        valueTip?: string
        /** Fades the value: a counter where zero is the good news. */
        dimmed?: boolean
        /** Cuts a long value short. */
        truncate?: boolean
    }

    const { label, value, tip, valueTip, dimmed = false, truncate = false }: Props = $props()
</script>

<span class="smb-label"
    >{label}{#if tip}
        <span class="info-icon" use:tooltip={{ text: tip }}>i</span>{/if}</span
>
<span
    class="smb-value"
    class:smb-zero={dimmed}
    class:smb-value-truncate={truncate}
    use:tooltip={valueTip ? { text: valueTip } : undefined}>{value}</span
>

<style>
    /* stylelint-disable declaration-property-value-disallowed-list -- Dev utility panel */

    .smb-label {
        color: var(--color-text-tertiary);
        display: inline-flex;
        align-items: center;
        gap: 4px;
        min-width: 0;
    }

    .smb-value {
        color: var(--color-text-primary);
        font-family: var(--font-mono);
        text-align: right;
    }

    .smb-value-truncate {
        max-width: 18ch;
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
    }

    .smb-zero {
        color: var(--color-text-tertiary);
    }
</style>
