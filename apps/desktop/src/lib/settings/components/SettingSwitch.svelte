<script lang="ts">
    import Switch from '#lib/ui/Switch.svelte'
    import type { SettingId } from '#lib/settings/index.js'
    import { useBooleanSetting, type ConfirmChange } from './boolean-setting.svelte'
    import { useSettingLock } from './setting-lock.svelte'

    interface Props {
        id: SettingId
        disabled?: boolean
        /** Asked before a flip is stored; a no puts the switch back. */
        confirmChange?: ConfirmChange
    }

    const { id, disabled = false, confirmChange }: Props = $props()
    const setting = useBooleanSetting(id, confirmChange)
    const lock = useSettingLock(id)
</script>

<Switch
    checked={setting.checked}
    onCheckedChange={setting.set}
    disabled={disabled || lock.locked}
    ariaLabel={setting.label}
    ariaDescribedBy={lock.describedBy()}
/>
