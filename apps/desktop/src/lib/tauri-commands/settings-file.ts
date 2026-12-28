// "Export settings" and "Import settings". The backend owns the file's content, the lists of what goes
// in, and the import itself: `apps/desktop/src-tauri/src/settings_file/CLAUDE.md`.

import { commands, type SettingsFileError } from '#lib/ipc/bindings.js'
import { TypedFailure } from '#lib/ipc/typed-failure.js'
import { unwrapIpc } from './ipc-types'

export type {
  CheckedFileValue,
  FileSetting,
  FileShortcut,
  FileValueVerdict,
  SetYourself,
  SettingsExportReport,
  SettingsFileError,
  SettingsFileToCheck,
  SettingsImportSummary,
  SettingsSkippedItem,
  SettingsSkipReason,
} from '#lib/ipc/bindings.js'

/** An export or import that didn't happen, still carrying the backend's typed reason. */
export class SettingsFileFailure extends TypedFailure<SettingsFileError> {
  constructor(failure: SettingsFileError) {
    super(failure, `settings file refused: ${failure.type}`)
    this.name = 'SettingsFileFailure'
  }
}

/** The typed reason behind a caught value, or `null` when it isn't one. */
export function asSettingsFileError(error: unknown): SettingsFileError | null {
  return error instanceof SettingsFileFailure ? error.failure : null
}

function throwSettingsFileError(error: SettingsFileError): never {
  throw new SettingsFileFailure(error)
}

/** Saves everything the person set up to `path`, without passwords and keys. */
export const exportSettingsFile = unwrapIpc(() => commands.exportSettingsFile, throwSettingsFileError)

/** Reads the file at `path`, and answers the values this window's registries judge. Changes nothing. */
export const readSettingsFile = unwrapIpc(() => commands.readSettingsFile, throwSettingsFileError)

/** Settles what the import does, given the verdicts, and answers it to show. Changes nothing. */
export const reviewSettingsImport = unwrapIpc(() => commands.reviewSettingsImport, throwSettingsFileError)

/** Does what the summary said, all of it or nothing, and answers the backup's folder. */
export const applySettingsImport = unwrapIpc(() => commands.applySettingsImport, throwSettingsFileError)
