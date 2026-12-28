<script lang="ts">
    import { onDestroy, onMount, tick } from 'svelte'
    import SettingsSection from '../components/SettingsSection.svelte'
    import {
        openExternalUrl,
        getLicenseInfo,
        getLicenseStatus,
        getManagedLicenseState,
        getUpdateTerms,
        chooseUpdates,
        onManagedLicenseChanged,
        onUpdateTermsChanged,
        validateLicenseWithServer,
        emitExecuteCommand,
        type LicenseInfo,
        type LicenseStatus,
        type ManagedLicenseState,
        type UpdateChoice as Choice,
        type UpdateTerms,
    } from '#lib/tauri-commands/index.js'
    import Button from '#lib/ui/Button.svelte'
    import SectionCard from '#lib/ui/SectionCard.svelte'
    import Icon from '#lib/ui/Icon.svelte'
    import { tString } from '#lib/intl/messages.svelte.js'
    import { getLicenseTypeLabel, getStatusText, getUpdatesText } from './license-section-utils'
    import UpdateChoice from '#lib/licensing/UpdateChoice.svelte'
    import { onSharedUpdateState } from '#lib/updates/shared-update-state.svelte.js'
    import UpdateStatusLine from '#lib/updates/UpdateStatusLine.svelte'
    import type { UpdateStatusReadable } from '#lib/updates/update-status-text.js'
    import RenewOffer from '#lib/licensing/RenewOffer.svelte'
    import { getAppLogger } from '#lib/logging/logger.js'
    import { closeSelfWindow } from '#lib/child-window-close.js'
    import { createMountScope } from '#lib/utils/mount-scope.js'

    const log = getAppLogger('settings')

    let licenseInfo = $state<LicenseInfo | null>(null)
    let licenseStatus = $state<LicenseStatus | null>(null)
    /** The organization manages the license when this isn't null, whatever its key is worth. */
    let managed = $state<ManagedLicenseState | null>(null)
    let updateTerms = $state<UpdateTerms | null>(null)
    /** What the choice shows while it isn't what the backend keeps yet. */
    let picked = $state<Choice | null>(null)
    /**
     * "Personal use" is picked and waits for its button: the next version would then replace one the license covers, and
     * picking a radio is one arrow key. "Stay" takes nothing away and counts at once.
     */
    let awaitsContinue = $state(false)
    /** They chose the update here, so its status shows. The main window runs it and says how it goes. */
    let followsUpdate = $state(false)
    let update = $state.raw<UpdateStatusReadable | null>(null)
    /** One that isn't genuine won't be on a second try either. */
    const canTryAgain = $derived(update !== null && update.failure !== null && update.failure.phase !== 'notGenuine')
    let choiceElement = $state<HTMLElement | null>(null)
    let isLoading = $state(true)
    /** Only the newest read counts, so a slow one can't put an older answer back. */
    let newestRead = 0

    async function load() {
        const thisRead = ++newestRead
        const [info, status, managedState, terms] = await Promise.all([
            getLicenseInfo().catch(() => null),
            getLicenseStatus().catch(() => null),
            getManagedLicenseState().catch(() => null),
            getUpdateTerms().catch(() => null),
        ])
        if (thisRead !== newestRead) return
        licenseInfo = info
        licenseStatus = status
        managed = managedState
        updateTerms = terms
        isLoading = false
    }

    /** Someone who renewed looks here first, so ask about it now. A renewal comes back as `onUpdateTermsChanged`. */
    async function askAboutRenewal() {
        if (!updateTerms?.hasEnded) return
        try {
            await validateLicenseWithServer()
        } catch {
            // No answer changes nothing; the backend asks again.
        }
    }

    const scope = createMountScope()
    onDestroy(() => {
        scope.dispose()
    })
    onMount(() => {
        void onManagedLicenseChanged(() => void load()).then((unlisten) => {
            scope.add(unlisten)
        })
        void onUpdateTermsChanged(() => void load()).then((unlisten) => {
            scope.add(unlisten)
        })
        void onSharedUpdateState((state) => {
            if (followsUpdate) update = state
        }).then((unlisten) => {
            scope.add(unlisten)
        })
        void load().then(askAboutRenewal)
    })

    const confirmNoteId = 'license-update-confirm-note'

    const hasLicense = $derived(licenseInfo !== null)

    // What the free Personal license covers, so the two buttons below read as the next step for
    // someone who needs more. The facts come out of `docs/business/pricing.md` § The live tiers and
    // `licensing.md` § Additional Use Grants: keep these in step with them, and keep the AI line's
    // "free during the beta" qualifier (pricing.md says why).
    const personalIncludes = $derived([
        tString('licensing.section.includedFeatures'),
        tString('licensing.section.includedMacs'),
        tString('licensing.section.includedUpdates'),
        tString('licensing.section.includedAi'),
    ])
    const statusText = $derived(getStatusText(licenseStatus))
    const updatesText = $derived(getUpdatesText(updateTerms))

    function handlePick(choice: Choice) {
        if (choice === 'personalUse' && updateTerms?.coversRunningVersion) {
            picked = choice
            awaitsContinue = true
        } else if (awaitsContinue && updateTerms?.choice === choice) {
            picked = null
            awaitsContinue = false
        } else {
            void handleChoice(choice)
        }
    }

    async function handleChoice(choice: Choice) {
        picked = choice
        awaitsContinue = false
        update = null
        followsUpdate = choice === 'personalUse'
        try {
            await chooseUpdates(choice)
        } catch (error) {
            log.error("Couldn't save the choice about updates: {error}", { error })
            followsUpdate = false
        }
        // What the radio shows is what the backend kept.
        await load()
        showWhatIsKept(choice)
    }

    /** Confirms it, or tries the update again. Either button goes away with the press, so the keyboard goes back to the option it confirmed. */
    async function handleUpdate() {
        void handleChoice('personalUse')
        await tick()
        choiceElement?.querySelector<HTMLInputElement>('input:checked')?.focus()
    }

    /** Unless they picked something else meanwhile. */
    function showWhatIsKept(choice: Choice) {
        if (picked === choice && !awaitsContinue) picked = null
    }

    async function handleManageLicense() {
        // Cross-window `execute-command` emit: this `commandId` must stay a valid frontend
        // `COMMAND_IDS` entry (it's narrowed by `isCommandId` in `+page.svelte` before
        // dispatch). The `rust-command-id-drift.test.ts` test pins it to the registry.
        await emitExecuteCommand('app.licenseKey')
        // Like every other settings-window self-close: the backend hides the window and destroys
        // it a moment later. See `#lib/child-window-close`.
        void closeSelfWindow()
    }

    async function handleBuyLicense() {
        await openExternalUrl('https://getcmdr.com/pricing')
    }
