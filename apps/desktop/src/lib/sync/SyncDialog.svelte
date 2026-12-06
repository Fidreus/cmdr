<script lang="ts">
    /**
     * Synchronize folders (⌘S), Total Commander's "Synchronize dirs": the two panes' folders,
     * compared down through their subfolders. The options sit on top (mode, compare by,
     * subfolders, hidden files, a name filter, and the rare ones behind More options); under them
     * the show filters with their counts, then the list (`SyncGrid.svelte`), one row per pair
     * with an arrow for what the run does. Synchronize… opens the review step
     * (`SyncReview.svelte`) in the same dialog, and Start there hands the plan to the write
     * engine: the dialog closes and the progress dialog takes the run.
     *
     * Keyboard-first: the list has focus on open, and every key is a fixed registry command
     * (`sync-keys.ts`, `Main window/Synchronize folders`). The session is
     * `sync-state.svelte.ts`; this file wires it to the screen.
     */
    import { onDestroy, onMount, tick, untrack } from 'svelte'
    import ModalDialog from '#lib/ui/ModalDialog.svelte'
    import Button from '#lib/ui/Button.svelte'
    import Checkbox from '#lib/ui/Checkbox.svelte'
    import Chip from '#lib/ui/Chip.svelte'
    import Icon from '#lib/ui/Icon.svelte'
    import LinkButton from '#lib/ui/LinkButton.svelte'
    import LiveAnnouncer from '#lib/ui/LiveAnnouncer.svelte'
    import NumberInput from '#lib/ui/NumberInput.svelte'
    import Select from '#lib/ui/Select.svelte'
    import Spinner from '#lib/ui/Spinner.svelte'
    import TextInput from '#lib/ui/TextInput.svelte'
    import ToggleGroup from '#lib/ui/ToggleGroup.svelte'
    import type { IconName } from '#lib/ui/icons/icon-map.js'
    import { startedByWhenGuarded } from '#lib/ui/started-elsewhere-guard.js'
    import { addToast } from '#lib/ui/toast/index.js'
    import { tooltip } from '#lib/tooltip/tooltip.js'
    import { useShortenMiddle } from '#lib/utils/shorten-middle-action.js'
    import { claimKey } from '#lib/shortcuts/claim-key.js'
    import { shortcutAsText } from '#lib/shortcuts/reactive-shortcuts.svelte.js'
    import { claimMenuCommand } from '#lib/commands/menu-claims.js'
    import { createKeyRoadEcho } from '#lib/multi-rename/preset-keys.js'
    import { tString } from '#lib/intl/messages.svelte.js'
    import { formatInteger } from '#lib/intl/number-format.js'
    import { joinSentences } from '#lib/intl/sentence-join.js'
    import type { MessageKey } from '#lib/intl/keys.gen.js'
    import { getSetting } from '#lib/settings/index.js'
    import { getShowHiddenFiles } from '#lib/settings/reactive-settings.svelte.js'
    import { openFileViewer } from '#lib/file-viewer/open-viewer.js'
    import { openCompareWindow } from '#lib/file-compare/open-compare.js'
    import type { CompareBy, SyncMode, SyncShowFilters, SyncSide, SyncStartedAnswer } from '#lib/tauri-commands/sync.js'
    import { createSyncState, type RowActionKind } from './sync-state.svelte'
    import { closeSyncDialog, type SyncDialogHost, type SyncDialogRequest } from './sync-trigger.svelte'
    import { syncKeyOf, FILTER_COMMANDS, type SyncKeyIntent } from './sync-keys'
    import { actionWords, isSideProblem, problemText } from './sync-labels'
    import SyncGrid from './SyncGrid.svelte'
    import SyncReview from './SyncReview.svelte'
    import SyncProfilesControl from './SyncProfilesControl.svelte'

    interface Props {
        request: SyncDialogRequest
        host: SyncDialogHost | undefined
    }

    const { request, host }: Props = $props()

    const tool = createSyncState({
        request: untrack(() => request),
        includeHiddenDefault: getShowHiddenFiles(),
        progressIntervalMs: () => getSetting('fileOperations.progressUpdateInterval'),
    })
    const startedBy = startedByWhenGuarded(untrack(() => request.initiator), untrack(() => request.guard))

    let bodyEl = $state<HTMLDivElement>()
    let profilesControl = $state<{ pressOpenKey: (road: 'keyboard' | 'menu') => void; openSave: () => void }>()
    let announcer: { announce: (message: string) => void } | undefined = $state()
    let advancedOpen = $state(false)
    // ⌘S is also File > Synchronize folders' accelerator, and ⌘A Select all's.
    const isSaveEcho = createKeyRoadEcho()

    const MODES: readonly { value: SyncMode; label: MessageKey; tip: MessageKey }[] = [
        { value: 'compareOnly', label: 'sync.mode.compareOnly', tip: 'sync.mode.compareOnly.tooltip' },
        { value: 'bothWays', label: 'sync.mode.bothWays', tip: 'sync.mode.bothWays.tooltip' },
        { value: 'updateRight', label: 'sync.mode.updateRight', tip: 'sync.mode.updateRight.tooltip' },
        { value: 'mirrorRight', label: 'sync.mode.mirrorRight', tip: 'sync.mode.mirrorRight.tooltip' },
    ]
    const modeOptions = $derived(MODES.map((m) => ({ value: m.value, label: tString(m.label), tooltip: tString(m.tip) })))
    const compareByItems = $derived([
        { value: 'dateAndSize', label: tString('sync.compareBy.dateAndSize') },
        { value: 'sizeOnly', label: tString('sync.compareBy.sizeOnly') },
        { value: 'content', label: tString('sync.compareBy.content') },
    ])

    /** The arrow filters: a glyph and a count, named for a screen reader. */
    const GLYPH_FILTERS: readonly { key: keyof SyncShowFilters; icon: IconName; name: MessageKey }[] = [
        { key: 'leftToRight', icon: 'arrow-right', name: 'sync.show.leftToRight' },
        { key: 'equal', icon: 'equal', name: 'sync.show.equal' },
        { key: 'differs', icon: 'equal-not', name: 'sync.show.differs' },
        { key: 'rightToLeft', icon: 'arrow-left', name: 'sync.show.rightToLeft' },
    ]

    const counts = $derived(tool.counts)
    const onReview = $derived(tool.step === 'review')
    const differences = $derived(counts === null ? 0 : counts.leftToRight + counts.differs + counts.rightToLeft)
    const plan = $derived(tool.review?.summary ?? null)
    const copies = $derived(
        plan === null
            ? 0
            : [plan.olderOverwritesNewer, plan.overwrites, plan.copiesToRight, plan.copiesToLeft].reduce((n, g) => n + g.files + g.folders, 0),
    )
    const deletes = $derived(
        plan === null
            ? 0
            : [plan.trashLeft, plan.trashRight, plan.permanentLeft, plan.permanentRight].reduce((n, g) => n + g.files + g.folders, 0),
    )
    const canReview = $derived(tool.phase === 'ready' && tool.mode !== 'compareOnly')
    const canStart = $derived(
        onReview && tool.phase === 'ready' && !tool.starting && (tool.review?.guards.refusals.length ?? 1) === 0 && copies + deletes > 0,
    )
    const blank = $derived.by((): string | null => {
        if (tool.phase === 'failed' && tool.failure !== null) return problemText(tool.failure)
        if (counts === null || tool.grid.count > 0) return null
        if (counts.duplicates + counts.singles === 0) return tString('sync.empty.bothEmpty')
        if (differences === 0 && !tool.filters.equal) return tString('sync.empty.match')
        return tString('sync.empty.filtered')
    })

    function walkCount(side: SyncSide): string {
        const progress = tool.walk[side]
        const count = progress === null ? 0 : progress.files + progress.folders
        return tString('sync.walk.side', { count, countText: formatInteger(count) })
    }

    function focusGrid(): void {
        untrack(() => bodyEl?.querySelector<HTMLElement>('[role="treegrid"]')?.focus())
    }

    onMount(() => {
        void tool.open()
        void tool.loadProfiles()
        requestAnimationFrame(focusGrid)
        const releases = [
            // F2 is File > Rename's accelerator, ⌘S File > Synchronize folders', ⌘A Select all's.
            claimMenuCommand('file.rename', () => {
                profilesControl?.pressOpenKey('menu')
            }),
            claimMenuCommand('file.synchronizeFolders', () => {
                if (!isSaveEcho('menu')) profilesControl?.openSave()
            }),
            claimMenuCommand('selection.selectAll', () => {
                if (onReview) return false
                tool.grid.selectAll()
                return true
            }),
        ]
        return () => {
            for (const release of releases) release()
        }
    })

    onDestroy(() => {
        tool.dispose()
    })

    function close(): void {
        closeSyncDialog()
        void Promise.resolve().then(() => host?.refocus())
    }

    function actionSetWords(applied: number, action: string): string {
        return tString('sync.announce.actionSet', { count: applied, countText: formatInteger(applied), action })
    }

    async function view(side: SyncSide): Promise<void> {
        const path = await tool.pathOf(tool.grid.cursorIndex, side)
        if (path === null) {
            announcer?.announce(tString('sync.view.noFile', { side }))
            return
        }
        await openFileViewer(path, side === 'left' ? tool.left.volumeId : tool.right.volumeId)
    }

    /** Compare by content on the cursor row: its two files, each read through its own side's volume. */
    async function compareFiles(): Promise<void> {
        const inputs = await tool.compareInputsOf(tool.grid.cursorIndex)
        if (inputs === null) {
            announcer?.announce(tString('sync.compareByContent.needsTwoFiles'))
            return
        }
        await openCompareWindow(inputs.left, inputs.right)
    }

    async function runRow(action: RowActionKind, lead?: number): Promise<void> {
        const outcome = await tool.act(action, lead)
        if (outcome.refusal !== null) announcer?.announce(outcome.refusal)
        else if (outcome.applied > 0) {
            const words =
                outcome.action === null ? tString('commands.synchronizeFoldersResetAction.label') : actionWords(outcome.action)
            const set = actionSetWords(outcome.applied, words)
            // A pick that switched the mode says so too: the whole plan changed with it.
            announcer?.announce(outcome.switched === null ? set : joinSentences([set, outcome.switched]))
        }
    }

    /** The intents that carry nothing beyond their kind. */
    const PLAIN: Record<Exclude<SyncKeyIntent['kind'], 'row' | 'view' | 'extend' | 'filter'>, () => unknown> = {
        selectAll: () => {
            tool.grid.selectAll()
        },
        compare: () => tool.compareAgain(),
        swap: () => tool.swapSides(),
        profiles: () => {
            profilesControl?.pressOpenKey('keyboard')
        },
        saveProfile: () => {
            if (!isSaveEcho('keyboard')) profilesControl?.openSave()
        },
        review: () => goToReview(),
        start: () => start(),
        compareFiles: () => compareFiles(),
    }

    async function run(intent: SyncKeyIntent): Promise<void> {
        if (intent.kind === 'row') await runRow(intent.action, intent.lead)
        else if (intent.kind === 'view') await view(intent.side)
        else if (intent.kind === 'extend') tool.grid.extend(intent.delta)
        else if (intent.kind === 'filter') await tool.toggleFilter(intent.key)
        else await PLAIN[intent.kind]()
    }

    async function goToReview(): Promise<void> {
        if (!canReview) return
        await tool.goToReview()
    }

    async function backToGrid(): Promise<void> {
        tool.backToGrid()
        await tick()
        focusGrid()
    }

    function toastsFor(answer: SyncStartedAnswer): void {
        if (answer.changedSinceComparison > 0) {
            const count = answer.changedSinceComparison
            addToast(tString('sync.started.leftOut', { count, countText: formatInteger(count) }), { level: 'warn' })
        }
        if (answer.heldBack > 0) {
            addToast(tString('sync.started.heldBack', { count: answer.heldBack, countText: formatInteger(answer.heldBack) }), { level: 'warn' })
        }
    }

    async function start(): Promise<void> {
        if (!canStart) return
        const answer = await tool.start()
        if (answer === null) {
            if (tool.notice !== null) announcer?.announce(tool.notice)
            return
        }
        toastsFor(answer)
        const [left, right] = [tool.left, tool.right]
        closeSyncDialog()
        // After the dialog is gone: the progress dialog takes the main window's one modal slot.
        void tick().then(() => {
            host?.foregroundOperation({
                operationId: answer.operationId,
                operationType: 'sync',
                sourcePath: left.path,
                destinationPath: right.path,
                reverses: null,
            })
        })
    }

    function handleKeydown(e: KeyboardEvent): void {
        const inGrid = e.target instanceof Element && e.target.closest('[role="treegrid"]') !== null
        const intent = syncKeyOf(e, { inGrid, onReview })
        if (intent === null) return
        claimKey(e)
        void run(intent)
    }
