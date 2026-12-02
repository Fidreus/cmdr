/**
 * The redundancy verdict, across every surface of a style-dump sweep.
 *
 * Each surface reports what removing each matched declaration did there
 * (`DeclarationProbe`); this ledger folds those together and decides:
 *
 * - **changed**: removing it moved a value on at least one surface. Kept.
 * - **redundant**: EVERY selector in its list matched visible text (or an ancestor
 *   of it) on some surface, and removing it moved nothing on any surface. The
 *   per-selector rule stops `.row, .row-hover:hover { color }` from passing on the
 *   strength of `.row` alone.
 * - **unknown**: never matched, partly matched, or untestable. Kept.
 *
 * Then a source declaration is redundant only when EVERY live declaration that maps
 * to it is, so a source rule the minifier split in two needs both halves cleared.
 */

import type { DeclarationProbe } from './style-dump-probe.js'
import {
  mapPart,
  splitSelectorList,
  type PartMapping,
  type SourceDeclaration,
  type SourceIndex,
  type TypeProperty,
} from './style-dump-source.js'

interface LedgerEntry {
  probe: DeclarationProbe
  partsMatched: boolean[]
  testedOn: string[]
  changedOn?: string
  untestable?: string
}

/** A ledger as JSON: the report's `ledger` field, and what `load` takes back. */
export interface LedgerSnapshot {
  surfaces: string[]
  entries: LedgerEntry[]
}

/** One source declaration proven redundant, with everything a codemod or a reviewer needs. */
export interface RedundantDeclaration {
  file: string
  line: number
  column: number
  /** Offsets into the file of `prop: value` (no `;`): the codemod's exact address. */
  start: number
  end: number
  selector: string
  property: TypeProperty
  value: string
  /** The live declarations that map here, and the surfaces each was tested on. */
  live: { id: string; testedOn: number }[]
}

export interface RedundancyReport {
  surfaces: string[]
  counts: {
    liveDeclarations: number
    changed: number
    redundantLive: number
    unknown: number
    untestable: number
    redundantSource: number
    byProperty: Record<string, number>
  }
  redundant: RedundantDeclaration[]
  /** Live declarations judged redundant whose source couldn't be pinned down; not in `redundant`. */
  unmapped: { id: string; parts: PartMapping[] }[]
  /**
   * Source declarations held back although a live test passed: some live copies
   * redundant and others not, or a size/weight under a `font` shorthand. Kept.
   */
  heldBack: string[]
  restoreFailures: string[]
  ledger: LedgerSnapshot
}

/**
 * Another rule in the same file that sets the same property on a STATE of this rule's
 * element: `.tab` against `.tab.active` / `.tab:hover`, or `.tab` against
 * `.pane.is-focused .tab`. With only the active tab on screen, `.tab`'s colour changes
 * nothing anywhere the sweep looks, yet it's what every inactive tab wears. Answers
 * the variant's selector, or `null`.
 */
