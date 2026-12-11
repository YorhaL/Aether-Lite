import type { PricingTier, TieredPricingConfig } from '@/api/endpoints/types'
import { formatTokens } from '@/utils/format'

export type TierPriceKey =
  | 'input_price_per_1m'
  | 'output_price_per_1m'
  | 'cache_creation_price_per_1m'
  | 'cache_read_price_per_1m'

export function getFirstTierPrice(
  tieredPricing: TieredPricingConfig | undefined | null,
  priceKey: TierPriceKey,
): string {
  if (!tieredPricing?.tiers?.length) return '-'
  const value = tieredPricing.tiers[0]?.[priceKey]
  if (value == null || value === 0) return '-'
  return `$${value.toFixed(2)}`
}

export function getFirstTierPriceNumber(
  tieredPricing: TieredPricingConfig | undefined | null,
  type: 'input' | 'output',
): number | null {
  if (!tieredPricing?.tiers?.length) return null
  const firstTier = tieredPricing.tiers[0]
  return (type === 'input' ? firstTier?.input_price_per_1m : firstTier?.output_price_per_1m) || null
}

export function getTierCount(tieredPricing: TieredPricingConfig | undefined | null): number {
  return tieredPricing?.tiers?.length || 0
}

export function hasTieredPricing(tieredPricing: TieredPricingConfig | undefined | null): boolean {
  return getTierCount(tieredPricing) > 1
}

export function formatTierLimit(limit: number | null | undefined): string {
  if (limit == null) return ''
  return formatTokens(limit)
}

export function get1hCachePrice(tier: PricingTier): string {
  const ttl1h = tier.cache_ttl_pricing?.find(entry => entry.ttl_minutes === 60)
  return ttl1h ? `$${ttl1h.cache_creation_price_per_1m.toFixed(2)}` : '-'
}

export function getFirst1hCachePrice(tieredPricing: TieredPricingConfig | undefined | null): string {
  if (!tieredPricing?.tiers?.length) return '-'
  const firstTier = tieredPricing.tiers[0]
  return firstTier ? get1hCachePrice(firstTier) : '-'
}

export function formatImageSize(value: string): string {
  return value.replace(/\s*[xX×]\s*/g, ' x ')
}
