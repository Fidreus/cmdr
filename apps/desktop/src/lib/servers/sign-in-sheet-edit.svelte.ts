/**
 * The sign-in sheet's edit mode: what it reads when it opens on a saved server, and what Save
 * writes (the store entry, the Remember flip, then a typed password), "Eject and save"
 * included. `SignInSheet.svelte` owns the form; a refused Save goes on screen through
 * `sign-in-sheet-rounds.svelte.ts`.
 */

import { formFromSmbHost, serverTargetFrom, smbAddressFrom, typedAccount, type ServerForm } from './server-form'
import { readEjectAndSaveOutcome, readSavedServerOutcome, type SaveOutcome } from './server-outcomes'
import { s3ProviderFrom } from './s3-form'
import { saveTargetSecret, savedEditForm, unattendedReconnectWarning } from './saved-server-io'
import type { SignInSheetRequest, SignInSheetResult } from './sign-in-contract'
import type { SignInRounds } from './sign-in-sheet-rounds.svelte'
import { ejectTechnicalDetail, renderEjectError } from '#lib/file-explorer/navigation/eject-error-messages.js'
import {
  cancelServerConnect,
  ejectAndUpdateSavedSmbHost,
  forgetServerSecret,
  hasServerSecret,
  newServerAttemptId,
  savedServerId,
  updateSavedS3Account,
  updateSavedServer,
  updateSavedSmbHost,
} from '#lib/tauri-commands/index.js'
import { getAppLogger } from '#lib/logging/logger.js'
import type { SavedServer, ServerTarget } from '#lib/ipc/bindings.js'

const log = getAppLogger('servers')

export interface SignInEditDeps {
  getRequest: () => SignInSheetRequest
  getForm: () => ServerForm
  setForm: (form: ServerForm) => void
  rounds: SignInRounds
  close: (result: SignInSheetResult) => void
}

