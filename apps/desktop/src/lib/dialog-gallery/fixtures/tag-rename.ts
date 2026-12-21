/**
 * Fixtures for `tag-rename` (`#lib/file-explorer/tags/TagRenameDialog.svelte`). Prop-driven. The
 * dialog counts for real on mount, so the fixture names a folder that doesn't exist: the count
 * says no items carry the tag and nothing is ever written.
 */
export interface TagRenameFixture {
  tag: { name: string }
  volumeId: string
  folderPath: string
}

const NO_SUCH_FOLDER = '/tmp/cmdr-gallery-no-such-folder'

export const tagRenameFixtures: Record<string, TagRenameFixture | undefined> = {
  short: { tag: { name: 'Projct Alpha' }, volumeId: 'root', folderPath: NO_SUCH_FOLDER },
  long: { tag: { name: 'Client review' }, volumeId: 'root', folderPath: NO_SUCH_FOLDER },
}
