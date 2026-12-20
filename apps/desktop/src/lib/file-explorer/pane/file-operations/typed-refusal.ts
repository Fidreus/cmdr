/** A refusal the MCP reply carries as a typed token (`refusal`) beside its words. */
export class TypedRefusal extends Error {
  readonly refusal: string

  constructor(refusal: string, message: string) {
    super(message)
    this.refusal = refusal
  }
}

/**
 * The pane's folder, unless it isn't the one the backend checked before it sent this create
 * (`checkedFolder`: the write-target gate looked at that folder, so a `nav_to_path` that landed
 * since must not carry the create somewhere unchecked). Throws the typed refusal `paneMoved`.
 */
export function refuseIfPaneMoved(path: string, checkedFolder: string | undefined): string {
  if (checkedFolder !== undefined && checkedFolder !== path) {
    throw new TypedRefusal(
      'paneMoved',
      'The pane moved to another folder while this was starting, so nothing was created. Check where it is and ask again.',
    )
  }
  return path
}
