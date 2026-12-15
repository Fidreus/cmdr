<script lang="ts">
    import { onMount } from 'svelte'
    import SectionCard from '#lib/ui/SectionCard.svelte'
    import Icon from '#lib/ui/Icon.svelte'
    import FileIcon from '#lib/file-explorer/selection/FileIcon.svelte'
    import type { FileEntry } from '#lib/file-explorer/types'
    import { prefetchIcons } from '#lib/icon-cache.js'
    import { getUseAppIconsForDocuments } from '#lib/settings/reactive-settings.svelte.js'
    import GlyphGrid from '../GlyphGrid.svelte'
    import type { OpenableBadge } from '#lib/file-explorer/pane/opening/openable-badge.js'

    interface RowIcon {
        id: 'folder' | 'share' | 'smb-server' | 'bucket' | 'archive' | 'package'
        caption: string
        usage: string
    }

    const ROW_ICONS: RowIcon[] = [
        {
            id: 'folder',
            caption: 'dir',
            usage: 'A plain folder row: the OS folder icon, gold under the Cmdr-gold folder setting.',
        },
        {
            id: 'share',
            caption: 'network:share',
            usage: 'A share row on a server’s share list: the OS folder icon twice, stacked, gold like a folder.',
        },
        {
            id: 'smb-server',
            caption: 'monitor-filled',
            usage: 'An SMB server row in the Servers list, in `--color-server-icon`.',
        },
        {
            id: 'bucket',
            caption: 'network:bucket',
            usage: 'An S3 bucket row in its account’s bucket list: the bucket glyph, drawn through the real `FileIcon`.',
        },
        {
            id: 'archive',
            caption: 'zip-badge',
            usage: 'An archive’s row (zip, 7z, RAR, tar, a confirmed self-extracting `.exe`): the OS icon with the openable badge at its bottom-right; hover it for the key that opens it as a folder.',
        },
        {
            id: 'package',
            caption: 'package-badge',
            usage: 'A document or app package’s row (`.docx`, `.epub`, `.jar`, `.apk`, …): the OS icon with the box badge.',
        },
    ]

    /** A file row wearing the openable badge, with a fixed tooltip: the catalog has no pane. */
    function badgedEntry(kind: 'archive' | 'package'): { file: FileEntry; badge: OpenableBadge } {
        const name = kind === 'archive' ? 'sample.zip' : 'sample.docx'
        return {
            file: {
                name,
                path: `/graphics-catalog/${name}`,
                isDirectory: false,
                isSymlink: false,
                isArchive: true,
                permissions: 0,
                owner: '',
                group: '',
                iconId: kind === 'archive' ? 'ext:zip' : 'ext:docx',
            },
            badge: { kind, tooltip: () => (kind === 'archive' ? 'zip-badge' : 'package-badge') },
        }
    }

    /** A row entry carrying `iconId`, for drawing through the real `FileIcon`. */
    function rowEntry(iconId: string): FileEntry {
        return {
            name: iconId,
            path: `/graphics-catalog/${iconId}`,
            isDirectory: true,
            isSymlink: false,
            permissions: 0,
            owner: '',
            group: '',
            iconId,
        }
    }

    // The catalog may open before any pane asked for the folder icon.
    onMount(() => {
        void prefetchIcons(['dir', 'network:share', 'ext:zip', 'ext:docx'], getUseAppIconsForDocuments())
    })
</script>

<SectionCard id="graphics-row-icons" label="Row icons">
    <GlyphGrid items={ROW_ICONS}>
        {#snippet intro()}
            Row icons as a file list draws them (the Servers list too): the real size beside a 3× zoom. Folder and share
            icons are the OS's own pixels, so they follow the platform, the theme, and the folder-color setting.
        {/snippet}
        {#snippet glyph(item: RowIcon)}
            <span class="pair">
                {#if item.id === 'smb-server'}
                    <span class="server-glyph"><Icon name="monitor-filled" size={16} /></span>
                    <span class="server-glyph"><Icon name="monitor-filled" size={48} /></span>
                {:else if item.id === 'archive' || item.id === 'package'}
                    {@const badged = badgedEntry(item.id)}
                    <FileIcon file={badged.file} openableBadge={badged.badge} />
                    <span class="zoomed"><FileIcon file={badged.file} openableBadge={badged.badge} /></span>
                {:else}
                    {@const entry = rowEntry(item.caption)}
                    <FileIcon file={entry} />
                    <span class="zoomed"><FileIcon file={entry} /></span>
                {/if}
            </span>
        {/snippet}
    </GlyphGrid>
</SectionCard>

<style>
    .pair {
        display: inline-flex;
        align-items: center;
        gap: var(--spacing-lg);
    }

    /* A 3× zoom of the 16 px icon, laid out at its zoomed size. */
    .zoomed {
        display: inline-flex;
        zoom: 3;
    }

    .server-glyph {
        display: inline-flex;
        color: var(--color-server-icon);
    }
</style>
