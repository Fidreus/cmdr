<script lang="ts">
    /** The two ways to go on with updates the license doesn't include. */
    import RadioGroup from '#lib/ui/RadioGroup.svelte'
    import { tString } from '#lib/intl/messages.svelte.js'
    import type { UpdateChoice } from '#lib/tauri-commands/index.js'

    interface Props {
        /** What they chose, or null while they haven't. */
        choice: UpdateChoice | null
        /** Whether the license covers the version that runs. When not, staying on it can't help the license. */
        coversRunningVersion: boolean
        /** The organization manages the license, so IT renews it. */
        managed: boolean
        ariaLabel: string
        onChoose: (choice: UpdateChoice) => void
    }

    const { choice, coversRunningVersion, managed, ariaLabel, onChoose }: Props = $props()

    const items = $derived([
        {
            value: 'personalUse',
            label: tString('licensing.updates.personalUse'),
            description: managed
                ? tString('licensing.updates.personalUseDetailManaged')
                : tString('licensing.updates.personalUseDetail'),
        },
        {
            value: 'stayOnVersion',
            label: tString('licensing.updates.stay'),
            description: coversRunningVersion
                ? tString('licensing.updates.stayDetail')
                : tString('licensing.updates.stayDetailNotCovered'),
        },
    ])

    function handleChange(value: string) {
        if (value === 'personalUse' || value === 'stayOnVersion') onChoose(value)
    }
</script>

<RadioGroup value={choice ?? ''} {items} {ariaLabel} onValueChange={handleChange} />
