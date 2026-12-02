<script lang="ts">
    /**
     * "Protect with a password" for the Compress mode of the transfer dialog.
     *
     * Presentational: `TransferDialog` owns the values (bound in) and the
     * confirm gates. The password lives in that local state ONLY: never in a
     * setting, a store, the MCP dialog mirror, or a log line. Off by default;
     * unticking clears both fields and "Encrypt filenames". That second box
     * (a 7z's header encryption) shows only for a 7z that is being protected,
     * at the end of the checkbox row. Showing the password drops the
     * confirmation field: a visible typo needs no second typing.
     */
    import { tick } from 'svelte'
    import Checkbox from '#lib/ui/Checkbox.svelte'
    import TextInput from '#lib/ui/TextInput.svelte'
    import InfoTip from '#lib/ui/InfoTip.svelte'
    import Icon from '#lib/ui/Icon.svelte'
    import { mayBeToolRaised } from '#lib/ui/tool-raised.js'
    import { tooltip } from '#lib/tooltip/tooltip.js'
    import { tString } from '#lib/intl/messages.svelte.js'
    import { isPlainEnter } from '#lib/ui/dialog-keys.js'
    import type { CompressFormat } from './compress-format'

    interface Props {
        enabled?: boolean
        password?: string
        confirm?: string
        /** 7z only: hide the filenames too. Cleared with the protect box; the dialog also clears it on a switch to zip. */
        encryptFilenames?: boolean
        /** The password shows as plain text; then one field is enough and the confirmation goes. */
        revealed?: boolean
        /** The archive format being made; it words the info tip and decides whether "Encrypt filenames" exists. */
        format?: CompressFormat
        /** Locks the section while a confirm is on its way: the password it carries is already taken. */
        disabled?: boolean
        /** Enter inside a field presses the dialog's confirm, which refuses an invalid state itself. */
        onSubmit?: () => void
    }

    /* eslint-disable prefer-const -- $bindable() requires `let` destructuring */
    let {
        enabled = $bindable(false),
        password = $bindable(''),
        confirm = $bindable(''),
        encryptFilenames = $bindable(false),
        revealed = $bindable(false),
        format = 'zip',
        disabled = false,
        onSubmit,
    }: Props = $props()
    /* eslint-enable prefer-const */

    let passwordInputRef: HTMLInputElement | undefined = $state()

    const mismatch = $derived(!revealed && password.length > 0 && confirm.length > 0 && password !== confirm)
    const fieldType = $derived(revealed ? 'text' : 'password')
    const toggleLabel = $derived(tString(revealed ? 'settings.control.hideValue' : 'settings.control.showValue'))

    function handleEnabledChange(next: boolean) {
        if (next) {
            // Read before taking focus: text typed in the Ask Cmdr rail mustn't land in the password.
            if (!mayBeToolRaised()) void tick().then(() => passwordInputRef?.focus())
            return
        }
        password = ''
        confirm = ''
        encryptFilenames = false
        revealed = false
    }

    /** Showing or hiding starts the confirmation over: shown, there is none; hidden again, it's typed afresh. */
    function toggleReveal() {
        revealed = !revealed
        confirm = ''
    }

    function handleKeydown(event: KeyboardEvent) {
        // Plain Return only: an input method's Return commits its composition, not the dialog.
        if (!isPlainEnter(event)) return
        // Claimed here, like the path box: the dialog's own Enter would press confirm a second time.
        event.preventDefault()
        event.stopPropagation()
        onSubmit?.()
    }
</script>

