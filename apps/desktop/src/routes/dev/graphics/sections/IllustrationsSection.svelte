<script lang="ts">
    import { asset } from '$app/paths'
    import SectionCard from '#lib/ui/SectionCard.svelte'
    import GlobalShortcutAnimation from '#lib/downloads/GlobalShortcutAnimation.svelte'
    import { tooltip } from '#lib/tooltip/tooltip.js'

    const KEYBOARD_USAGE =
        'Plays in the download toast to teach the global go-to-latest-download shortcut, on each OS’s own keyboard.'
    const NETWORK_USAGE = 'Empty state when no SMB hosts are found on the network.'
    const KEYBOARDS = [
        { platform: 'macos', binding: '⌃⌥⌘J', caption: 'Global shortcut keyboard, macOS' },
        { platform: 'windows', binding: 'Ctrl+Alt+Super+J', caption: 'Global shortcut keyboard, Windows' },
        { platform: 'linux', binding: 'Ctrl+Alt+Super+J', caption: 'Global shortcut keyboard, Linux' },
    ] as const
</script>

<SectionCard id="graphics-illustrations" label="Illustrations">
    <p class="intro type-fine-print">
        Larger decorative graphics: the keyboard animation that teaches a shortcut, and the empty-network illustration.
    </p>
    <div class="grid">
        {#each KEYBOARDS as keyboard (keyboard.platform)}
            <div class="cell" use:tooltip={KEYBOARD_USAGE}>
                <div class="illustration-host">
                    <GlobalShortcutAnimation binding={keyboard.binding} platform={keyboard.platform} />
                </div>
                <p class="caption type-fine-print">{keyboard.caption}</p>
            </div>
        {/each}
        <div class="cell" use:tooltip={NETWORK_USAGE}>
            <div class="illustration-host">
                <img src={asset('icons/network-no-hosts.svg')} alt="" />
            </div>
            <p class="caption type-fine-print">Empty network</p>
        </div>
    </div>
</SectionCard>

<style>
    .intro {
        margin: 0 0 var(--spacing-lg);
    }

    .grid {
        display: grid;
        grid-template-columns: repeat(auto-fit, minmax(240px, 1fr));
        gap: var(--spacing-lg);
    }

    .cell {
        display: flex;
        flex-direction: column;
        align-items: center;
    }

    .illustration-host {
        display: flex;
        align-items: center;
        justify-content: center;
        width: 100%;
        height: 160px;
    }

    .illustration-host :global(svg),
    .illustration-host img {
        max-width: 100%;
        max-height: 100%;
    }

    .caption {
        margin: var(--spacing-md) 0 0;
        text-align: center;
    }
</style>
