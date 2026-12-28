<script lang="ts">
    import { onMount } from 'svelte'
    import { asset } from '$app/paths'
    import { getCachedStatus, getCachedUpdateTerms } from './licensing-store.svelte'
    import { openExternalUrl } from '#lib/tauri-commands/index.js'
    import ModalDialog from '#lib/ui/ModalDialog.svelte'
    import LinkButton from '#lib/ui/LinkButton.svelte'
    import Trans from '#lib/intl/Trans.svelte'
    import { tString } from '#lib/intl/messages.svelte.js'
    import { formatLicenseDate } from '#lib/settings/sections/license-section-utils.js'
    import { GITHUB_ISSUES_URL } from '#lib/beta-links.js'
    import { RENEW_URL } from './renew-url'

    interface Props {
        onClose: () => void
    }

    const { onClose }: Props = $props()

    // Get license info
    const status = getCachedStatus()
    const updateTerms = getCachedUpdateTerms()
    /** A license whose updates ended, and that the person here can renew. */
    const canRenew = updateTerms !== null && updateTerms.hasEnded && !updateTerms.managed

    // Version will be loaded from Tauri
    let version = $state('0.0.0')

    onMount(async () => {
        try {
            const { getVersion } = await import('@tauri-apps/api/app')
            version = await getVersion()
        } catch {
            // Not in Tauri environment
        }
    })


    // Get descriptive license text
    function getLicenseDescription(): string {
        if (updateTerms && !updateTerms.coversRunningVersion) {
            return tString('licensing.updates.notCovered')
        }
        if (!status) {
            return tString('licensing.about.noLicense')
        }
        switch (status.type) {
            case 'commercial': {
                const org = status.organizationName || tString('licensing.about.fallbackOrg')
                if (status.licenseType === 'commercial_perpetual') {
                    return tString('licensing.about.perpetual', { org })
                }
                const expiresAt = formatLicenseDate(status.expiresAt)
                return expiresAt
                    ? tString('licensing.about.commercialUntil', { org, date: expiresAt })
                    : tString('licensing.about.commercial', { org })
            }
            case 'expired': // Fallthrough, no shaming needed for the expired license
            case 'personal':
            default:
                return tString('licensing.about.noLicense')
        }
    }

    // Determine if we should show the license purchase link
    function shouldShowLicenseLink(): boolean {
        if (updateTerms) return false
        if (!status) return true
        if (status.type === 'personal') return true
        if (status.type === 'expired') return true
        return false
    }

    function handleLinkClick(url: string) {
        return (event: MouseEvent) => {
            event.preventDefault()
            void openExternalUrl(url)
        }
    }
</script>

{#snippet github(children: import('svelte').Snippet)}
    <LinkButton
        href={GITHUB_ISSUES_URL}
        target="_blank"
        rel="noopener noreferrer"
        onclick={handleLinkClick(GITHUB_ISSUES_URL)}>{@render children()}</LinkButton
    >
{/snippet}

<ModalDialog
    titleId="about-title"
    blur
    dialogId="about"
    onclose={onClose}
    containerStyle="min-width: 380px; max-width: 480px"
>
    {#snippet title()}
        <!-- Title is visually hidden, app name serves as the visual title -->
        <span class="sr-only">{tString('licensing.about.srTitle')}</span>
    {/snippet}

    <div class="about-content">
        <img class="app-icon" src={asset('logo.svg')} alt="" width="80" height="80" />

        <p class="app-name">{tString('licensing.about.appName')}</p>
        <p class="app-tagline">{tString('licensing.about.tagline')}</p>

        <div class="version-info">
            <span class="version">{tString('licensing.about.version', { version })}</span>
            <p class="beta-note type-caption">
                <Trans key="licensing.about.betaNote" snippets={{ github }} />
            </p>
        </div>

        <div class="license-info">
            <p class="license-description">{getLicenseDescription()}</p>
        </div>

        <p class="ai-attribution type-hint">{tString('licensing.about.aiAttribution')}</p>

        <div class="links">
            <a href="https://getcmdr.com" onclick={handleLinkClick('https://getcmdr.com')}
                >{tString('licensing.about.linkWebsite')}</a
            >
            {#if shouldShowLicenseLink()}
                <span class="separator">•</span>
                <a href="https://getcmdr.com/pricing" onclick={handleLinkClick('https://getcmdr.com/pricing')}
                    >{tString('licensing.about.linkGetLicense')}</a
                >
            {/if}
            {#if canRenew}
                <span class="separator">•</span>
                <a href="https://getcmdr.com/renew" onclick={handleLinkClick(RENEW_URL)}
                    >{tString('licensing.expiration.renew')}</a
                >
            {/if}
            <span class="separator">•</span>
            <a href="https://github.com/getcmdr/cmdr" onclick={handleLinkClick('https://github.com/getcmdr/cmdr')}
                >{tString('licensing.about.linkGithub')}</a
            >
            <span class="separator">•</span>
            <a href="https://discord.gg/4BVafBneKJ" onclick={handleLinkClick('https://discord.gg/4BVafBneKJ')}
                >{tString('licensing.about.linkDiscord')}</a
            >
        </div>

        <p class="copyright type-hint">{tString('licensing.about.copyright')}</p>
    </div>
</ModalDialog>

<style>
    .sr-only {
        position: absolute;
        width: 1px;
        height: 1px;
        padding: 0;
        margin: -1px;
        overflow: hidden;
        clip-path: inset(50%);
        white-space: nowrap;
        border: 0;
    }

    .about-content {
        text-align: center;
    }

    .app-icon {
        display: block;
        width: 80px;
        height: 80px;
        margin: 0 auto var(--spacing-lg);
    }

    .app-name {
        /* allowed-typography: display size, bigger than any named style */
        font-size: 28px;
        font-weight: var(--font-weight-semibold); /* allowed-typography: display size pairs with semibold */
        margin: 0 0 var(--spacing-xs);
    }

    .app-tagline {
        color: var(--color-text-secondary);
        margin: 0 0 var(--spacing-lg);
    }

    .version-info {
        margin-bottom: var(--spacing-xl);
    }

    .version {
        color: var(--color-text-secondary);
    }

    .beta-note {
        margin: var(--spacing-xs) 0 0;
    }

    .license-info {
        background: var(--color-bg-tertiary);
        border-radius: var(--radius-lg);
        padding: var(--spacing-lg) var(--spacing-xl);
        margin-bottom: var(--spacing-xl);
    }

    .license-description {
        line-height: var(--font-line-height-prose);
        margin: 0;
    }

    .ai-attribution {
        margin: 0 0 var(--spacing-lg);
    }

    .links {
        margin-bottom: var(--spacing-lg);
    }

    .links a {
        color: var(--color-accent-text);
        text-decoration: none;
    }

    .links a:hover {
        text-decoration: underline;
    }

    .separator {
        color: var(--color-text-secondary);
        margin: 0 var(--spacing-sm);
    }

    .copyright {
        margin: 0;
    }
</style>
