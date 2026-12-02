/**
 * The name Ask Cmdr's copy gives the provider it talks to: a cloud preset's brand ("Anthropic"),
 * else the provider option's own label ("Cloud AI", "Local LLM"). One function, so the settings
 * section's "uses {provider}" and the status corner's refusal notice can't name one setup two ways.
 */

import { tString } from '#lib/intl/messages.svelte.js'
import type { MessageKey } from '#lib/intl/keys.gen.js'
import { getCloudProvider, type AiProvider } from '#lib/settings/index.js'

const PROVIDER_LABEL_KEY: Record<AiProvider, MessageKey> = {
  off: 'settings.ai.provider.opt.off',
  cloud: 'settings.ai.provider.opt.cloud',
  local: 'settings.ai.provider.opt.local',
}

export function askCmdrProviderName(provider: AiProvider, cloudProviderId: string): string {
  if (provider === 'cloud') {
    return getCloudProvider(cloudProviderId)?.name ?? tString(PROVIDER_LABEL_KEY.cloud)
  }
  return tString(PROVIDER_LABEL_KEY[provider])
}
