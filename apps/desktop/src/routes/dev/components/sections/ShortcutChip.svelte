<script lang="ts">
    import SectionCard from '#lib/ui/SectionCard.svelte'
    import ShortcutChip from '#lib/ui/ShortcutChip.svelte'
    import Button from '#lib/ui/Button.svelte'
</script>

<SectionCard id="components-shortcut-chip" label="Shortcut chip">
    <div class="rows">
        <div class="row">
            <span class="row-label type-fine-print">Literal keys</span>
            <div class="chips">
                <ShortcutChip key="⏎" />
                <ShortcutChip key="⇧Space" />
                <ShortcutChip key="⌘⇧⌥K" />
            </div>
        </div>

        <div class="row">
            <span class="row-label type-fine-print">Command (bound, clickable)</span>
            <div class="chips">
                <ShortcutChip commandId="downloads.goToLatest" />
            </div>
            <span class="row-note type-fine-print">Hover for accent border; click opens Settings &gt; Keyboard shortcuts</span>
        </div>

        <div class="row">
            <span class="row-label type-fine-print">Command (bound, non-clickable)</span>
            <div class="chips">
                <ShortcutChip commandId="downloads.goToLatest" clickable={false} />
            </div>
            <span class="row-note type-fine-print">For chips nested inside another interactive control (palette rows, F-key bar)</span>
        </div>

        <div class="row">
            <span class="row-label type-fine-print">Dense (size="sm")</span>
            <div class="chips">
                <ShortcutChip key="⌘1" size="sm" />
                <ShortcutChip key="⌘2" size="sm" />
                <ShortcutChip key="⌘3" size="sm" />
            </div>
            <span class="row-note type-fine-print">Tighter padding + radius for dense rows (the command palette)</span>
        </div>

        <div class="row">
            <span class="row-label type-fine-print">Key hint inside a button (Button keyHint)</span>
            <div class="chips">
                <Button keyHint="F2" aria-keyshortcuts="F2">Background</Button>
                <Button variant="primary" keyHint="S" aria-keyshortcuts="S Enter">Skip</Button>
            </div>
            <span class="row-note type-fine-print">The key that presses the button; hidden from screen readers, which get aria-keyshortcuts</span>
        </div>

        <div class="row">
            <span class="row-label type-fine-print">Command (unbound)</span>
            <div class="chips">
                <ShortcutChip commandId="app.about" />
                <span class="row-note type-fine-print">Renders nothing (the command has no binding)</span>
            </div>
        </div>
    </div>
</SectionCard>

<style>
    .rows {
        display: flex;
        flex-direction: column;
        gap: var(--spacing-md);
    }

    .row {
        display: flex;
        gap: var(--spacing-lg);
        align-items: center;
        flex-wrap: wrap;
    }

    .row-label {
        min-width: 200px;
    }

    .chips {
        display: flex;
        gap: var(--spacing-md);
        align-items: center;
        flex-wrap: wrap;
    }

</style>
