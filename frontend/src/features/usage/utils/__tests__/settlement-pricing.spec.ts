import { describe, expect, it } from 'vitest'

import {
  formatPricePerMillion,
  getTierRangeText,
  resolveProcessingTierPriceMultiplier,
  resolveSettlementPricingSourceLabel,
  resolveSettlementPricingTiers,
} from '../settlement-pricing'

function buildSource(overrides: Record<string, unknown> = {}) {
  return {
    settlement: {
      rate_multiplier: 9,
      settlement_snapshot: {
        pricing_snapshot: {
          pricing_source: 'provider_override',
          tiered_pricing_source: 'global_default',
          processing_tier_price_multiplier: 2.5,
          tiered_pricing: { tiers: [{ up_to: null, input_price_per_1m: 5, output_price_per_1m: 30 }] },
          ...overrides,
        },
      },
    },
    tiered_pricing: { source: 'global', tiers: [{ up_to: null, input_price_per_1m: 1 }] },
  }
}

describe('settlement pricing presentation', () => {
  it('prefers the resolved snapshot catalog and falls back to legacy tiers', () => {
    expect(resolveSettlementPricingTiers(buildSource())).toEqual([{ up_to: null, input_price_per_1m: 5, output_price_per_1m: 30 }])
    expect(resolveSettlementPricingTiers(buildSource({ tiered_pricing: null }))).toEqual([{ up_to: null, input_price_per_1m: 1 }])
  })

  it.each([
    [buildSource({ pricing_source: 'provider_override' }), '提供商定价'],
    [buildSource({ pricing_source: 'global_default' }), '全局定价'],
    [buildSource({ pricing_source: 'mixed' }), '混合定价'],
    [buildSource({ pricing_source: null, tiered_pricing_source: 'global_default' }), '全局定价'],
    [{ tiered_pricing: { source: 'provider' } }, '提供商定价'],
  ])('maps the pricing source label (%#)', (source, label) => {
    expect(resolveSettlementPricingSourceLabel(source)).toBe(label)
  })

  it('uses only processing_tier_price_multiplier, never settlement.rate_multiplier', () => {
    expect(resolveProcessingTierPriceMultiplier(buildSource())).toBe(2.5)
    expect(resolveProcessingTierPriceMultiplier(buildSource({ processing_tier_price_multiplier: null }))).toBeNull()
    expect(resolveProcessingTierPriceMultiplier({ settlement: { rate_multiplier: 9 } })).toBeNull()
  })

  it.each([[0.1, '$0.1/M'], [0, '$0/M'], [undefined, '-'], [null, '-']])('formats price %j as %s', (value, text) => {
    expect(formatPricePerMillion(value)).toBe(text)
  })

  it('describes tier token ranges', () => {
    const tiers = [{ up_to: 1000 }, { up_to: null }]
    expect(getTierRangeText(tiers, 0)).toBe('0 ~ 1K tokens')
    expect(getTierRangeText(tiers, 1)).toBe('> 1K tokens')
  })
})