export function createSignInEdit(deps: SignInEditDeps) {
  const { rounds } = deps
  /** The running "Eject and save"'s attempt id, which the sheet's Cancel calls off; `null` when none runs. */
  let ejectAttempt = $state<string | null>(null)
  /** The warning, when the backend says unattended reconnect can't work as things stand. */
  let storedSecretWarning = $state<string | null>(null)
  /** Whether the store held a secret when the sheet opened, for the password field's placeholder. */
  let secretStoredWhenOpened = $state(false)
  /** What Remember said when the sheet opened, so a flip can be written once, deliberately. */
  let rememberWhenOpened = false
  /**
   * The id the place has since a save that landed, which differs from the one the
   * sheet opened on once the save moved its address. Plain, not `$state`: nothing renders it.
   */
  let savedAs: string | null = null
  /** On an S3 account: the account's id since a save that moved its endpoint. */
  let accountSavedAs: string | null = null

  /**
   * What an S3 edit edits. ❗ The ACCOUNT carries the name and the secret, so Edit on
   * its row (no `placeVolumeId`) renames it and hides the bucket and the per-place
   * switch; a PLACE (a bucket, or the root) keeps its switch and has no name of its
   * own, since a bucket reads as itself. `null` for every other protocol.
   */
  const s3Scope = $derived.by((): 'account' | 'place' | null => {
    const request = deps.getRequest()
    if (request.mode !== 'edit' || request.server.protocol !== 's3') return null
    return request.placeVolumeId === undefined ? 'account' : 'place'
  })
  /**
   * The saved entry an edit reads and writes, by id: the place it was raised on
   * where a server keeps several (an S3 account's buckets, each saved on its own),
   * else the server's own id, which for a one-place server IS its place's.
   */
  const editedId = $derived.by(() => {
    const request = deps.getRequest()
    return request.mode === 'edit' ? (request.placeVolumeId ?? request.server.id) : null
  })
  /**
   * The saved entry an edit reads the Keychain and the store row through. An S3
   * account has no entry of its own (its id is its root's, saved or not), so it
   * reads through one of its places: they share the account's secret, and each
   * carries the account's provider, key, and name.
   */
  const storeId = $derived.by(() => {
    const request = deps.getRequest()
    if (request.mode !== 'edit') return null
    if (s3Scope === 'account') return request.server.places[0]?.volumeId ?? request.server.id
    return editedId
  })

  /**
   * Edit mode reads the per-protocol store row, because `SavedServer` carries
   * no key file, remote folder, start folder, or ssh-agent switch.
   *
   * ❗ The store row's name is the RAW one, empty for a server nobody named, so
   * the name field opens holding exactly what the user typed.
   *
   * ❗ Matched on the ADDRESS the listing published rather than on an id: the
   * volume id is minted in Rust from `(host, port, username)` and there is no
   * frontend twin of that hash, so re-deriving one here would be a second
   * spelling of an identity that must have exactly one.
   */
  async function seed(server: SavedServer) {
    if (server.protocol === 'smb') {
      // An SMB host keeps no secret here and has no store row beyond what the
      // listing already carries, so there is nothing more to ask.
      deps.setForm(formFromSmbHost(server))
      return
    }
    // An S3 account's buckets are each saved on their own, so a PLACE is what's read.
    const id = storeId ?? server.id
    deps.setForm((await savedEditForm(server, id)) ?? deps.getForm())
    const remembered = await hasServerSecret(id)
    deps.getForm().remember = remembered
    rememberWhenOpened = remembered
    secretStoredWhenOpened = remembered
    // The warning is about "Reconnect automatically", a per-place switch an account edit doesn't show.
    storedSecretWarning = s3Scope === 'account' ? null : await unattendedReconnectWarning(id, server.protocol)
  }

  /**
   * Edit mode: write the target, then the Remember flip, then whatever was
   * typed into the password field. Each deliberately, and each once.
   *
   * ❗ A refusal writes NOTHING, the password included: the backend saved none
   * of the edit, and a secret filed beside an edit that didn't land is half a
   * change. The sheet stays open with the sentence under the field it is about.
   *
   * ❗ The typed password lands LAST, so it wins over a box the same visit
   * turned off. A password field with text in it and Save pressed stores that
   * password; anything else is a field that doesn't do what it shows.
   */
  async function save() {
    const request = deps.getRequest()
    if (request.mode !== 'edit') return
    const server = request.server
    if (server.protocol === 'smb') {
      await saveSmbHost(server.id)
      return
    }
    const target = serverTargetFrom(deps.getForm())
    if (!target) {
      rounds.showRefusal('invalid_url')
      return
    }
    rounds.setBusy(true)
    rounds.clearRefusal()
    rounds.setRefusalDetails({ takenBy: null })
    const answer = s3Scope === 'account' ? await saveS3Account(accountSavedAs ?? server.id) : await saveTarget(target)
    if (answer.kind === 'refused') {
      rounds.setBusy(false)
      rounds.setRefusalDetails({ takenBy: answer.takenBy ?? null })
      await rounds.refuse(answer.refusal)
      return
    }
    try {
      // ❗ A save that moved the address left the place under a NEW id, which is what
      // the flip below and any Save again must name: the old one names nothing now. An S3
      // account's target carries the bucket of the place it was read through, so its id is that
      // place's, and the account's own is its root's.
      savedAs = (await savedServerId(target)) ?? savedAs
      if (s3Scope === 'account' && target.protocol === 's3') {
        accountSavedAs = (await savedServerId({ ...target, bucket: null })) ?? accountSavedAs
      }
      await writeRememberFlip(savedAs ?? storeId ?? server.id)
      await writeTypedSecret(target)
      deps.close({ kind: 'saved' })
    } catch (e) {
      // ❗ The edit already landed and no server was contacted, so the
      // sentence says the password is the one thing that didn't: a Keychain
      // refusal (Deny, a locked keychain, no secret service). Save again
      // re-saves the same edit and retries the write.
      log.warn('The edited server saved, but writing its password broke down: {error}', { error: e })
      rounds.setBusy(false)
      await rounds.refuse('saved_secret_not_updated')
    } finally {
      rounds.setBusy(false)
    }
  }

  /** Edit mode's store write for a server with a place: the target, as the backend answered it. */
  async function saveTarget(target: ServerTarget): Promise<SaveOutcome> {
    try {
      return readSavedServerOutcome(await updateSavedServer(target, savedAs ?? editedId))
    } catch (e) {
      // Nothing confirmed the edit, which is exactly what this refusal says.
      log.warn('Saving the edited server broke down: {error}', { error: e })
      return { kind: 'refused', refusal: 'save_unconfirmed' }
    }
  }

  /**
   * Edit mode on an S3 account: its name, and on "Other S3-compatible" its endpoint,
   * by the row's id. ❗ Never through `updateSavedServer`: a target with no bucket
   * would save the account ROOT as a new place. A new endpoint MOVES the account and
   * every bucket under its key (`src-tauri/src/server_move.rs`); a preset sends none,
   * since its fields are locked. An account whose places all went away meanwhile (a
   * Forget in another pane) reads as the save nobody could confirm. The secret is
   * written after, like any edit's.
   */
  async function saveS3Account(id: string): Promise<SaveOutcome> {
    const form = deps.getForm()
    const endpoint = form.s3.provider === 'other' ? s3ProviderFrom(form.s3) : null
    try {
      return readSavedServerOutcome(await updateSavedS3Account(id, form.displayName.trim(), endpoint))
    } catch (e) {
      log.warn('Saving the edited S3 account broke down: {error}', { error: e })
      return { kind: 'refused', refusal: 'save_unconfirmed' }
    }
  }

  /**
   * Edit mode on an SMB host: its name, the account it's used with, and its address,
   * which MOVES the host when it names another server (`src-tauri/src/server_move_smb.rs`;
   * the backend decides). No password is written here: SMB keeps it per share mount. A
   * host that went away meanwhile (a Forget in another pane) reads as the save nobody
   * could confirm.
   */
  async function saveSmbHost(id: string) {
    rounds.setBusy(true)
    rounds.clearRefusal()
    rounds.setRefusalDetails({ takenBy: null, share: null })
    let answer: SaveOutcome = { kind: 'refused', refusal: 'save_unconfirmed' }
    try {
      const form = deps.getForm()
      const address = smbAddressFrom(form.address)
      answer = readSavedServerOutcome(
        await updateSavedSmbHost(id, form.displayName.trim(), typedAccount(form.username), address),
      )
    } catch (e) {
      log.warn('Saving the edited SMB host broke down: {error}', { error: e })
    }
    rounds.setBusy(false)
    await settleSmbSave(answer)
  }

  /**
   * "Eject and save", the button on the `share_mounted` refusal: the backend takes down every share
   * of the host still mounted from the old address (a normal unmount, and a force one only when that
   * didn't answer, which is what a dead share does), then saves. ❗ The person asked for it, so Cmdr
   * still never ejects on its own. A share something still has files open on is never forced: that
   * eject comes back refused, worded by the eject copy, and nothing is saved.
   */
  async function ejectAndSave() {
    const request = deps.getRequest()
    if (request.mode !== 'edit' || ejectAttempt) return
    const attemptId = newServerAttemptId()
    ejectAttempt = attemptId
    rounds.setBusy(true)
    let answer: SaveOutcome | { kind: 'cancelled' } = { kind: 'refused', refusal: 'save_unconfirmed' }
    try {
      const form = deps.getForm()
      const address = smbAddressFrom(form.address)
      answer = readEjectAndSaveOutcome(
        await ejectAndUpdateSavedSmbHost(
          request.server.id,
          form.displayName.trim(),
          typedAccount(form.username),
          address,
          attemptId,
        ),
      )
    } catch (e) {
      log.warn('Ejecting and saving the edited SMB host broke down: {error}', { error: e })
    }
    ejectAttempt = null
    rounds.setBusy(false)
    // The sheet already closed on the Cancel that called it off.
    if (answer.kind === 'cancelled') return
    await settleSmbSave(answer)
  }

  /** An SMB host save's answer: close on a save, else the refusal under the field it's about. */
  async function settleSmbSave(answer: SaveOutcome) {
    if (answer.kind === 'saved') {
      deps.close({ kind: 'saved' })
      return
    }
    rounds.setRefusalDetails({
      takenBy: answer.takenBy ?? null,
      share: answer.share ?? null,
      ejectReason: answer.ejectError ? renderEjectError(answer.ejectError) : null,
    })
    if (answer.ejectError) {
      log.warn("Eject and save: {share} wasn't ejected: {reason} ({detail})", {
        share: answer.share ?? '',
        reason: answer.ejectError.type,
        detail: ejectTechnicalDetail(answer.ejectError) ?? '',
      })
    }
    await rounds.refuse(answer.refusal)
  }

  /**
   * ❗ Turning Remember OFF forgets the secret NOW. Turning it on can't seed one
   * by itself, so it rides either the typed password below or the next
   * successful sign-in's offer. ❌ Neither ever happens as a side effect of a
   * dial: a Keychain entry that exists because a connect happened to succeed is
   * not the user's choice.
   */
  async function writeRememberFlip(id: string) {
    const { remember } = deps.getForm()
    if (remember === rememberWhenOpened) return
    if (!remember) await forgetServerSecret(id)
    rememberWhenOpened = deps.getForm().remember
  }

  /**
   * The password field's own write.
   *
   * ❗ An EMPTY field means "I didn't come here to change the password", ❌
   * never "store an empty one": the field opens empty every time, because a
   * stored secret is never read back out of the Keychain to prefill it.
   *
   * ❗ Keyed on the TARGET's tuple, which is the one Rust mints the volume id
   * from. After a save that moved the address that's the NEW address, where the
   * backend already moved the stored password, so the entry this writes is the
   * one the next dial reads.
   */
  async function writeTypedSecret(target: ServerTarget) {
    const { secret } = deps.getForm()
    if (secret === '') return
    await saveTargetSecret(target, secret)
    // The store holds one now, which is exactly what the box means.
    deps.getForm().remember = true
    rememberWhenOpened = true
  }

  return {
    get s3Scope() {
      return s3Scope
    },
    get storedSecretWarning() {
      return storedSecretWarning
    },
    get secretStoredWhenOpened() {
      return secretStoredWhenOpened
    },
    /** Whether "Eject and save" runs right now. */
    get ejecting() {
      return ejectAttempt !== null
    },
    seed,
    save,
    ejectAndSave,
    /** Stops a running "Eject and save" before its next eject and before its save. */
    callOffEject() {
      if (ejectAttempt) void cancelServerConnect(ejectAttempt)
    },
  }
}
