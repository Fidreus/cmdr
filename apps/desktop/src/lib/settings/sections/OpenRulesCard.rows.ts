/**
 * The searchable non-setting row of `OpenRulesCard.svelte`, the open-with rules card
 * ("Opening files") in Behavior › Navigation & file ops.
 *
 * Declaration only: it makes the card findable and never decides what renders. The
 * card gates itself on `shouldShow(id)` with this id, and joins the index only where
 * the card renders.
 */

import type { SearchableRow } from '../types'

export const openRulesRows: SearchableRow[] = [
  {
    id: 'row:behavior.openRules',
    section: ['Behavior', 'Navigation & file ops'],
    labelKey: 'settings.openRules.card.title',
    cardKey: 'settings.openRules.card.title',
    keywordsKey: 'settings.behavior.openRules.keywords',
    needsCapability: 'openWithRules',
  },
]
