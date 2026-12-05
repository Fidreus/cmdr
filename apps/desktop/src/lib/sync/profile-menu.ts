/**
 * The Profiles menu's rows (F2 in Synchronize folders), as data for the house `Menu`: the saved
 * profiles numbered 1–9 by place, each with a submenu, then "Save as profile…". Pure; the same
 * shape as the Multi-rename sheet's presets (`#lib/multi-rename/preset-menu.ts`).
 */

import type { MenuItem, MenuSection } from '#lib/ui/menu-types.js'
import type { ProfileMove, SyncProfile } from '#lib/tauri-commands/sync.js'

/** What picking a row does. */
export type ProfileAction =
  | { kind: 'load'; id: string }
  | { kind: 'saveAs' }
  | { kind: 'rename'; id: string }
  | { kind: 'update'; id: string }
  | { kind: 'move'; id: string; direction: ProfileMove }
  | { kind: 'delete'; id: string }

export interface ProfileMenuWords {
  saved: string
  saveAs: string
  rename: string
  update: string
  moveUp: string
  moveDown: string
  delete: string
}

/** The digits stop at 9. */
const NUMBERED = 9

function profileSubmenu(id: string, place: number, last: number, words: ProfileMenuWords): MenuItem<ProfileAction>[] {
  const rows: [string, string, ProfileAction, boolean][] = [
    ['rename', words.rename, { kind: 'rename', id }, false],
    ['update', words.update, { kind: 'update', id }, false],
    ['moveUp', words.moveUp, { kind: 'move', id, direction: 'up' }, place === 0],
    ['moveDown', words.moveDown, { kind: 'move', id, direction: 'down' }, place === last],
    ['delete', words.delete, { kind: 'delete', id }, false],
  ]
  return rows.map(([suffix, label, data, disabled]) => ({ value: `profile:${id}:${suffix}`, label, data, disabled }))
}

export function profileMenuSections(
  profiles: readonly SyncProfile[],
  loadedId: string | null,
  words: ProfileMenuWords,
): MenuSection<ProfileAction>[] {
  const sections: MenuSection<ProfileAction>[] = []
  if (profiles.length > 0) {
    sections.push({
      id: 'saved',
      heading: words.saved,
      items: profiles.map((profile, place) => ({
        value: `profile:${profile.id}`,
        label: profile.name,
        accelerator: place < NUMBERED ? String(place + 1) : undefined,
        check: profile.id === loadedId ? { kind: 'current' } : undefined,
        data: { kind: 'load', id: profile.id },
        submenu: profileSubmenu(profile.id, place, profiles.length - 1, words),
      })),
    })
  }
  sections.push({ id: 'actions', items: [{ value: 'saveAs', label: words.saveAs, data: { kind: 'saveAs' } }] })
  return sections
}
