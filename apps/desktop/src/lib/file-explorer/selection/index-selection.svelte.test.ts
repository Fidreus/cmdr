import { describe, expect, it } from 'vitest'
import { flushSync } from 'svelte'
import { dependOn } from '#lib/utils/reactivity.js'
import { IndexSelection } from './index-selection.svelte'

describe('IndexSelection', () => {
  it('holds explicit indices', () => {
    const s = new IndexSelection()
    s.mutate((d) => {
      d.add(3)
      d.add(1)
    })
    expect(s.has(1)).toBe(true)
    expect(s.has(2)).toBe(false)
    expect(s.size).toBe(2)
    expect(s.sorted()).toEqual([1, 3])
  })

  it('bumps the version once per gesture, however many rows it touches', () => {
    const s = new IndexSelection()
    const before = s.version
    s.mutate((d) => {
      for (let i = 0; i < 1000; i++) d.add(i)
    })
    expect(s.version).toBe(before + 1)
  })

  it('leaves the version alone when a gesture changes nothing', () => {
    const s = new IndexSelection()
    s.mutate((d) => {
      d.add(1)
    })
    const before = s.version
    s.mutate((d) => {
      d.add(1)
      d.delete(5)
    })
    expect(s.version).toBe(before)
  })

  describe('all-except shape', () => {
    it('selects a range in O(1), leaving out skipped rows', () => {
      const s = new IndexSelection()
      s.mutate((d) => {
        d.selectRange(1, 10_000_000, new Set([5, 20_000_000]))
      })
      expect(s.size).toBe(10_000_000 - 1 - 1)
      expect(s.has(0)).toBe(false)
      expect(s.has(1)).toBe(true)
      expect(s.has(5)).toBe(false)
      expect(s.has(9_999_999)).toBe(true)
      expect(s.has(10_000_000)).toBe(false)
      expect(s.isWholeRange).toBe(true)
    })

    it('tracks deselections inside the range', () => {
      const s = new IndexSelection()
      s.mutate((d) => {
        d.selectRange(0, 5)
      })
      s.mutate((d) => {
        d.delete(2)
      })
      expect(s.sorted()).toEqual([0, 1, 3, 4])
      expect(s.size).toBe(4)
      expect(s.isWholeRange).toBe(false)
      s.mutate((d) => {
        d.add(2)
      })
      expect(s.sorted()).toEqual([0, 1, 2, 3, 4])
      expect(s.isWholeRange).toBe(true)
    })

    it('turns explicit when an index outside the range is added', () => {
      const s = new IndexSelection()
      s.mutate((d) => {
        d.selectRange(0, 3, new Set([1]))
      })
      s.mutate((d) => {
        d.add(1)
        d.add(7)
      })
      expect(s.sorted()).toEqual([0, 1, 2, 7])
      expect(s.isWholeRange).toBe(false)
    })

    it('iterates ascending', () => {
      const s = new IndexSelection()
      s.mutate((d) => {
        d.selectRange(2, 6)
      })
      expect([...s]).toEqual([2, 3, 4, 5])
    })

    it('an empty range selects nothing', () => {
      const s = new IndexSelection()
      s.mutate((d) => {
        d.selectRange(1, 1)
      })
      expect(s.size).toBe(0)
      expect(s.isWholeRange).toBe(false)
    })

    it('keeps its own copy of the skip set', () => {
      const s = new IndexSelection()
      const skip = new Set([1])
      s.mutate((d) => {
        d.selectRange(0, 3, skip)
      })
      skip.add(2)
      expect(s.has(2)).toBe(true)
    })
  })

  it('reruns a derived reading `has` once per gesture', () => {
    const s = new IndexSelection()
    let runs = 0
    const dispose = $effect.root(() => {
      const isSelected = $derived.by(() => {
        runs++
        return s.has(5)
      })
      $effect(() => {
        dependOn(isSelected)
      })
    })
    flushSync()
    const before = runs
    s.mutate((d) => {
      d.selectRange(0, 200_000)
    })
    flushSync()
    expect(runs).toBe(before + 1)
    dispose()
  })
})

describe('replace', () => {
  it('swaps in exactly the given indices, leaving the all-except shape', () => {
    const s = new IndexSelection()
    s.mutate((d) => {
      d.selectRange(0, 10)
    })
    const before = s.version
    s.mutate((d) => {
      d.replace([4, 2])
    })
    expect(s.sorted()).toEqual([2, 4])
    expect(s.isWholeRange).toBe(false)
    expect(s.version).toBe(before + 1)
  })
})

describe('toMirror', () => {
  it('ships ⌘A over 200k rows as a range, not 200k indices', () => {
    const s = new IndexSelection()
    s.mutate((d) => {
      d.selectRange(0, 200_001, new Set([0]))
    })
    expect(s.toMirror()).toEqual({ kind: 'range', start: 0, end: 200_001, except: [0] })
  })

  it('folds deselected rows into the range, sorted', () => {
    const s = new IndexSelection()
    s.mutate((d) => {
      d.selectRange(1, 100)
      d.delete(50)
      d.delete(7)
    })
    expect(s.toMirror()).toEqual({ kind: 'range', start: 1, end: 100, except: [7, 50] })
  })

  it('switches to the rows once they are the shorter list', () => {
    const s = new IndexSelection()
    s.mutate((d) => {
      d.selectRange(0, 10)
      for (let i = 0; i < 10; i++) if (i !== 3 && i !== 8) d.delete(i)
    })
    expect(s.toMirror()).toEqual({ kind: 'rows', indices: [3, 8] })
  })

  it('ships an explicit selection as its rows, and nothing as no rows', () => {
    const s = new IndexSelection()
    expect(s.toMirror()).toEqual({ kind: 'rows', indices: [] })
    s.mutate((d) => {
      d.add(9)
      d.add(2)
    })
    expect(s.toMirror()).toEqual({ kind: 'rows', indices: [2, 9] })
  })
})
