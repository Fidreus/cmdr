/** Builders for the compare tests' rows, cells, layouts, and open results. */
import type {
  CompareCell,
  CompareLayout,
  CompareOpenResult,
  CompareRow,
  CompareRowKind,
  LineEnding,
} from '#lib/tauri-commands/index.js'

export function cell(text: string, lineNumber: number | null, extra: Partial<CompareCell> = {}): CompareCell {
  return { lineNumber, text, inline: [], continues: false, eol: 'lf', ...extra }
}

export function row(
  kind: CompareRowKind,
  left: CompareCell | null,
  right: CompareCell | null,
  fold: CompareRow['fold'] = null,
): CompareRow {
  return { kind, left, right, fold }
}

export function equalRow(text: string, line: number, eol: LineEnding = 'lf'): CompareRow {
  return row('equal', cell(text, line, { eol }), cell(text, line, { eol }))
}

export function layoutOf(overrides: Partial<CompareLayout> = {}): CompareLayout {
  return {
    totalRows: 10,
    identical: false,
    changes: 2,
    addedLines: 3,
    removedLines: 1,
    changedLines: 2,
    ruler: [null, 'added', null, 'removed', 'changed'],
    ...overrides,
  }
}

export function openResultOf(layout: CompareLayout | null = layoutOf()): CompareOpenResult {
  return {
    sessionId: 'session_1',
    kind: 'text',
    left: { fileName: 'left_file.txt', totalBytes: 100, encoding: 'utf8' },
    right: { fileName: 'right_file.txt', totalBytes: 120, encoding: 'windows1252' },
    layout,
    bytes: null,
  }
}
