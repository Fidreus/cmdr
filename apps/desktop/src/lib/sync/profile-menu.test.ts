import { describe, expect, it } from 'vitest'
import type { SyncProfile } from '#lib/tauri-commands/sync.js'
import { profileMenuSections, type ProfileMenuWords } from './profile-menu'

const words: ProfileMenuWords = {
  saved: 'Saved',
  saveAs: 'Save as profile…',
  rename: 'Rename…',
  update: 'Update',
  moveUp: 'Move up',
  moveDown: 'Move down',
  delete: 'Delete',
}

const profile = (id: string): SyncProfile => ({ id, name: `Profile ${id}`, mode: 'mirrorRight' })

describe('profileMenuSections', () => {
  it('offers only Save as with no profiles', () => {
    const sections = profileMenuSections([], null, words)
    expect(sections).toHaveLength(1)
    expect(sections[0].items.map((item) => item.data)).toEqual([{ kind: 'saveAs' }])
  })

  it('numbers profiles by place, marks the loaded one, and greys the moves at the ends', () => {
    const [saved] = profileMenuSections([profile('a'), profile('b')], 'b', words)
    expect(saved.items.map((item) => item.accelerator)).toEqual(['1', '2'])
    expect(saved.items[1].check).toEqual({ kind: 'current' })
    const first = saved.items[0].submenu ?? []
    expect(first.find((row) => row.label === 'Move up')?.disabled).toBe(true)
    expect(first.find((row) => row.label === 'Move down')?.disabled).toBe(false)
    expect(first.find((row) => row.label === 'Delete')?.data).toEqual({ kind: 'delete', id: 'a' })
  })

  it('stops numbering past nine', () => {
    const many = Array.from({ length: 11 }, (_, i) => profile(String(i)))
    const [saved] = profileMenuSections(many, null, words)
    expect(saved.items[9].accelerator).toBeUndefined()
  })
})
