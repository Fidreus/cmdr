<script lang="ts">
    import SectionCard from '#lib/ui/SectionCard.svelte'
    import InfoTip from '#lib/ui/InfoTip.svelte'
    import StatusGlyph from '#lib/ui/StatusGlyph.svelte'
    import Button from '#lib/ui/Button.svelte'
    import { showTooltipNow, tooltip } from '#lib/tooltip/tooltip.js'

    let refusalAnchor = $state<HTMLElement>()

    /**
     * What the Synchronize folders dialog does with a refused row key: a warning tooltip on the
     * row, at once, gone on the next key, click, scroll, or after a while. The click that asks for
     * it has already pressed down, so it doesn't take it straight down.
     */
    function showRefusal(): void {
        if (!refusalAnchor) return
        showTooltipNow(refusalAnchor, { text: '“Compare only” changes nothing. Pick another mode to copy or delete.', tone: 'warning' }, { transient: true })
    }

    const longPath = '/Users/test_user_3/Library/CloudStorage/Dropbox/notes/40-49 things/test-domain.example and other sites.md'
</script>

<SectionCard id="components-tooltips" label="Tooltips">
    <div class="grid">
        <div class="cell">
            <p class="caption type-fine-print">Plain text</p>
            <span class="anchor" use:tooltip={'Close tab'}>Hover me</span>
        </div>

        <div class="cell">
            <p class="caption type-fine-print">With shortcut</p>
            <span class="anchor" use:tooltip={{ text: 'New tab', shortcut: '⌘T' }}>Hover me</span>
        </div>

        <div class="cell">
            <p class="caption type-fine-print">Rich HTML</p>
            <span
                class="anchor"
                use:tooltip={{ html: 'Line one<br>Line two with <span class="size-mb">1.02 MB</span>' }}
            >
                Hover me
            </span>
        </div>

        <div class="cell">
            <p class="caption type-fine-print">Overflow only</p>
            <span class="anchor truncated" use:tooltip={{ text: longPath, overflowOnly: true }}>{longPath}</span>
        </div>

        <div class="cell">
            <p class="caption type-fine-print">Transient warning (a refused key)</p>
            <span class="anchor" bind:this={refusalAnchor}>Cursor row</span>
            <Button size="mini" onclick={showRefusal}>Refuse</Button>
        </div>

        <div class="cell">
            <p class="caption type-fine-print">InfoTip, plain text</p>
            <span class="anchor">
                Drive indexing
                <InfoTip label="More about drive indexing" text="Takes about 1 GB and speeds up every search." />
            </span>
        </div>

        <div class="cell">
            <p class="caption type-fine-print">InfoTip, rich body</p>
            <span class="anchor">
                Networking
                <InfoTip label="More about networking">
                    <p class="tip-line">Needs accepting "Local Network" once.</p>
                    <p class="tip-line">You can change this any time in Settings.</p>
                </InfoTip>
            </span>
        </div>

        <div class="cell">
            <p class="caption type-fine-print">InfoTip, warning tone</p>
            <span class="anchor">
                Three folders need a permission
                <InfoTip label="Show the folders" tone="warning" text="Full Disk Access opens these." />
            </span>
        </div>

        <div class="cell">
            <p class="caption type-fine-print">StatusGlyph</p>
            <span class="anchor">
                Restricted folder
                <StatusGlyph name="info" label="Restricted folder" tooltip="Access to this folder is limited." />
            </span>
        </div>

        <div class="cell">
            <p class="caption type-fine-print">StatusGlyph, no tooltip</p>
            <span class="anchor" use:tooltip={'Access to this folder is limited.'}>
                Whole row explains it
                <StatusGlyph name="info" label="Restricted folder" tooltip={null} />
            </span>
        </div>
    </div>
</SectionCard>

<style>
    .grid {
        display: grid;
        grid-template-columns: repeat(auto-fit, minmax(200px, 1fr));
        gap: var(--spacing-lg);
    }

    .caption {
        margin: 0 0 var(--spacing-sm);
    }

    .anchor {
        display: inline-block;
        padding: var(--spacing-xs) var(--spacing-sm);
        background: var(--color-bg-tertiary);
        border: 1px solid var(--color-border-subtle);
        border-radius: var(--radius-sm);
        font-size: var(--font-size-sm); /* allowed-typography: dev gallery sample: not an app text style */
        color: var(--color-text-primary); /* allowed-typography: dev gallery sample: not an app text style */
    }

    .tip-line {
        margin: 0 0 var(--spacing-sm);
    }

    .tip-line:last-child {
        margin-bottom: 0;
    }

    .truncated {
        max-width: 120px;
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
    }
</style>