export function stateVariantOf(decl: SourceDeclaration, fileDecls: SourceDeclaration[]): string | null {
  for (const base of decl.canonicalParts) {
    for (const other of fileDecls) {
      if (other === decl || other.property !== decl.property) continue
      for (const part of other.canonicalParts) {
        if (part === base) continue
        const refines = part.startsWith(base) && /^[.:[]/.test(part.slice(base.length))
        const scoped = part.endsWith(` ${base}`) || part.endsWith(`>${base}`)
        if (refines || scoped) return part
      }
    }
  }
  return null
}

interface SourceSlot {
  decl: SourceDeclaration
  verdicts: { id: string; redundant: boolean; testedOn: number }[]
}

/** Why a source declaration whose live tests passed is still kept, or `null` to delete it. */
function holdBackReason(slot: SourceSlot, index: SourceIndex): string | null {
  const d = slot.decl
  if (slot.verdicts.some((v) => !v.redundant)) return 'some live copies changed something or were never fully matched'
  if (d.property !== 'color' && d.fontShorthand !== null && d.fontShorthand.toLowerCase() !== 'inherit') {
    return `its rule also has \`font: ${d.fontShorthand}\``
  }
  const variant = stateVariantOf(d, index.byFile.get(d.file) ?? [])
  if (variant !== null) return `base of \`${variant}\`; the plain state may not have been on screen`
  return null
}

export class RedundancyLedger {
  private readonly entries = new Map<string, LedgerEntry>()
  private readonly surfaces: string[] = []
  private readonly restoreFailures: string[] = []

  /** Folds in one surface's probes. */
  add(surface: string, probes: DeclarationProbe[], restoreFailures: string[] = []): void {
    this.surfaces.push(surface)
    for (const failure of restoreFailures) this.restoreFailures.push(`${surface}: ${failure}`)
    for (const probe of probes) {
      this.fold(probe.id, {
        probe,
        partsMatched: probe.partsMatched,
        testedOn: probe.tested ? [surface] : [],
        changedOn: probe.changed ? `${surface}: ${probe.changeSample ?? ''}` : undefined,
        untestable: probe.untestable,
      })
    }
  }

  private fold(id: string, incoming: LedgerEntry): void {
    let entry = this.entries.get(id)
    if (!entry) {
      entry = { probe: incoming.probe, partsMatched: incoming.partsMatched.map(() => false), testedOn: [] }
      this.entries.set(id, entry)
    }
    const target = entry
    incoming.partsMatched.forEach((m, i) => {
      if (m) target.partsMatched[i] = true
    })
    if (incoming.untestable !== undefined) target.untestable = incoming.untestable
    target.testedOn.push(...incoming.testedOn)
    if (incoming.changedOn !== undefined && target.changedOn === undefined) target.changedOn = incoming.changedOn
  }

  /** Everything this ledger knows, for a later sweep of the same build to fold in. */
  snapshot(): LedgerSnapshot {
    return { surfaces: [...this.surfaces], entries: [...this.entries.values()] }
  }

  /**
   * Folds in an earlier sweep's ledger, so the verdict covers both: the way to judge
   * redundancy in BOTH colour schemes, which one sweep can't switch between. Only
   * meaningful for the same build, since ids are live selectors.
   */
  load(snapshot: LedgerSnapshot, tag: string): void {
    for (const surface of snapshot.surfaces) this.surfaces.push(`${tag}:${surface}`)
    for (const entry of snapshot.entries) this.fold(entry.probe.id, entry)
  }

  /** Ids already proven to change something; the page needn't test them again. */
  changedIds(): string[] {
    const out: string[] = []
    for (const [id, entry] of this.entries) if (entry.changedOn !== undefined) out.push(id)
    return out
  }

  private verdict(entry: LedgerEntry): 'changed' | 'redundant' | 'unknown' {
    if (entry.changedOn !== undefined) return 'changed'
    if (entry.untestable !== undefined) return 'unknown'
    if (entry.testedOn.length === 0 || !entry.partsMatched.every((m) => m)) return 'unknown'
    return 'redundant'
  }

  /** Source declaration → the verdicts of every live declaration mapping to it. */
  private collectBySource(
    index: SourceIndex,
    counts: RedundancyReport['counts'],
  ): {
    bySource: Map<string, SourceSlot>
    unmapped: RedundancyReport['unmapped']
  } {
    const bySource = new Map<string, SourceSlot>()
    const unmapped: RedundancyReport['unmapped'] = []
    for (const [id, entry] of this.entries) {
      const verdict = this.verdict(entry)
      counts[verdict === 'changed' ? 'changed' : verdict === 'redundant' ? 'redundantLive' : 'unknown']++
      if (entry.untestable !== undefined) counts.untestable++
      const labels = entry.probe.media === '' ? [] : entry.probe.media.split(' | ')
      const parts = splitSelectorList(entry.probe.selectorText).map((part) =>
        mapPart(index, part, entry.probe.property, labels, entry.probe.value),
      )
      if (verdict === 'redundant' && parts.some((p) => p.status !== 'mapped')) {
        unmapped.push({ id, parts })
        continue
      }
      for (const part of parts) {
        if (part.status !== 'mapped' || !part.decl) continue
        const key = `${part.decl.file}:${String(part.decl.start)}`
        let slot = bySource.get(key)
        if (!slot) {
          slot = { decl: part.decl, verdicts: [] }
          bySource.set(key, slot)
        }
        if (!slot.verdicts.some((v) => v.id === id)) {
          slot.verdicts.push({ id, redundant: verdict === 'redundant', testedOn: entry.testedOn.length })
        }
      }
    }
    return { bySource, unmapped }
  }

  report(index: SourceIndex): RedundancyReport {
    const counts: RedundancyReport['counts'] = {
      liveDeclarations: this.entries.size,
      changed: 0,
      redundantLive: 0,
      unknown: 0,
      untestable: 0,
      redundantSource: 0,
      byProperty: {},
    }
    const { bySource, unmapped } = this.collectBySource(index, counts)
    const redundant: RedundantDeclaration[] = []
    const heldBack: string[] = []
    for (const [key, slot] of bySource) {
      const yes = slot.verdicts.filter((v) => v.redundant)
      if (yes.length === 0) continue
      const d = slot.decl
      const reason = holdBackReason(slot, index)
      if (reason !== null) {
        heldBack.push(`${key} (${d.selector} { ${d.property} }): ${reason}`)
        continue
      }
      redundant.push({
        file: d.file,
        line: d.line,
        column: d.column,
        start: d.start,
        end: d.end,
        selector: d.selector,
        property: d.property,
        value: d.value,
        live: yes.map((v) => ({ id: v.id, testedOn: v.testedOn })),
      })
      counts.byProperty[d.property] = (counts.byProperty[d.property] ?? 0) + 1
    }
    redundant.sort((a, b) => (a.file === b.file ? a.start - b.start : a.file < b.file ? -1 : 1))
    counts.redundantSource = redundant.length
    return {
      surfaces: this.surfaces,
      counts,
      redundant,
      unmapped,
      heldBack,
      restoreFailures: this.restoreFailures,
      ledger: this.snapshot(),
    }
  }
}
