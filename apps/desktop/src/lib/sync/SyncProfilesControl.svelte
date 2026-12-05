<script lang="ts">
    /**
     * Synchronize folders' profiles: one button (F2) that opens the Profiles menu (the saved
     * profiles numbered 1–9, a Rename / Update / Move up / Move down / Delete submenu per profile,
     * and Save as profile…), plus the name popover ⌘S and Rename… open. The dialog owns the keys
     * and calls `pressOpenKey` / `openSave`; the rest lives here. The Multi-rename sheet's
     * `PresetsControl` is the same control over its presets.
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
    import { createKeyRoadEcho, type KeyRoad } from '#lib/multi-rename/preset-keys.js'
    import type { ProfileSaveRefusal } from '#lib/tauri-commands/sync.js'
    import { syncKeyOf } from './sync-keys'
    import { profileMenuSections, type ProfileAction } from './profile-menu'
    import type { SyncState } from './sync-state.svelte'

    interface Props {
        tool: SyncState
    }

    const { tool }: Props = $props()

    const log = getAppLogger('sync')

    let wrapperEl = $state<HTMLSpanElement>()
    let buttonEl = $state<HTMLButtonElement>()
    let nameInput = $state<HTMLInputElement>()

    /** What the popover names: a new profile (`save`), or the profile with this id. */
    let naming = $state<{ kind: 'save' } | { kind: 'rename'; id: string } | null>(null)
    let name = $state('')
    let confirmedClash = $state<string | null>(null)
    let refusal = $state<ProfileSaveRefusal | null>(null)

    const openShortcut = $derived(shortcutAsText('synchronizeFolders.openProfiles', 'tooltip'))
    const loadedName = $derived(tool.profiles.find((p) => p.id === tool.loadedProfileId)?.name ?? null)
    /** The OTHER profile this name would replace; a rename to its own name replaces nothing. */
    const clash = $derived.by(() => {
        if (naming === null) return undefined
        const taken = tool.profileNamed(name)
        return naming.kind === 'rename' && taken?.id === naming.id ? undefined : taken
    })
    const askingToReplace = $derived(clash !== undefined && confirmedClash === clash.id)

    // F2 can arrive twice for one press: the keydown, and File > Rename's accelerator.
    const isEcho = createKeyRoadEcho()

    const menu = createMenu<ProfileAction>({
        getSections: () =>
            profileMenuSections(tool.profiles, tool.loadedProfileId, {
                saved: tString('sync.profiles.saved'),
                saveAs: tString('sync.profiles.saveAs'),
                rename: tString('sync.profiles.rename'),
                update: tString('sync.profiles.update'),
                moveUp: tString('sync.profiles.moveUp'),
                moveDown: tString('sync.profiles.moveDown'),
                delete: tString('sync.profiles.delete'),
            }),
        onSelect: (item: MenuItem<ProfileAction>) => {
            if (item.data) act(item.data)
        },
        onKey: (event: KeyboardEvent) => {
            const intent = syncKeyOf(event, { inGrid: false, onReview: false })
            if (intent?.kind === 'profiles') {
                pressOpenKey('keyboard')
                return true
            }
            if (intent?.kind === 'saveProfile') {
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

    function act(action: ProfileAction): void {
        switch (action.kind) {
            case 'load':
                void run('load', () => tool.loadProfile(action.id))
                return
            case 'saveAs':
                openSave()
                return
            case 'rename':
                openName({ kind: 'rename', id: action.id }, tool.profiles.find((p) => p.id === action.id)?.name ?? '')
                return
            case 'update':
                void run('update', () => tool.updateProfile(action.id))
                return
            case 'move':
                void run('move', () => tool.moveProfile(action.id, action.direction))
                return
            case 'delete':
                void run('delete', () => tool.deleteProfile(action.id))
                return
        }
    }

    async function run(what: string, change: () => Promise<void>): Promise<void> {
        try {
            await change()
        } catch (e) {
            log.warn("couldn't {what} a sync profile: {reason}", { what, reason: e })
        }
    }

    /** F2, from the dialog's keydown or File > Rename's accelerator: toggles the menu, once per press. */
    export function pressOpenKey(road: KeyRoad): void {
        if (!isEcho(road)) toggleMenu()
    }

    function toggleMenu(): void {
        if (naming !== null || !buttonEl) return
        menu.toggleUnder(buttonEl)
    }

    /** ⌘S: the name popover, prefilled with the loaded profile's name. */
    export function openSave(): void {
        openName({ kind: 'save' }, loadedName ?? '')
    }

    function openName(mode: { kind: 'save' } | { kind: 'rename'; id: string }, prefill: string): void {
        if (naming !== null) return
        name = prefill
        confirmedClash = null
        refusal = null
        naming = mode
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
            await run('rename', () => tool.renameProfile(mode.id, name))
            return
        }
        try {
            const refused = await tool.saveProfile(name)
            if (refused !== null) {
                refusal = refused
                return
            }
        } catch (e) {
            log.warn("couldn't save a sync profile: {reason}", { reason: e })
        }
        closeName()
        buttonEl?.focus()
    }

    function handleNameKeydown(e: KeyboardEvent): void {
        // Enter here saves (or confirms the replace); it never reaches the dialog's Start.
        if (e.key !== 'Enter' || e.isComposing) return
        claimKey(e)
        void submitName()
    }
</script>

<span class="profiles" bind:this={wrapperEl}>
    <Button onclick={toggleMenu} tooltipContent={{ text: tString('sync.profiles.tooltip'), shortcut: openShortcut }}>
        <span class="profiles-label">
            {tString('sync.profiles.title')}
            <Icon name="chevron-down" size={14} aria-hidden="true" />
            {#if loadedName !== null}<span class="loaded-name">{loadedName}</span>{/if}
        </span>
    </Button>
</span>

<Menu {menu} ariaLabel={tString('sync.profiles.title')} minWidth={240}>
    {#snippet trailing(ctx: MenuRowContext<ProfileAction>)}
        {#if ctx.item.data?.kind === 'saveAs'}
            <ShortcutChip commandId="synchronizeFolders.saveProfile" clickable={false} size="sm" />
        {/if}
    {/snippet}
</Menu>

{#if buttonEl}
    <Popover
        anchor={buttonEl}
        open={naming !== null}
        onClose={closeName}
        ariaLabel={naming?.kind === 'rename' ? tString('sync.profiles.renameTitle') : tString('sync.profiles.saveTitle')}
    >
        <div class="name-form">
            <label class="field">
                <span class="field-label">{tString('sync.profiles.name')}</span>
                <TextInput
                    bind:inputElement={nameInput}
                    value={name}
                    oninput={(e: Event) => {
                        name = (e.currentTarget as HTMLInputElement).value
                        confirmedClash = null
                        refusal = null
                    }}
                    onkeydown={handleNameKeydown}
                    ariaLabel={tString('sync.profiles.name')}
                    warning={askingToReplace || refusal !== null}
                />
            </label>
            {#if askingToReplace && clash}
                <p class="note type-caption" role="alert">{tString('sync.profiles.clash', { profile: clash.name })}</p>
            {:else if refusal?.type === 'listFull'}
                <p class="note type-caption" role="alert">{tString('sync.profiles.listFull', { max: refusal.max })}</p>
            {/if}
            <div class="actions">
                <Button variant="primary" size="mini" disabled={name.trim() === ''} onclick={() => { void submitName() }}>
                    {#if askingToReplace}
                        {tString('sync.profiles.replace')}
                    {:else if naming?.kind === 'rename'}
                        {tString('sync.profiles.renameConfirm')}
                    {:else}
                        {tString('sync.profiles.save')}
                    {/if}
                </Button>
            </div>
        </div>
    </Popover>
{/if}

<style>
    .profiles {
        display: inline-flex;
    }

    .profiles-label {
        display: inline-flex;
        align-items: center;
        gap: var(--spacing-xxs);
        max-width: 260px;
    }

    .loaded-name {
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
        color: var(--color-text-secondary);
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