<div class="compress-encryption">
    <div class="toggle-row">
        <Checkbox bind:checked={enabled} {disabled} onCheckedChange={handleEnabledChange}
            >{tString('fileOperations.transferDialog.compressPassword.toggle')}</Checkbox
        >
        <InfoTip
            label={tString('fileOperations.transferDialog.compressPassword.infoLabel')}
            text={tString(
                format === '7z'
                    ? 'fileOperations.transferDialog.compressPassword.info7z'
                    : 'fileOperations.transferDialog.compressPassword.info',
            )}
        />
        {#if enabled && format === '7z'}
            <span class="toggle-row-end">
                <Checkbox bind:checked={encryptFilenames} {disabled}
                    >{tString('fileOperations.transferDialog.compressPassword.encryptFilenames')}</Checkbox
                >
            </span>
        {/if}
    </div>

    {#if enabled}
        <div class="password-block">
            <div class="fields">
                <span class="field">
                    <TextInput
                        bind:inputElement={passwordInputRef}
                        bind:value={password}
                        type={fieldType}
                        ariaLabel={tString('fileOperations.transferDialog.compressPassword.label')}
                        placeholder={tString('fileOperations.transferDialog.compressPassword.label')}
                        autocomplete="new-password"
                        autocapitalize="off"
                        autocorrect="off"
                        spellcheck={false}
                        {disabled}
                        onkeydown={handleKeydown}
                    >
                        {#snippet trailing()}{@render revealToggle()}{/snippet}
                    </TextInput>
                </span>
                {#if !revealed}
                    <span class="field">
                        <TextInput
                            bind:value={confirm}
                            type="password"
                            invalid={mismatch}
                            aria-describedby={mismatch ? 'compress-password-mismatch' : undefined}
                            ariaLabel={tString('fileOperations.transferDialog.compressPassword.confirmLabel')}
                            placeholder={tString('fileOperations.transferDialog.compressPassword.confirmLabel')}
                            autocomplete="new-password"
                            autocapitalize="off"
                            autocorrect="off"
                            spellcheck={false}
                            {disabled}
                            onkeydown={handleKeydown}
                        />
                    </span>
                {/if}
            </div>
            <!-- The live region stays mounted (empty, zero height) for as long as the fields
                 are: one that appears WITH its text often goes unannounced. -->
            <div role="status">
                {#if mismatch}
                    <p id="compress-password-mismatch" class="mismatch">
                        {tString('fileOperations.transferDialog.compressPassword.mismatch')}
                    </p>
                {/if}
            </div>
        </div>
    {/if}
</div>

{#snippet revealToggle()}
    <button
        class="reveal-toggle hit-target"
        type="button"
        onclick={toggleReveal}
        {disabled}
        aria-label={toggleLabel}
        use:tooltip={toggleLabel}
    >
        <Icon name={revealed ? 'eye-off' : 'eye'} size={14} aria-hidden="true" />
    </button>
{/snippet}

<style>
    .compress-encryption {
        display: flex;
        flex-direction: column;
        gap: var(--spacing-sm);
    }

    .toggle-row {
        display: flex;
        flex-wrap: wrap;
        align-items: center;
        gap: var(--spacing-xs) var(--spacing-md);
    }

    /* "Encrypt filenames" sits at the row's far end, and wraps under it in a narrow dialog.
       The padding makes room for the checkbox's pointer band, with a little air to spare:
       a labeled `Checkbox` grows its clickable area by `--spacing-xs` all round and cancels
       it with a negative margin, so flush against the right edge it would stick out that
       far and scroll the dialog sideways once a classic scrollbar eats the body's inset. */
    .toggle-row-end {
        margin-left: auto;
        padding-right: var(--spacing-sm);
    }

    /* Password and confirmation side by side; revealed, the password alone takes the row. */
    .fields {
        display: flex;
        gap: var(--spacing-sm);
    }

    /* A flex box, so its field stretches to the row: the one with the reveal button is
       a touch taller, and the confirmation matches it. */
    .field {
        display: flex;
        flex: 1 1 0;
        min-width: 0;
    }

    /* No gap of its own: the always-mounted, usually empty status adds no height. */
    .password-block {
        display: flex;
        flex-direction: column;
    }

    .mismatch {
        margin: var(--spacing-sm) 0 0;
        color: var(--color-error);
        font-size: var(--font-size-sm);
    }

    .reveal-toggle {
        display: flex;
        align-items: center;
        justify-content: center;
        width: 20px;
        height: 20px;
        border: none;
        border-radius: var(--radius-sm);
        background: transparent;
        color: var(--color-text-tertiary);
    }

    .reveal-toggle:hover {
        color: var(--color-text-primary);
        background: var(--color-bg-tertiary);
    }

    .reveal-toggle:focus-visible {
        outline: 2px solid var(--color-accent);
        outline-offset: 1px;
    }
</style>
