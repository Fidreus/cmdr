/**
 * The demo's favorites and picker letters, in memory: the volume list's favorite rows (`volumes.ts`
 * lists them), the letters published beside them, and the six commands that edit them, with the
 * desktop store's rules (`src-tauri/src/favorites/store.rs` and `letters.rs`: a re-add of the
 * same folder moves it to the end, a letter has one owner across favorites and every other row,
 * a reorder never drops an entry). Gone on reload, like the rest of the demo.
 * Every edit tells the windows the list changed, as the desktop's `emit_volumes_changed` does.
 */
import { refuse, type AnswerTable, type CommandName, type Payload } from './answer-types.js'
import { DEMO_HOME, DEMO_VOLUME_ID } from './demo-tree.js'

/** One favorite row's own facts; `volumes.ts` dresses it as a `LocationInfo`. */
export interface DemoFavorite {
  id: string
  name: string
  path: string
  shortcut: string | null
}

const seeded = (): DemoFavorite[] => [
  { id: 'fav-home', name: 'you', path: DEMO_HOME, shortcut: 'h' },
  { id: 'fav-desktop', name: 'Desktop', path: `${DEMO_HOME}/Desktop`, shortcut: 'd' },
  { id: 'fav-documents', name: 'Documents', path: `${DEMO_HOME}/Documents`, shortcut: 'o' },
  { id: 'fav-downloads', name: 'Downloads', path: `${DEMO_HOME}/Downloads`, shortcut: 'w' },
]

/** The demo disk's default letter, as `C` is the boot disk's on the desktop. */
const seededVolumeLetters = (): Map<string, string> => new Map([[DEMO_VOLUME_ID, 'C']])

let favorites = seeded()
let volumeLetters = seededVolumeLetters()
let nextId = 1

/** The favorites in order. */
export function demoFavorites(): readonly DemoFavorite[] {
  return favorites
}

/** Back to the seeded four and their letters (tests). */
export function resetDemoFavorites(): void {
  favorites = seeded()
  volumeLetters = seededVolumeLetters()
}

/** Every picker row's letter by row id, as the desktop's listing publishes them. */
export function demoRowShortcuts(): Record<string, string> {
  const letters: Record<string, string> = {}
  for (const favorite of favorites) if (favorite.shortcut) letters[favorite.id] = favorite.shortcut.toUpperCase()
  for (const [volumeId, letter] of volumeLetters) letters[volumeId] = letter
  return letters
}

/** `at` is a pane's own path (the app favorites the folder a pane shows or its cursor names): absolute, no `~`. */
function add(at: string, name: string | null): void {
  const index = favorites.findIndex((favorite) => favorite.path === at)
  if (index >= 0) {
    const [existing] = favorites.splice(index, 1)
    favorites.push(name === null ? existing : { ...existing, name })
    return
  }
  const fallback = at === '/' ? '/' : at.slice(at.lastIndexOf('/') + 1)
  favorites.push({ id: `fav-added-${String(nextId++)}`, name: name ?? fallback, path: at, shortcut: null })
}

/** Takes `letter` off whichever row holds it: one owner per letter. */
function release(letter: string): void {
  favorites = favorites.map((favorite) =>
    favorite.shortcut?.toUpperCase() === letter ? { ...favorite, shortcut: null } : favorite,
  )
  for (const [volumeId, held] of volumeLetters) if (held === letter) volumeLetters.delete(volumeId)
}

function setShortcut(id: string, letter: string | null): void {
  if (letter !== null && !/^[A-Za-z]$/.test(letter)) refuse('setFavoriteShortcut', { type: 'invalidLetter' })
  const shortcut = letter?.toUpperCase() ?? null
  if (!favorites.some((favorite) => favorite.id === id)) return
  if (shortcut !== null) release(shortcut)
  favorites = favorites.map((favorite) => (favorite.id === id ? { ...favorite, shortcut } : favorite))
}

function setVolumeShortcut(volumeId: string, letter: string | null): void {
  if (letter !== null && !/^[A-Za-z]$/.test(letter)) refuse('setVolumeShortcut', { type: 'invalidLetter' })
  if (volumeId === '' || volumeId.startsWith('fav-')) refuse('setVolumeShortcut', { type: 'notAVolumeRow' })
  const shortcut = letter?.toUpperCase() ?? null
  if (shortcut === null) {
    volumeLetters.delete(volumeId)
    return
  }
  release(shortcut)
  volumeLetters.set(volumeId, shortcut)
}

function reorder(orderedIds: string[]): void {
  const byId = new Map(favorites.map((favorite) => [favorite.id, favorite]))
  const ordered = orderedIds.flatMap((id) => byId.get(id) ?? [])
  favorites = [...new Set([...ordered, ...favorites])]
}

/** The favorites commands, each calling `changed` after its edit. */
export function favoriteAnswers(changed: () => void): AnswerTable {
  const editing =
    (edit: (payload: Payload) => void) =>
    (payload: Payload): null => {
      edit(payload)
      changed()
      return null
    }
  return {
    addFavorite: editing((p) => {
      add(String(p.path), (p.name as string | null) ?? null)
    }),
    removeFavorite: editing((p) => {
      favorites = favorites.filter((favorite) => favorite.id !== p.id)
    }),
    renameFavorite: editing((p) => {
      favorites = favorites.map((favorite) => (favorite.id === p.id ? { ...favorite, name: String(p.name) } : favorite))
    }),
    setFavoriteShortcut: editing((p) => {
      setShortcut(String(p.id), (p.shortcut as string | null) ?? null)
    }),
    setVolumeShortcut: editing((p) => {
      setVolumeShortcut(String(p.volumeId), (p.shortcut as string | null) ?? null)
    }),
    reorderFavorites: editing((p) => {
      reorder(p.orderedIds as string[])
    }),
  }
}

/** The commands `favoriteAnswers` answers, for the demo's coverage. */
export const FAVORITE_COMMANDS = [
  'addFavorite',
  'removeFavorite',
  'renameFavorite',
  'setFavoriteShortcut',
  'setVolumeShortcut',
  'reorderFavorites',
] as const satisfies readonly CommandName[]
