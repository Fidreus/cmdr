/**
 * Tier 3 a11y tests for what the delete dialog says around its list: the refusal that takes the
 * list's place, and the two warning banners. One file, since `svelte-tests` charges per file.
 */

import { afterEach, describe, it } from 'vitest'
import { createRawSnippet, mount, tick } from 'svelte'
import DeleteRefusal from './DeleteRefusal.svelte'
import DeleteWarningBanner from './DeleteWarningBanner.svelte'
import HiddenLinksWarning from './HiddenLinksWarning.svelte'
import PermanentDeleteWarning from './PermanentDeleteWarning.svelte'
import { hiddenLinksMessage } from '../transfer/share-link-error-messages'
import { homeFolderMessage } from '../transfer/refusal-error-messages'
import { expectNoA11yViolations } from '#lib/test-a11y.js'

const linksText = hiddenLinksMessage({
  type: 'folders_may_be_links',
  path: '/Volumes/test-share',
  volumeId: 'test-share',
  share: 'test-share',
  why: 'switchedOffForShare',
  sameAs: null,
})

async function audit(mountInto: (target: HTMLElement) => unknown) {
  const target = document.createElement('div')
  document.body.appendChild(target)
  mountInto(target)
  await tick()
  await expectNoA11yViolations(target)
}

afterEach(() => {
  document.body.innerHTML = ''
})

describe('delete notices a11y', () => {
  it('DeleteRefusal: the home folder', async () => {
    await audit((target) =>
      mount(DeleteRefusal, {
        target,
        props: { text: homeFolderMessage('/Users/test_user_1', 'isHome', 'delete'), why: 'homeFolder' },
      }),
    )
  })

  it('DeleteRefusal: folders that may be links', async () => {
    await audit((target) => mount(DeleteRefusal, { target, props: { text: linksText, why: 'hiddenLinks' } }))
  })

  it('DeleteRefusal: folders that take no changes', async () => {
    await audit((target) =>
      mount(DeleteRefusal, {
        target,
        props: {
          text: { title: 'Test title', message: 'Test message', suggestion: 'Test suggestion' },
          why: 'notWritable',
        },
      }),
    )
  })

  it('HiddenLinksWarning with its way out', async () => {
    await audit((target) => mount(HiddenLinksWarning, { target, props: { text: linksText, onConnect: () => {} } }))
  })

  it('PermanentDeleteWarning on a volume without a trash', async () => {
    await audit((target) =>
      mount(PermanentDeleteWarning, {
        target,
        props: {
          isArchive: false,
          pathCrossesSignedPackage: false,
          alreadyInTrashCount: null,
          trashOffInSettings: false,
          onlineOnlyExtent: null,
          supportsTrash: false,
        },
      }),
    )
  })

  it('PermanentDeleteWarning on items in the trash already', async () => {
    await audit((target) =>
      mount(PermanentDeleteWarning, {
        target,
        props: {
          isArchive: false,
          pathCrossesSignedPackage: false,
          alreadyInTrashCount: 2,
          trashOffInSettings: false,
          onlineOnlyExtent: null,
          supportsTrash: true,
        },
      }),
    )
  })

  it('DeleteWarningBanner around any text', async () => {
    await audit((target) =>
      mount(DeleteWarningBanner, {
        target,
        props: {
          icon: 'link',
          children: createRawSnippet(() => ({ render: () => '<p>test text</p>' })),
        },
      }),
    )
  })
})