</script>

<ModalDialog
    titleId="synchronize-folders-title"
    dialogId="synchronize-folders"
    resizable
    fillBody
    containerStyle="width: min(1100px, 94vw); min-width: 720px; height: min(760px, 88vh)"
    onclose={close}
    onescape={onReview ? () => void backToGrid() : undefined}
    onkeydown={handleKeydown}
    keyScope="Main window/Synchronize folders"
    {startedBy}
>
    {#snippet title()}
        <span>{tString('sync.title')}</span>
    {/snippet}

    <div class="sheet" bind:this={bodyEl}>
        <div class="folders">
            <div class="folder">
                <span class="folder-label type-caption">{tString('sync.leftFolder')}</span>
                <span class="folder-path" use:useShortenMiddle={{ text: tool.left.path, preferBreakAt: '/' }}></span>
            </div>
            {#if onReview}
                <span class="direction" aria-hidden="true"><Icon name="arrow-right" size={14} /></span>
            {:else}
                <Button
                    size="mini"
                    aria-label={tString('sync.swapSides')}
                    tooltipContent={{ text: tString('sync.swapSides'), shortcut: shortcutAsText('synchronizeFolders.swapSides', 'tooltip') }}
                    onclick={() => { void tool.swapSides() }}
                >
                    <Icon name="arrow-left-right" size={14} />
                </Button>
            {/if}
            <div class="folder">
                <span class="folder-label type-caption">{tString('sync.rightFolder')}</span>
                <span class="folder-path" use:useShortenMiddle={{ text: tool.right.path, preferBreakAt: '/' }}></span>
            </div>
        </div>

        {#if !onReview}
            <div class="options">
                <ToggleGroup
                    semantics="toggles"
                    value={tool.mode}
                    options={modeOptions}
                    onChange={(value: string) => { tool.setMode(value as SyncMode) }}
                    ariaLabel={tString('sync.mode.label')}
                />
                <span class="option">
                    <span class="type-caption">{tString('sync.compareBy.label')}</span>
                    <Select
                        items={compareByItems}
                        value={tool.options.by}
                        onChange={(value: string) => { tool.setOptions({ by: value as CompareBy }) }}
                        ariaLabel={tString('sync.compareBy.label')}
                    />
                </span>
                <span class="option-box">
                    <Checkbox checked={tool.options.subfolders} onCheckedChange={(on: boolean) => { tool.setOptions({ subfolders: on }) }}>
                        {tString('sync.subfolders')}
                    </Checkbox>
                </span>
                <span class="option-box">
                    <Checkbox checked={tool.options.includeHidden} onCheckedChange={(on: boolean) => { tool.setOptions({ includeHidden: on }) }}>
                        {tString('sync.hiddenFiles')}
                    </Checkbox>
                </span>
                <label class="option filter" use:tooltip={{ text: tString('sync.filter.tooltip') }}>
                    <span class="type-caption">{tString('sync.filter.label')}</span>
                    <TextInput
                        value={tool.filterText}
                        mono
                        containerStyle="flex: 1 1 auto; min-width: 0"
                        oninput={(e: Event) => { tool.setFilterText((e.currentTarget as HTMLInputElement).value) }}
                        ariaLabel={tString('sync.filter.label')}
                    />
                </label>
                <LinkButton aria-expanded={advancedOpen} aria-controls="sync-advanced" onclick={() => (advancedOpen = !advancedOpen)}>
                    {tString('sync.advanced')}
                </LinkButton>
            </div>

            {#if advancedOpen}
                <div class="advanced" id="sync-advanced">
                    <span class="option-box" use:tooltip={{ text: tString('sync.ignoreHourShift.tooltip') }}>
                        <Checkbox checked={tool.options.ignoreHourShift} onCheckedChange={(on: boolean) => { tool.setOptions({ ignoreHourShift: on }) }}>
                            {tString('sync.ignoreHourShift')}
                        </Checkbox>
                    </span>
                    <span class="option">
                        <span class="type-caption">{tString('sync.timeOffset')}</span>
                        <NumberInput
                            value={tool.options.timeOffsetSecs / 3600}
                            min={-24}
                            max={24}
                            step={0.25}
                            unit={tString('sync.timeOffset.unit')}
                            ariaLabel={tString('sync.timeOffset')}
                            onChange={(hours: number) => { tool.setOptions({ timeOffsetSecs: Math.round(hours * 3600) }) }}
                        />
                    </span>
                </div>
            {/if}

            <div class="show-row">
                <span class="type-caption show-label">{tString('sync.show.label')}</span>
                {#each GLYPH_FILTERS as filter (filter.key)}
                    {@const countText = formatInteger(counts?.[filter.key] ?? 0)}
                    <Chip
                        variant="toggle"
                        pressed={tool.filters[filter.key]}
                        label={countText}
                        ariaLabel={tString('sync.show.glyphButton', { name: tString(filter.name), countText })}
                        tooltipContent={{ text: tString(filter.name), shortcut: shortcutAsText(FILTER_COMMANDS[filter.key], 'tooltip') }}
                        onActivate={() => { void tool.toggleFilter(filter.key) }}
                    >
                        {#snippet leading()}<Icon name={filter.icon} size={14} />{/snippet}
                    </Chip>
                {/each}
                <span class="show-gap"></span>
                {#each ['duplicates', 'singles'] as const as key (key)}
                    {@const label = tString(key === 'duplicates' ? 'sync.show.duplicates' : 'sync.show.singles', { countText: formatInteger(counts?.[key] ?? 0) })}
                    <Chip
                        variant="toggle"
                        pressed={tool.filters[key]}
                        {label}
                        tooltipContent={{ text: label, shortcut: shortcutAsText(FILTER_COMMANDS[key], 'tooltip') }}
                        onActivate={() => { void tool.toggleFilter(key) }}
                    />
                {/each}
                <span class="status type-caption" role="status">
                    {#if tool.phase === 'opening' || tool.phase === 'walking'}
                        <Spinner size="sm" />
                        <span>{tString('sync.walk.progress', { leftCount: walkCount('left'), rightCount: walkCount('right') })}</span>
                    {:else if tool.phase === 'comparing'}
                        <Spinner size="sm" />
                        {#if tool.content !== null}
                            <span>{tString('sync.content.progress', { settledText: formatInteger(tool.content.settled), totalText: formatInteger(tool.content.total) })}</span>
                        {/if}
                    {:else if tool.phase === 'ready' && counts !== null && counts.contentPending > 0}
                        <LinkButton onclick={() => { void tool.compareContents() }}>
                            {tString('sync.content.compare', { count: counts.contentPending, countText: formatInteger(counts.contentPending) })}
                        </LinkButton>
                    {:else if tool.phase === 'ready' && counts !== null && differences === 0 && tool.grid.count > 0}
                        <span>{tString('sync.empty.match')}</span>
                    {/if}
                </span>
                {#if tool.working}
                    <Button size="mini" onclick={() => { void tool.stop() }}>{tString('sync.stop')}</Button>
                {:else}
                    <Button
                        size="mini"
                        tooltipContent={{ text: tString('sync.compareAgain'), shortcut: shortcutAsText('synchronizeFolders.compare', 'tooltip') }}
                        onclick={() => { void tool.compareAgain() }}
                    >
                        {tString('sync.compareAgain')}
                    </Button>
                {/if}
            </div>
        {/if}

        <!-- A problem (warning-toned), else what the last pick switched (the mode and its plan). -->
        <p
            class="notice"
            class:is-note={tool.notice === null && tool.modeNote !== null}
            role="alert"
            use:tooltip={(tool.notice ?? tool.modeNote) ? { text: tool.notice ?? tool.modeNote ?? '', overflowOnly: true } : undefined}
        >
            {tool.notice ?? tool.modeNote ?? ''}
        </p>

        {#if onReview && tool.review !== null}
            <SyncReview review={tool.review} />
        {:else if !onReview}
            <div class="well">
                {#if blank !== null}
                    <div class="blank type-description" class:is-problem={tool.failure !== null && isSideProblem(tool.failure)}>
                        <p>{blank}</p>
                    </div>
                {:else}
                    <SyncGrid {tool} onIntent={(intent: SyncKeyIntent) => { void run(intent) }} />
                {/if}
            </div>
        {/if}

        <LiveAnnouncer bind:this={announcer} />
    </div>

    {#snippet footerLeading()}
        <div class="footer-leading">
            <SyncProfilesControl bind:this={profilesControl} {tool} />
            <span class="summary type-caption" role="status">
                {#if plan !== null && tool.mode !== 'compareOnly'}
                    {#if copies + deletes + plan.undecided === 0}
                        {tString('sync.summary.nothing')}
                    {:else}
                        {#if copies > 0}<span>{tString('sync.summary.copies', { count: copies, countText: formatInteger(copies) })}</span>{/if}
                        {#if deletes > 0}<span>{tString('sync.summary.deletes', { count: deletes, countText: formatInteger(deletes) })}</span>{/if}
                        {#if plan.undecided > 0}<span>{tString('sync.summary.undecided', { count: plan.undecided, countText: formatInteger(plan.undecided) })}</span>{/if}
                    {/if}
                {/if}
            </span>
        </div>
    {/snippet}
    {#snippet footer()}
        {#if onReview}
            <Button onclick={() => { void backToGrid() }}>{tString('sync.back')}</Button>
            <Button
                variant="primary"
                isDefault
                disabled={!canStart}
                tooltipContent={canStart ? undefined : { text: tString('sync.start.blockedTip') }}
                onclick={() => { void start() }}
            >
                {tString('sync.start')}
            </Button>
        {:else}
            <Button onclick={close}>{tString('sync.cancel')}</Button>
            <Button
                variant="primary"
                disabled={!canReview}
                keyHint={{ commandId: 'synchronizeFolders.review' }}
                tooltipContent={tool.mode === 'compareOnly' ? { text: tString('sync.review.compareOnlyTip') } : undefined}
                onclick={() => { void goToReview() }}
            >
                {tString('sync.review')}
            </Button>
        {/if}
    {/snippet}
</ModalDialog>

<style>
    .sheet {
        display: flex;
        flex-direction: column;
        gap: var(--spacing-sm);
        height: 100%;
        min-height: 0;
    }

    .folders {
        display: grid;
        grid-template-columns: minmax(0, 1fr) auto minmax(0, 1fr);
        align-items: end;
        gap: var(--spacing-sm);
    }

    .folder {
        display: flex;
        flex-direction: column;
        gap: var(--spacing-xxs);
        min-width: 0;
    }

    .folder-label {
        color: var(--color-text-secondary);
    }

    .folder-path {
        padding: var(--spacing-xs) var(--spacing-sm);
        border: 1px solid var(--color-border-subtle);
        border-radius: var(--radius-input);
        background: var(--color-bg-primary);
        font-family: var(--font-mono);
        min-width: 0;
    }

    .options,
    .advanced,
    .show-row {
        display: flex;
        flex-wrap: wrap;
        align-items: center;
        gap: var(--spacing-sm) var(--spacing-md);
    }

    .option {
        display: flex;
        align-items: center;
        gap: var(--spacing-sm);
    }

    .option-box {
        display: flex;
    }

    .filter {
        flex: 1 1 160px;
        min-width: 0;
    }

    .direction {
        display: inline-flex;
        padding: 0 var(--spacing-xs) var(--spacing-xs);
        color: var(--color-text-tertiary);
    }

    .show-row {
        gap: var(--spacing-xs);
    }

    .show-label {
        color: var(--color-text-secondary);
        margin-right: var(--spacing-xs);
    }

    .show-gap {
        width: var(--spacing-sm);
    }

    .status {
        display: flex;
        align-items: center;
        gap: var(--spacing-xs);
        flex: 1 1 auto;
        justify-content: flex-end;
        min-width: 0;
        color: var(--color-text-secondary);
        white-space: nowrap;
        overflow: hidden;
    }

    .notice {
        margin: 0;
        min-height: calc(var(--font-size-sm) * var(--font-line-height-normal));
        overflow: hidden;
        white-space: nowrap;
        text-overflow: ellipsis;
        color: var(--color-warning-text);
        font-size: var(--font-size-sm); /* allowed-typography: sm in warning colour: no named style carries a status colour */
    }

    /* A mode the last pick switched to: news, not a problem. */
    .notice.is-note {
        color: var(--color-text-secondary);
    }

    .well {
        display: flex;
        flex-direction: column;
        flex: 1 1 auto;
        min-height: 150px;
        border: 1px solid var(--color-border-subtle);
        border-radius: var(--radius-md);
        background: var(--color-bg-primary);
        overflow: hidden;
    }

    .blank {
        flex: 1 1 auto;
        display: flex;
        align-items: center;
        justify-content: center;
        padding: var(--spacing-xl);
        text-align: center;
    }

    .blank p {
        margin: 0;
    }

    .blank.is-problem {
        color: var(--color-warning-text);
    }

    .footer-leading {
        display: flex;
        align-items: center;
        gap: var(--spacing-md);
        min-width: 0;
    }

    .summary {
        display: flex;
        gap: var(--spacing-sm);
        color: var(--color-text-secondary);
        white-space: nowrap;
    }
</style>
