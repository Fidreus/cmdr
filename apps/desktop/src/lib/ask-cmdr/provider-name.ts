/**
 * The name Ask Cmdr's copy gives the provider it talks to: a cloud preset's brand ("Anthropic"),
 * a custom endpoint's host ("litellm.example.com"), else the provider option's own label
 * ("Cloud AI", "Local LLM"). One function, so the settings section's "uses {provider}" and the
 * status corner's refusal notice can't name one setup two ways.
 */

import { tString } from '#lib/intl/messages.svelte.js'
import type { MessageKey } from '#lib/intl/keys.gen.js'
import { getCloudProvider, resolveCloudConfig, type AiProvider } from '#lib/settings/index.js'

const PROVIDER_LABEL_KEY: Record<AiProvider, MessageKey> = {
  off: 'settings.ai.provider.opt.off',
  cloud: 'settings.ai.provider.opt.cloud',
  local: 'settings.ai.provider.opt.local',
}

/**
 * @param cloudProviderConfigs `ai.cloudProviderConfigs` as stored (JSON), where a custom
 *   endpoint's base URL lives.
 */
export function askCmdrProviderName(
  provider: AiProvider,
  cloudProviderId: string,
  cloudProviderConfigs: string,
): string {
  if (provider !== 'cloud') return tString(PROVIDER_LABEL_KEY[provider])
  const preset = getCloudProvider(cloudProviderId)
  // A custom endpoint's preset name, "Custom", names nothing the person set up; its host does.
  if (cloudProviderId === 'custom') {
    const host = hostOf(resolveCloudConfig(cloudProviderId, cloudProviderConfigs).baseUrl)
    if (host) return host
  }
  return preset?.name ?? tString(PROVIDER_LABEL_KEY.cloud)
}

/** The host of `url`, or `null` when it doesn't parse as a URL with one. */
function hostOf(url: string): string | null {
  try {
    return new URL(url.trim()).hostname || null
  } catch {
    return null
  }
}
