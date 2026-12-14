import { tString } from '#lib/intl/messages.svelte.js'
import type { ByteQueryProblem } from '#lib/tauri-commands/index.js'
import type { FileEncoding } from '#lib/ipc/bindings.js'

/**
 * The search bar's words for a byte query the backend refused (`ByteQueryProblem`), read off
 * the variant, ❌ never off any text. `encodingLabel` names an encoding as the toolbar's
 * picker does.
 */
export function byteQueryProblemMessage(
  problem: ByteQueryProblem,
  encodingLabel: (encoding: FileEncoding) => string,
): string {
  switch (problem.kind) {
    case 'empty':
      return tString('viewer.search.problem.empty')
    case 'oddDigitCount':
      return tString('viewer.search.problem.oddDigitCount')
    case 'notHexDigit':
      return tString('viewer.search.problem.notHexDigit', { character: problem.character })
    case 'unencodable':
      return tString('viewer.search.problem.unencodable', {
        character: problem.character,
        encoding: encodingLabel(problem.encoding),
      })
    case 'tooLong':
      return tString('viewer.search.problem.tooLong', { maxBytes: problem.maxBytes })
  }
}
