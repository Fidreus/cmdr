/**
 * The pane's selected row indices: a plain `Set` plus ONE `$state` version, bumped at most
 * once per gesture (`mutate`), so ⌘A over 200k rows is one reactive write instead of one per
 * row. Every read (`has`, `size`, iteration) depends on that version.
 *
 * Two shapes, invisible to readers:
 * - **Some**: an explicit set of indices.
 * - **All except**: every index in `[start, end)`, minus `skip` (rows a gesture never selects,
 *   like an overlay's) and minus `excluded` (rows deselected since). `selectAll` is O(1) at any
 *   size this way. A change that names an index outside the range turns it back into Some.
 *
 * Why not `SvelteSet`: each `add` writes two signals, and each write re-walks every derived
 * reading the set (each visible row's `has`), which made ⌘A at 200k rows take ~4 s.
 * Contract and numbers: `DETAILS.md` § Selection store.
 */

import { dependOn } from '#lib/utils/reactivity.js'
import type { PaneSelection } from '#lib/ipc/bindings.js'

/** The read side views and helpers take. A plain `Set<number>` satisfies it. */
export interface SelectionReader extends Iterable<number> {
  readonly size: number
  has(index: number): boolean
}

/** What a `mutate` callback writes through. Its reads are untracked, so a gesture run inside an effect subscribes to nothing. */
export interface SelectionDraft extends SelectionReader {
  add(index: number): void
  delete(index: number): void
  clear(): void
  /** Every index in `[start, end)` except `skip`, replacing what was there. O(1). */
  selectRange(start: number, end: number, skip?: ReadonlySet<number>): void
  /** Exactly `indices`, replacing what was there: one `Set` build, no per-index bookkeeping. */
  replace(indices: Iterable<number>): void
}

interface AllExcept {
  start: number
  end: number
  skip: ReadonlySet<number> | undefined
  /** How many of `skip` fall inside `[start, end)`. */
  skipped: number
  /** Range members deselected since; never holds a skipped or out-of-range index. */
  excluded: Set<number>
}

export class IndexSelection implements SelectionReader {
  #version = $state(0)
  /** Plain mirror of `#version`, so a bump never READS the signal (no self-subscription in an effect). */
  #writes = 0
  #dirty = false
  // eslint-disable-next-line svelte/prefer-svelte-reactivity -- the point of this class: plain storage, one version signal
  #some = new Set<number>()
  #all: AllExcept | null = null
  /** `sorted()`'s last answer, dropped on every write: an F5 reads it several times per press. */
  #sortedCache: number[] | null = null

  readonly #draft: SelectionDraft

