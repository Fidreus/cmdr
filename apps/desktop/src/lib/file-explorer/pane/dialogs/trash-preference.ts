/**
 * The "Use the trash" setting (`fileOperations.useTrash`): with it off, Delete never
 * moves anything to the trash, so every delete confirmation opens as a permanent one.
 *
 * Applied once, in `dialog-state.svelte.ts`'s `showDeleteConfirmation`, the one door every
 * delete entry point (F8, the F-key bar, the palette, the menus, the About card, the MCP
 * `delete` tool) opens its confirmation through, and BEFORE the "Skip confirmation" check:
 * a permanent delete always asks, so turning the trash off can never make one start unasked.
 *
 * `trashTurnedOff` is set only where the volume HAS a trash: elsewhere the dialog's own
 * no-trash or archive banner already says why the delete is permanent. Online-only cloud
 * content counts as having one (the opener drops `supportsTrash` for the download a trash
 * would cost): its banner offers "make these available offline first", which gets nobody a
 * trash while Settings has it off. The scan has nothing left to settle either.
 */

import type { DeleteDialogPropsData } from './dialog-props'

/** The props the delete confirmation opens with, given whether Delete may use the trash. */
export function applyTrashPreference(props: DeleteDialogPropsData, usesTrash: boolean): DeleteDialogPropsData {
  if (usesTrash) return props
  if (!props.supportsTrash && props.cloudOnlineOnly == null) return { ...props, isPermanent: true }
  return {
    ...props,
    isPermanent: true,
    trashTurnedOff: true,
    ...(props.cloudFolderMayHoldOnlineOnly ? { cloudFolderMayHoldOnlineOnly: false } : {}),
  }
}
