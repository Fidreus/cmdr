/**
 * The Presets menu's rows (F2), built from data so the house `Menu` draws and drives them: the
 * saved presets numbered 1–9 by place, each with a Rename / Update / Move up / Move down / Delete
 * submenu, then the host's extra rows (Multi-rename's Reset all fields), then Save as preset….
 * Pure: the control hands in the presets, what's loaded, whether a preset already holds the
 * current settings, and the words; it gets back sections whose rows carry a typed action.
 */

import type { MenuItem, MenuSection } from '#lib/ui/menu-types.js'

/** What every preset carries, whatever else a host keeps in it. */
export interface PresetLike {
  id: string
  name: string
}

/** Up or down the list, the same pair both backends take. */
export type PresetDirection = 'up' | 'down'

/** What picking a row does. `extra` runs the host's row with that id. */
export type PresetAction =
  | { kind: 'load'; id: string }
  | { kind: 'extra'; id: string }
  | { kind: 'saveAs' }
  | { kind: 'rename'; id: string }
  | { kind: 'update'; id: string }
  | { kind: 'move'; id: string; direction: PresetDirection }
  | { kind: 'delete'; id: string }

export interface PresetMenuInput<P extends PresetLike> {
  /** Top to bottom: a preset's number is its place. */
  saved: readonly P[]
  /** The id of the preset the settings came from. */
  loadedId: string | null
  /** Whether a preset already holds the current settings, so Update is offered only where it would change something. */
  matches: (preset: P) => boolean
  /** The host's own rows, above Save as preset…, already worded. */
  extras: readonly { id: string; label: string }[]
  labels: {
    saved: string
    saveAs: string
    rename: string
    update: string
    moveUp: string
    moveDown: string
    delete: string
  }
}

/** Presets past this many have no digit: the keys stop at 9. */
const NUMBERED = 9

function presetSubmenu<P extends PresetLike>(
  preset: P,
  place: number,
  input: PresetMenuInput<P>,
): MenuItem<PresetAction>[] {
  const { id } = preset
  const { labels } = input
  const rows: [string, string, PresetAction, boolean][] = [
    ['rename', labels.rename, { kind: 'rename', id }, false],
    ['update', labels.update, { kind: 'update', id }, input.matches(preset)],
    ['moveUp', labels.moveUp, { kind: 'move', id, direction: 'up' }, place === 0],
    ['moveDown', labels.moveDown, { kind: 'move', id, direction: 'down' }, place === input.saved.length - 1],
    ['delete', labels.delete, { kind: 'delete', id }, false],
  ]
  return rows.map(([suffix, label, data, disabled]) => ({ value: `saved:${id}:${suffix}`, label, data, disabled }))
}

export function presetMenuSections<P extends PresetLike>(input: PresetMenuInput<P>): MenuSection<PresetAction>[] {
  const { saved, loadedId, extras, labels } = input
  const sections: MenuSection<PresetAction>[] = []
  if (saved.length > 0) {
    sections.push({
      id: 'saved',
      heading: labels.saved,
      items: saved.map((preset, place) => ({
        value: `saved:${preset.id}`,
        label: preset.name,
        accelerator: place < NUMBERED ? String(place + 1) : undefined,
        check: preset.id === loadedId ? { kind: 'current' } : undefined,
        data: { kind: 'load', id: preset.id },
        submenu: presetSubmenu(preset, place, input),
      })),
    })
  }
  sections.push({
    id: 'actions',
    items: [
      ...extras.map(({ id, label }): MenuItem<PresetAction> => ({ value: id, label, data: { kind: 'extra', id } })),
      { value: 'saveAs', label: labels.saveAs, data: { kind: 'saveAs' } },
    ],
  })
  return sections
}

/** What the name popover is for: saving the settings as a preset, or renaming preset `id`. */
export type PresetNameMode = { kind: 'save' } | { kind: 'rename'; id: string }

/**
 * The OTHER saved preset that naming one `name` would replace, which the popover asks
 * about first. A rename to its own name (in any case) replaces nothing.
 */
export function presetNameClash<P extends PresetLike>(
  mode: PresetNameMode,
  name: string,
  presetNamed: (name: string) => P | undefined,
): P | undefined {
  const taken = presetNamed(name)
  return mode.kind === 'rename' && taken?.id === mode.id ? undefined : taken
}
