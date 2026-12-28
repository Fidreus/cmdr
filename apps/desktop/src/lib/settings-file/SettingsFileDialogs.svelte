<script lang="ts">
    /** The mount site a window needs once to offer "Export settings" and "Import settings". */
    import SettingsFileDialog from './SettingsFileDialog.svelte'
    import { closeSettingsFileDialog, confirmSettingsImport, settingsFileFlow } from './settings-file-flow.svelte'
</script>

{#if settingsFileFlow.view}
    <SettingsFileDialog
        view={settingsFileFlow.view}
        onConfirm={() => void confirmSettingsImport()}
        onClose={closeSettingsFileDialog}
    />
{/if}
