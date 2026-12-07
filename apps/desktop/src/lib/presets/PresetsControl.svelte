<script lang="ts" generics="P extends PresetLike">
    /**
     * The Presets control every dialog with presets shares (Multi-rename, Synchronize folders):
     * one button (F2) that opens the Presets menu (the presets numbered 1–9 by place, a Rename /
     * Update / Move up / Move down / Delete submenu per preset, the host's own rows, and Save as
     * preset…), plus the name popover that ⌘S and Rename… open. The host owns the keys and calls
     * `pressOpenKey` / `openSave`; it supplies its list and calls through `host` (`presets-host.ts`).
     */
    import { onDestroy, onMount } from 'svelte'
    import Button from '#lib/ui/Button.svelte'
    import Icon from '#lib/ui/Icon.svelte'
    import Menu from '#lib/ui/Menu.svelte'
    import Popover from '#lib/ui/Popover.svelte'
    import ShortcutChip from '#lib/ui/ShortcutChip.svelte'
    import TextInput from '#lib/ui/TextInput.svelte'
    import { createMenu } from '#lib/ui/menu-controller.svelte.js'
    import type { MenuItem, MenuRowContext } from '#lib/ui/menu-types.js'
    import { claimKey } from '#lib/shortcuts/claim-key.js'
    import { shortcutAsText } from '#lib/shortcuts/reactive-shortcuts.svelte.js'
    import { tString } from '#lib/intl/messages.svelte.js'
    import { getAppLogger } from '#lib/logging/logger.js'
    import { createKeyRoadEcho, presetKeyOf, type KeyRoad } from './preset-keys'
    import {
        presetMenuSections,
        presetNameClash,
        type PresetAction,
        type PresetLike,
        type PresetNameMode,
    } from './preset-menu'
    import type { PresetSaveRefusal, PresetsHost } from './presets-host'

    interface Props {
        host: PresetsHost<P>
    }

    const { host }: Props = $props()

    const log = $derived(getAppLogger(host.logFeature))
    const m = $derived(host.messages)

    let wrapperEl = $state<HTMLSpanElement>()
    // The house `Button` doesn't hand out its element, so the menu and the popover find it.
    let buttonEl = $state<HTMLButtonElement>()
    let nameInput = $state<HTMLInputElement>()

    /** What the popover names: a new preset (`save`), or the preset with this id. */
    let naming = $state<PresetNameMode | null>(null)
    let name = $state('')
    /** The preset Enter would replace, once the user was told; editing the name forgets it. */
    let confirmedClash = $state<string | null>(null)
    /** Why the last save didn't land (the list is full); the popover stays open and says so. Editing the name forgets it. */
    let refusal = $state<PresetSaveRefusal | null>(null)

    const openShortcut = $derived(shortcutAsText(host.commands.open, 'tooltip'))
    const loadedName = $derived(host.presets.find((p) => p.id === host.loadedId)?.name ?? null)
    const clash = $derived(naming ? presetNameClash(naming, name, host.presetNamed) : undefined)
    const askingToReplace = $derived(clash !== undefined && confirmedClash === clash.id)

    // F2 can arrive twice for one press: the keydown, and File > Rename's accelerator.
    const isEcho = createKeyRoadEcho()

    const menu = createMenu<PresetAction>({
        getSections: () =>
            presetMenuSections({
                saved: host.presets,
                loadedId: host.loadedId,
                matches: (preset) => host.matches(preset),
                extras: (host.extraRows ?? []).map((row) => ({ id: row.id, label: tString(row.label) })),
                labels: {
                    saved: tString(m.saved),
                    saveAs: tString(m.saveAs),
                    rename: tString(m.rename),
                    update: tString(m.update),
                    moveUp: tString(m.moveUp),
                    moveDown: tString(m.moveDown),
                    delete: tString(m.delete),
                },
            }),
        onSelect: (item: MenuItem<PresetAction>) => {
            if (item.data) act(item.data)
        },
        onKey: (event: KeyboardEvent) => {
            // F2 again closes the menu (unless it's the echo of the F2 that opened it), and ⌘S
            // goes straight to saving, as it does anywhere in the dialog.
            const key = presetKeyOf(event, host.commands)
            if (key === 'openMenu') {
                pressOpenKey('keyboard')
                return true
            }
            if (key === 'save') {
                menu.close()
                openSave()
                return true
            }
            return false
        },
        restoreFocus: () => {
            buttonEl?.focus()
        },
    })

    onMount(() => {
        buttonEl = wrapperEl?.querySelector('button') ?? undefined
    })

    onDestroy(() => {
        menu.destroy()
    })

    function act(action: PresetAction): void {
        switch (action.kind) {
            case 'load':
                void run('load', () => host.load(action.id))
                return
            case 'extra':
                host.extraRows?.find((row) => row.id === action.id)?.run()
                return
            case 'saveAs':
                openSave()
                return
            case 'rename':
                openName({ kind: 'rename', id: action.id }, host.presets.find((p) => p.id === action.id)?.name ?? '')
                return
            case 'update':
                void run('update', () => host.update(action.id))
                return
            case 'move':
                void run('move', () => host.move({ id: action.id, direction: action.direction }))
                return
            case 'delete':
                void run('delete', () => host.delete(action.id))
                return
        }
    }

    async function run(what: string, change: () => void | Promise<void>): Promise<void> {
        try {
            await change()
        } catch (e) {
            log.warn("couldn't {what} a preset: {reason}", { what, reason: e })
        }
    }

    /** Opens or closes the Presets menu under its button (a click). */
    function toggleMenu(): void {
        if (naming !== null || !buttonEl) return
        menu.toggleUnder(buttonEl)
    }

    /** F2, from the dialog's keydown or File > Rename's accelerator: toggles the menu, once per press. */
    export function pressOpenKey(road: KeyRoad): void {
        if (!isEcho(road)) toggleMenu()
    }

    /** ⌘S: the name popover, prefilled with the loaded preset's name. */
    export function openSave(): void {
        openName({ kind: 'save' }, loadedName ?? '')
    }

    function openName(mode: PresetNameMode, prefill: string): void {
        if (naming !== null) return
        name = prefill
        confirmedClash = null
        refusal = null
        naming = mode
        // The popover focuses its first field; select the prefill so typing replaces it.
        queueMicrotask(() => {
            requestAnimationFrame(() => nameInput?.select())
        })
    }

    function closeName(): void {
        naming = null
    }

    async function submitName(): Promise<void> {
        const mode = naming
        if (mode === null || name.trim() === '') return
        if (clash && confirmedClash !== clash.id) {
            confirmedClash = clash.id
            return
        }
        if (mode.kind === 'rename') {
            closeName()
            buttonEl?.focus()
            await run('rename', () => host.rename({ id: mode.id, name }))
            return
        }
        // A full list keeps the popover open with the reason; anything else closes it.
        try {
            const refused = await host.save(name)
            if (refused !== null) {
                refusal = refused
                return
            }
        } catch (e) {
            log.warn("couldn't save a preset: {reason}", { reason: e })
        }
        closeName()
        buttonEl?.focus()
    }

    function handleNameKeydown(e: KeyboardEvent): void {
        // Enter here saves (or confirms the replace); it never reaches the dialog's own Enter.
        if (e.key !== 'Enter' || e.isComposing) return
        claimKey(e)
        void submitName()
    }
