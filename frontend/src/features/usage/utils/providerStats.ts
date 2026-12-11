import type { UsageByProvider } from '@/api/usage'

export function isUsageProviderVisible(provider: string | undefined | null): provider is string {
  const normalized = provider?.trim().toLowerCase()
  return !!normalized && !['unknown', 'unknow', 'pending'].includes(normalized)
}

/** Drops placeholder providers that never resolved to a real upstream. */
export function normalizeUsageProviderStats(providerData: UsageByProvider[]): UsageByProvider[] {
  return providerData.filter(item => isUsageProviderVisible(item.provider))
}
