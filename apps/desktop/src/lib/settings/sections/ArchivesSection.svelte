<script lang="ts">
    /**
     * Settings > Behavior > Archives: how Cmdr makes archives.
     *
     * One card: the Compress dialog's starting format (`behavior.archiveCompressFormat`)
     * and the compression level (`behavior.archiveCompressionLevel`), the same setting the
     * Compress dialog's slider binds by id. What Enter does on an archive lives on the
     * Opening files page (`OpeningFilesSection.svelte`).
     *
     * Every row is a registry setting rendered through the house primitives, so this
     * file holds no reading, writing, defaulting, or validating of its own. Card
     * visibility is section-owned (`anyVisible(shouldShow, ...)`) over the same
     * `shouldShow` that gates the search, so an all-filtered-out card hides its frame.
     */
    import SettingsSection from '../components/SettingsSection.svelte'
    import SectionCard from '#lib/ui/SectionCard.svelte'
    import SettingRow from '../components/SettingRow.svelte'
    import SettingSlider from '../components/SettingSlider.svelte'
    import SettingToggleGroup from '../components/SettingToggleGroup.svelte'
    import { tString } from '#lib/intl/messages.svelte.js'
    import { getSettingDefinition } from '#lib/settings/index.js'
    import { createShouldShow, anyVisible } from '#lib/settings/settings-search.js'

    interface Props {
        searchQuery: string
    }

    const { searchQuery }: Props = $props()

    const shouldShow = $derived(createShouldShow(searchQuery))

    const COMPRESSION_LEVEL_ID = 'behavior.archiveCompressionLevel'
    const COMPRESS_FORMAT_ID = 'behavior.archiveCompressFormat'

    const emptyDef = { label: '', description: '' }
    const compressionLevelDef = getSettingDefinition(COMPRESSION_LEVEL_ID) ?? emptyDef
    const compressFormatDef = getSettingDefinition(COMPRESS_FORMAT_ID) ?? emptyDef
</script>

<SettingsSection title={tString('settings.section.archives')}>
    {#if anyVisible(shouldShow, COMPRESSION_LEVEL_ID, COMPRESS_FORMAT_ID)}
        <SectionCard label={tString('settings.archives.card.archives')}>
            {#if shouldShow(COMPRESS_FORMAT_ID)}
                <SettingRow
                    id={COMPRESS_FORMAT_ID}
                    label={compressFormatDef.label}
                    description={compressFormatDef.description}
                    {searchQuery}
                >
                    <SettingToggleGroup id={COMPRESS_FORMAT_ID} />
                </SettingRow>
            {/if}

            {#if shouldShow(COMPRESSION_LEVEL_ID)}
                <SettingRow
                    id={COMPRESSION_LEVEL_ID}
                    label={compressionLevelDef.label}
                    description={compressionLevelDef.description}
                    {searchQuery}
                >
                    <SettingSlider
                        id={COMPRESSION_LEVEL_ID}
                        endLabels={[
                            tString('settings.archives.compressionLevel.faster'),
                            tString('settings.archives.compressionLevel.smaller'),
                        ]}
                    />
                </SettingRow>
            {/if}
        </SectionCard>
    {/if}
</SettingsSection>