</script>

<span class="presets" bind:this={wrapperEl}>
    <Button onclick={toggleMenu} tooltipContent={{ text: tString(m.tooltip), shortcut: openShortcut }}>
        <span class="presets-label">
            {tString(m.title)}
            <Icon name="chevron-down" size={14} aria-hidden="true" />
            {#if loadedName !== null}
                <span class="loaded-name">
                    {host.edited ? tString(m.edited, { preset: loadedName }) : loadedName}
                </span>
            {/if}
        </span>
    </Button>
</span>

<Menu {menu} ariaLabel={tString(m.title)} minWidth={240}>
    {#snippet trailing(ctx: MenuRowContext<PresetAction>)}
        {#if ctx.item.data?.kind === 'saveAs'}
            <ShortcutChip commandId={host.commands.save} clickable={false} size="sm" />
        {/if}
    {/snippet}
</Menu>

{#if buttonEl}
    <Popover
        anchor={buttonEl}
        open={naming !== null}
        onClose={closeName}
        ariaLabel={naming?.kind === 'rename' ? tString(m.renameTitle) : tString(m.saveTitle)}
    >
        <div class="name-form">
            <label class="field">
                <span class="field-label">{tString(m.name)}</span>
                <TextInput
                    bind:inputElement={nameInput}
                    value={name}
                    oninput={(e: Event) => {
                        name = (e.currentTarget as HTMLInputElement).value
                        confirmedClash = null
                        refusal = null
                    }}
                    onkeydown={handleNameKeydown}
                    ariaLabel={tString(m.name)}
                    warning={askingToReplace || refusal !== null}
                />
            </label>
            {#if askingToReplace && clash}
                <p class="note type-caption" role="alert">{tString(m.clash, { preset: clash.name })}</p>
            {:else if refusal?.type === 'listFull'}
                <p class="note type-caption" role="alert">{tString(m.listFull, { max: refusal.max })}</p>
            {/if}
            <div class="actions">
                <Button variant="primary" size="mini" disabled={name.trim() === ''} onclick={() => { void submitName() }}>
                    {#if askingToReplace}
                        {tString(m.replace)}
                    {:else if naming?.kind === 'rename'}
                        {tString(m.renameConfirm)}
                    {:else}
                        {tString(m.save)}
                    {/if}
                </Button>
            </div>
        </div>
    </Popover>
{/if}

<style>
    .presets {
        display: inline-flex;
    }

    .presets-label {
        display: inline-flex;
        align-items: center;
        gap: var(--spacing-xxs);
        max-width: 260px;
    }

    .loaded-name {
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
    }

    /* The popover: the name field over its note, the button at the end. */
    .name-form {
        display: grid;
        gap: var(--spacing-sm);
        inline-size: 260px;
    }

    .field {
        display: grid;
        gap: var(--spacing-xxs);
    }

    .field-label {
        color: var(--color-text-secondary);
    }

    .note {
        margin: 0;
    }

    .actions {
        justify-self: end;
    }
</style>
