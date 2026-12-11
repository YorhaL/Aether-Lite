import { translate } from '@/i18n'
import { formatCompactNumber, formatTokens } from '@/utils/format'
import { asRecord, toNumber, type JsonRecord } from './requestDetailDisplay'

interface SettlementPricingSource {
  settlement?: unknown
  tiered_pricing?: unknown
}

export type CacheTTLPriceEntry = {
  ttl_minutes?: number | null
  cache_creation_price_per_1m?: number | null
  cache_read_price_per_1m?: number | null
}

export type PricingTierLike = {
  up_to?: number | null
  input_price_per_1m?: number | null
  output_price_per_1m?: number | null
  cache_creation_price_per_1m?: number | null
  cache_read_price_per_1m?: number | null
  cache_ttl_pricing?: CacheTTLPriceEntry[] | null
}

const PRICING_SOURCE_LABELS: Record<string, string> = {
  provider_override: '提供商定价',
  global_default: '全局定价',
  mixed: '混合定价',
  provider: '提供商定价',
  global: '全局定价',
  unpriced: '未定价',
}

export function resolveSettlementPricingSnapshot(source: SettlementPricingSource | null | undefined): JsonRecord | null {
  return asRecord(asRecord(asRecord(source?.settlement)?.settlement_snapshot)?.pricing_snapshot)
}

/** v3 settlement snapshot source first; legacy `tiered_pricing.source` only as fallback. */
export function resolveSettlementPricingSourceLabel(source: SettlementPricingSource | null | undefined): string | null {
  const snapshot = resolveSettlementPricingSnapshot(source)
  const keys = [snapshot?.pricing_source, snapshot?.tiered_pricing_source, asRecord(source?.tiered_pricing)?.source]
  for (const key of keys) {
    const label = typeof key === 'string' ? PRICING_SOURCE_LABELS[key.trim().toLowerCase()] : undefined
    if (label) return label
  }
  return null
}

export function resolveSettlementPricingTiers(source: SettlementPricingSource | null | undefined): JsonRecord[] | null {
  const records = (value: unknown) => {
    const tiers = Array.isArray(value) ? value.filter(item => asRecord(item)) as JsonRecord[] : []
    return tiers.length > 0 ? tiers : null
  }
  return records(asRecord(resolveSettlementPricingSnapshot(source)?.tiered_pricing)?.tiers)
    ?? records(asRecord(source?.tiered_pricing)?.tiers)
}

export function resolveProcessingTierPriceMultiplier(source: SettlementPricingSource | null | undefined): number | null {
  const value = resolveSettlementPricingSnapshot(source)?.processing_tier_price_multiplier
  return typeof value === 'number' && Number.isFinite(value) && value >= 0 ? value : null
}

export function formatPricePerMillion(value: unknown): string {
  return typeof value === 'number' && Number.isFinite(value) ? `$${Number.parseFloat(value.toFixed(4))}/M` : '-'
}

export function normalizeCacheTtlPricing(value: unknown): CacheTTLPriceEntry[] {
  return (Array.isArray(value) ? value : []).map(asRecord).filter(entry => entry !== null).map(entry => ({
    ttl_minutes: toNumber(entry.ttl_minutes),
    cache_creation_price_per_1m: toNumber(entry.cache_creation_price_per_1m),
    cache_read_price_per_1m: toNumber(entry.cache_read_price_per_1m),
  }))
}

export function findTierTtlEntry(tier: PricingTierLike | null | undefined, ttlMinutes: number | null): CacheTTLPriceEntry | undefined {
  if (ttlMinutes === null) return undefined
  return tier?.cache_ttl_pricing?.find(entry => Number(entry?.ttl_minutes || 0) === ttlMinutes)
}

/** Whether the tier prices cache creation separately for a long (>= 1h) TTL. */
export function hasTierCacheCreationSplitPricing(tier: PricingTierLike | null | undefined): boolean {
  return (tier?.cache_ttl_pricing ?? []).some(entry => (
    Number(entry?.ttl_minutes || 0) >= 60 && toNumber(entry?.cache_creation_price_per_1m) !== null
  ))
}

export function formatCacheTtlLabel(ttlMinutes: number | null | undefined): string {
  if (!ttlMinutes || ttlMinutes <= 0) return translate('ui.cacheCreation')
  if (ttlMinutes >= 60) return translate('ui.cacheWrite1Hour')
  if (ttlMinutes <= 5) return translate('ui.cacheWrite5Minutes')
  return `缓存创建(${ttlMinutes}min)`
}

export function getTierRangeText(tiers: Array<{ up_to?: number | null }>, index: number): string {
  const previous = tiers[index - 1]?.up_to
  const start = previous ? previous + 1 : 0
  const upTo = tiers[index].up_to
  return upTo ? `${formatTokens(start)} ~ ${formatTokens(upTo)} tokens` : `> ${formatTokens(start)} tokens`
}

export function parseImageSizePixels(size: string | null): number | null {
  if (!size) return null
  const [width, height] = size.toLowerCase().replace(/\s+/g, '').replace(/×/g, 'x').split('x').map(Number)
  return width > 0 && height > 0 && Number.isFinite(width * height) ? Math.trunc(width * height) : null
}

export function formatPixels(value: number): string {
  return `${formatCompactNumber(value)} px`
}

export function formatImagePriceBucket(bucket: string): string {
  if (bucket === 'default') return translate('ui.defaultPrice')
  if (bucket === 'unbounded') return translate('ui.unlimited')
  const match = bucket.match(/^<=([0-9]+)px$/)
  return match ? `<= ${formatPixels(Number(match[1]))}` : bucket
}
