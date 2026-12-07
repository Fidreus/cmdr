<script lang="ts">
    import SectionCard from '#lib/ui/SectionCard.svelte'
    import Chip from '#lib/ui/Chip.svelte'

    let sizeOpen = $state(false)
    let sizeConfigured = $state(true)
    let matchCase = $state(true)
    let regex = $state(false)
</script>

<SectionCard id="components-chip" label="Chip">
    <div class="grid">
        <div class="cell">
            <p class="caption type-fine-print">Filter variant &mdash; default, configured (with × clear), open, disabled</p>
            <div class="row">
                <Chip label="Modified" configured={false} isOpen={false} onActivate={() => {}} />
                <Chip
                    label="Size"
                    value="> 100 MB"
                    configured={sizeConfigured}
                    isOpen={sizeOpen}
                    onActivate={() => {
                        sizeOpen = !sizeOpen
                    }}
                    onClear={() => {
                        sizeConfigured = false
                    }}
                />
                <Chip label="Search in" configured={false} isOpen={true} onActivate={() => {}} />
                <Chip label="Pattern" configured={false} isOpen={false} disabled onActivate={() => {}} />
            </div>
        </div>

        <div class="cell">
            <p class="caption type-fine-print">Filter variant &mdash; highlighted (AI just populated it)</p>
            <div class="row">
                <Chip label="Size" value="≥ 1 MB" configured={true} isOpen={false} highlighted onActivate={() => {}} onClear={() => {}} />
            </div>
        </div>

        <div class="cell">
            <p class="caption type-fine-print">Toggle variant &mdash; mono glyphs, one on; strip size, then field size</p>
            <div class="row">
                <Chip variant="toggle" mono glyph label="Aa" ariaLabel="Match case" pressed={matchCase} onActivate={() => { matchCase = !matchCase }} />
                <Chip variant="toggle" mono glyph label=".*" ariaLabel="Regular expression" pressed={regex} onActivate={() => { regex = !regex }} />
                <Chip variant="toggle" size="field" mono glyph label="Aa" ariaLabel="Match case" pressed={matchCase} onActivate={() => { matchCase = !matchCase }} />
                <Chip variant="toggle" size="field" mono glyph label=".*" ariaLabel="Regular expression" pressed={regex} onActivate={() => { regex = !regex }} />
            </div>
        </div>

        <div class="cell">
            <p class="caption type-fine-print">Toggle variant &mdash; words with their key printed (`keyHint`)</p>
            <div class="row">
                <Chip variant="toggle" label="Ignore whitespace" keyHint={{ commandId: 'compare.toggleIgnoreWhitespace' }} pressed={matchCase} onActivate={() => { matchCase = !matchCase }} />
                <Chip variant="toggle" label="Show all lines" keyHint={{ commandId: 'compare.toggleShowAll' }} pressed={regex} onActivate={() => { regex = !regex }} />
            </div>
        </div>

        <div class="cell">
            <p class="caption type-fine-print">Insert variant &mdash; momentary, never "on"</p>
            <div class="row">
                <Chip variant="insert" mono label="[N]" onActivate={() => {}} />
                <Chip variant="insert" mono label="[YMD]" onActivate={() => {}} />
                <Chip variant="insert" label="Today" onActivate={() => {}} />
            </div>
        </div>

        <div class="cell">
            <p class="caption type-fine-print">Recent variant &mdash; mode badge + truncating label</p>
            <div class="row">
                <Chip variant="recent" label="*.jpg" onActivate={() => {}} onContextMenu={() => {}}>
                    {#snippet leading()}<span class="demo-badge" data-glyph="Aa"></span>{/snippet}
                </Chip>
                <Chip variant="recent" label="all my very long screenshot filenames from last week" onActivate={() => {}}>
                    {#snippet leading()}<span class="demo-badge" data-glyph="AI"></span>{/snippet}
                </Chip>
                <Chip variant="recent" label="^temp.*\.log$" onActivate={() => {}}>
                    {#snippet leading()}<span class="demo-badge" data-glyph=".*"></span>{/snippet}
                </Chip>
                <Chip variant="recent" label="*.bak" disabled onActivate={() => {}}>
                    {#snippet leading()}<span class="demo-badge" data-glyph="Aa"></span>{/snippet}
                </Chip>
            </div>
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

    .row {
        display: flex;
        flex-wrap: wrap;
        align-items: center;
        gap: var(--spacing-sm);
    }

    .demo-badge {
        font-size: var(--font-size-xs); /* allowed-typography: dev gallery sample: not an app text style */
        font-family: var(--font-mono);
        font-weight: var(--font-weight-semibold); /* allowed-typography: dev gallery sample: not an app text style */
        letter-spacing: 0.04em;
        padding: var(--spacing-xxs) var(--spacing-xs);
        background: var(--color-accent-subtle);
        color: var(--color-text-primary); /* allowed-typography: dev gallery sample: not an app text style */
        border-radius: var(--radius-xs);
        line-height: var(--font-line-height-flat);
    }

    /* A glyph, not text, so it isn't a visible word the pill's name lacks (WCAG 2.5.3). */
    .demo-badge::before {
        content: attr(data-glyph);
    }
</style>