</script>

<SettingsSection title={tString('licensing.section.title')}>
    {#if isLoading}
        <p class="loading-text type-hint">{tString('licensing.section.loading')}</p>
    {:else}
        <SectionCard>
            {#if managed}
                <!-- Nothing below enters or removes a license: that's the organization's to do. -->
                <div class="managed">
                    <p>{tString('licensing.section.managed')}</p>
                    {#if managed === 'waitingForServer'}
                        <p class="managed-detail">{tString('licensing.section.managedWaiting')}</p>
                    {:else if managed === 'notWorking'}
                        <p class="managed-detail">{tString('licensing.section.managedNotWorking')}</p>
                    {/if}
                </div>
            {/if}
            <div class="license-info" class:last={managed !== null && !updateTerms?.hasEnded}>
                <div class="info-row">
                    <span class="info-label">{tString('licensing.section.labelType')}</span>
                    <span class="info-value type-field-label">{getLicenseTypeLabel(licenseInfo)}</span>
                </div>
                {#if licenseInfo?.organizationName}
                    <div class="info-row">
                        <span class="info-label">{tString('licensing.section.labelOrganization')}</span>
                        <span class="info-value type-field-label">{licenseInfo.organizationName}</span>
                    </div>
                {/if}
                {#if statusText}
                    <div class="info-row">
                        <span class="info-label">{tString('licensing.section.labelStatus')}</span>
                        <span
                            class="info-value type-field-label"
                            class:status-expired={licenseStatus?.type === 'expired'}
                            class:status-active={licenseStatus?.type === 'commercial'}>{statusText}</span
                        >
                    </div>
                {/if}
                {#if updatesText}
                    <div class="info-row">
                        <span class="info-label">{tString('licensing.updates.label')}</span>
                        <span class="info-value type-field-label">{updatesText}</span>
                    </div>
                {/if}
                {#if licenseInfo?.shortCode}
                    <div class="info-row">
                        <span class="info-label">{tString('licensing.section.labelKey')}</span>
                        <span class="info-value mono type-field-label">{licenseInfo.shortCode}</span>
                    </div>
                {/if}
            </div>

            {#if updateTerms?.hasEnded}
                <div class="updates-ended" class:last={managed !== null} bind:this={choiceElement}>
                    {#if !updateTerms.coversRunningVersion}
                        <p>{tString('licensing.updates.notCovered')}</p>
                    {/if}
                    {#if updateTerms.startsNext !== null}
                        <p>{tString('licensing.updates.startsNext', { version: updateTerms.startsNext })}</p>
                    {/if}
                    <h3 class="type-small-heading">{tString('licensing.updates.choiceLabel')}</h3>
                    <UpdateChoice
                        choice={picked ?? updateTerms.choice}
                        coversRunningVersion={updateTerms.coversRunningVersion}
                        managed={updateTerms.managed}
                        ariaLabel={tString('licensing.updates.choiceLabel')}
                        onChoose={handlePick}
                    />
                    {#if awaitsContinue}
                        <div class="confirm">
                            <Button
                                variant="primary"
                                size="mini"
                                aria-describedby={confirmNoteId}
                                onclick={() => void handleUpdate()}
                                >{tString('licensing.updates.updateForPersonalUse')}</Button
                            >
                            <p id={confirmNoteId}>{tString('licensing.updates.staysPersonal')}</p>
                        </div>
                    {:else if followsUpdate}
                        <div class="update-status">
                            <div class="update-status-text" role="status">
                                {#if update}<UpdateStatusLine {update} />{/if}
                            </div>
                            {#if canTryAgain}
                                <Button variant="secondary" size="mini" onclick={() => void handleUpdate()}
                                    >{tString('licensing.dialog.tryAgain')}</Button
                                >
                            {/if}
                        </div>
                    {/if}
                    <RenewOffer
                        managed={updateTerms.managed}
                        coversRunningVersion={updateTerms.coversRunningVersion}
                    />
                </div>
            {/if}

            {#if !hasLicense && !managed && !updateTerms}
                <div class="included">
                    <h3 class="included-title type-small-heading">{tString('licensing.section.includedTitle')}</h3>
                    <ul class="included-list">
                        {#each personalIncludes as item (item)}
                            <li>
                                <span class="included-glyph"><Icon name="check" size={14} aria-hidden="true" /></span>
                                <span>{item}</span>
                            </li>
                        {/each}
                    </ul>
                    <p class="commercial-line">{tString('licensing.section.commercialNeeded')}</p>
                </div>
            {/if}

            {#if !managed}
            <div class="actions">
                {#if hasLicense}
                    <Button variant="secondary" size="mini" onclick={handleManageLicense}
                        >{tString('licensing.section.manageKey')}</Button
                    >
                {:else}
                    <Button variant="secondary" size="mini" onclick={handleManageLicense}
                        >{tString('licensing.section.enterKey')}</Button
                    >
                    <Button variant="secondary" size="mini" onclick={handleBuyLicense}
                        >{tString('licensing.section.getLicense')}</Button
                    >
                {/if}
            </div>
            {/if}
        </SectionCard>
    {/if}
</SettingsSection>

<style>
    .loading-text {
        margin: 0;
    }

    /* No background/border/radius of its own: the wrapping SectionCard owns the
       card frame, so this is just the rows-plus-separator block inside it. */
    .license-info {
        margin-bottom: var(--spacing-md);
    }

    .license-info.last,
    .updates-ended.last {
        margin-bottom: 0;
    }

    .updates-ended {
        display: flex;
        flex-direction: column;
        gap: var(--spacing-sm);
        margin-bottom: var(--spacing-md);
    }

    .updates-ended p,
    .updates-ended h3 {
        margin: 0;
    }

    .confirm {
        display: flex;
        align-items: center;
        gap: var(--spacing-md);
    }

    .confirm :global(button) {
        flex: none;
    }

    .confirm p {
        color: var(--color-text-secondary);
    }

    .update-status {
        display: flex;
        flex-direction: column;
        align-items: flex-start;
        gap: var(--spacing-xs);
    }

    .update-status-text {
        display: flex;
        flex-direction: column;
        align-items: flex-start;
        gap: var(--spacing-xs);
        color: var(--color-text-secondary);
    }

    .managed {
        margin-bottom: var(--spacing-sm);
    }

    .managed p {
        margin: 0;
    }

    .managed-detail {
        color: var(--color-text-secondary);
    }

    .info-row {
        display: flex;
        justify-content: space-between;
        align-items: center;
        gap: var(--spacing-xl);
        padding: var(--spacing-sm) 0;
    }

    .info-row:not(:last-child) {
        border-bottom: 1px solid var(--color-border-subtle);
    }

    .info-label {
        color: var(--color-text-secondary);
        flex-shrink: 0;
    }

    .info-value {
        text-align: right;
    }

    .info-value.mono {
        font-family: var(--font-mono);
        letter-spacing: 0.02em;
    }

    .info-value.status-expired {
        color: var(--color-error);
    }

    .info-value.status-active {
        color: var(--color-toast-success-stripe);
    }

    .included {
        margin-bottom: var(--spacing-md);
    }

    .included-title {
        margin: 0 0 var(--spacing-xs);
    }

    .included-list {
        display: flex;
        flex-direction: column;
        gap: var(--spacing-xxs);
        margin: 0 0 var(--spacing-sm);
        padding: 0;
        list-style: none;
    }

    .included-list li {
        display: flex;
        align-items: center;
        gap: var(--spacing-xs);
    }

    .included-glyph {
        display: inline-flex;
        flex: none;
        color: var(--color-allow);
    }

    .commercial-line {
        margin: 0;
        color: var(--color-text-secondary);
    }

    .actions {
        display: flex;
        flex-wrap: wrap;
        gap: var(--spacing-sm);
    }
</style>
