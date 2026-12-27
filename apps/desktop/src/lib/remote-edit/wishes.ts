/** Remembering what the person asked for, until a later list shows it done (`edit-news.ts`). */
import { savedAtOf, type EditWish } from './edit-news'
import { editById, editMemory } from './remote-edit-state.svelte'

/** ❗ Call it BEFORE the command: the list that shows the end can beat the command's answer. */
export function wishFor(sessionId: string, wish: EditWish): void {
  const edit = editById(sessionId)
  editMemory.wishes.set(sessionId, { wish, moved: false, savedAt: edit === undefined ? null : savedAtOf(edit) })
}

/** The command said no, so there's no end to wait for. */
export function dropWish(sessionId: string): void {
  editMemory.wishes.delete(sessionId)
}