  constructor() {
    const sizeOf = () => this.#size()
    this.#draft = {
      has: (index) => this.#has(index),
      get size() {
        return sizeOf()
      },
      [Symbol.iterator]: () => this.#values(),
      add: (index) => {
        this.#add(index)
      },
      delete: (index) => {
        this.#delete(index)
      },
      clear: () => {
        this.#clear()
      },
      selectRange: (start, end, skip) => {
        this.#selectRange(start, end, skip)
      },
      replace: (indices) => {
        this.#all = null
        // eslint-disable-next-line svelte/prefer-svelte-reactivity -- plain storage, read under the version signal
        this.#some = new Set(indices)
        this.#dirty = true
      },
    }
  }

  /** How many reactive writes this selection has made. Tests pin "one per gesture" with it. */
  get version(): number {
    return this.#version
  }

  get size(): number {
    dependOn(this.#version)
    return this.#size()
  }

  has(index: number): boolean {
    dependOn(this.#version)
    return this.#has(index)
  }

  /** True while the selection is "every row in a range, minus `skip`", with nothing deselected since. */
  get isWholeRange(): boolean {
    dependOn(this.#version)
    return this.#all !== null && this.#all.excluded.size === 0
  }

  /** In ascending order in the All-except shape, insertion order otherwise. */
  [Symbol.iterator](): Iterator<number> {
    dependOn(this.#version)
    return this.#values()
  }

  /** The selected indices in ascending order, as a fresh array (the caller may change it). */
  sorted(): number[] {
    dependOn(this.#version)
    this.#sortedCache ??= this.#all !== null ? Array.from(this.#values()) : Array.from(this.#some).sort((a, b) => a - b)
    return this.#sortedCache.slice()
  }

  /**
   * The selection as the backend mirror takes it (`PaneSelection`): "every row in a range except
   * these" while that list is the shorter one, else the rows themselves. Costs the shorter list,
   * so ⌘A over 200k rows is a few numbers, and so is each cursor move under it.
   */
  toMirror(): PaneSelection {
    dependOn(this.#version)
    const all = this.#all
    if (all !== null && all.skipped + all.excluded.size <= this.#size()) {
      const except = Array.from(all.excluded)
      if (all.skip) for (const i of all.skip) if (i >= all.start && i < all.end) except.push(i)
      except.sort((a, b) => a - b)
      return { kind: 'range', start: all.start, end: all.end, except }
    }
    return { kind: 'rows', indices: this.sorted() }
  }

  /** Runs one gesture's writes and bumps the version once, only if something changed. */
  mutate<T>(write: (draft: SelectionDraft) => T): T {
    try {
      return write(this.#draft)
    } finally {
      if (this.#dirty) {
        this.#dirty = false
        this.#sortedCache = null
        this.#version = ++this.#writes
      }
    }
  }

  #inRange(all: AllExcept, index: number): boolean {
    return index >= all.start && index < all.end && !(all.skip?.has(index) ?? false)
  }

  #has(index: number): boolean {
    const all = this.#all
    if (all === null) return this.#some.has(index)
    return this.#inRange(all, index) && !all.excluded.has(index)
  }

  #size(): number {
    const all = this.#all
    if (all === null) return this.#some.size
    return all.end - all.start - all.skipped - all.excluded.size
  }

  *#values(): Generator<number> {
    const all = this.#all
    if (all === null) {
      yield* this.#some
      return
    }
    for (let i = all.start; i < all.end; i++) {
      if (this.#inRange(all, i) && !all.excluded.has(i)) yield i
    }
  }

  #add(index: number): void {
    const all = this.#all
    if (all !== null) {
      if (this.#inRange(all, index)) {
        if (all.excluded.delete(index)) this.#dirty = true
        return
      }
      this.#materialize()
    }
    if (this.#some.has(index)) return
    this.#some.add(index)
    this.#dirty = true
  }

  #delete(index: number): void {
    const all = this.#all
    if (all !== null) {
      if (!this.#inRange(all, index) || all.excluded.has(index)) return
      all.excluded.add(index)
      this.#dirty = true
      return
    }
    if (this.#some.delete(index)) this.#dirty = true
  }

  #clear(): void {
    if (this.#size() === 0 && this.#all === null) return
    this.#all = null
    this.#some.clear()
    this.#dirty = true
  }

  #selectRange(start: number, end: number, skip?: ReadonlySet<number>): void {
    this.#some.clear()
    this.#all = null
    this.#dirty = true
    if (end <= start) return
    let skipped = 0
    if (skip) for (const i of skip) if (i >= start && i < end) skipped++
    // A copy: the caller's set may change after the gesture.
    // eslint-disable-next-line svelte/prefer-svelte-reactivity -- plain storage, read under the version signal
    const ownSkip = skip && skip.size > 0 ? new Set(skip) : undefined
    // eslint-disable-next-line svelte/prefer-svelte-reactivity -- plain storage, read under the version signal
    this.#all = { start, end, skip: ownSkip, skipped, excluded: new Set() }
  }

  /** Turns All-except into the equivalent explicit set (a change outside the range needs it). */
  #materialize(): void {
    // eslint-disable-next-line svelte/prefer-svelte-reactivity -- plain storage, read under the version signal
    this.#some = new Set(this.#values())
    this.#all = null
  }
}
