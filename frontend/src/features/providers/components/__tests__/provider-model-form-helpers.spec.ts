import { describe, expect, it } from 'vitest'

import {
  buildProviderTieredPricingOverride, modelSupportsEmbedding, modelSupportsImageGeneration,
} from '../provider-model-form-helpers'

describe('provider model capability detection', () => {
  it.each([
    { supported_capabilities: ['embedding'] },
    { config: { embedding: true } },
    { config: { model_type: 'embedding' } },
    { config: { api_formats: ['openai:embedding'] } },
    { config: { api_formats: ['gemini:embedding'] } },
    { supports_embedding: true },
    { effective_supports_embedding: true },
  ])('detects embedding metadata from %o', (model) => {
    expect(modelSupportsEmbedding(model)).toBe(true)
  })

  it.each([
    { supported_capabilities: ['image_generation'] },
    { config: { model_type: 'image' } },
    { config: { api_formats: ['openai:image'] } },
    { effective_supports_image_generation: true },
  ])('detects image generation from %o', (model) => {
    expect(modelSupportsImageGeneration(model)).toBe(true)
  })

  it('rejects models without capability metadata', () => {
    expect(modelSupportsEmbedding({ config: { api_formats: ['openai:chat'] } })).toBe(false)
    expect(modelSupportsImageGeneration(null)).toBe(false)
  })
})

// Tier edits and processing-only reopen round-trips are covered through ProviderModelFormDialog.
describe('provider model pricing overrides', () => {
  const inherited = {
    tiers: [{ up_to: null, input_price_per_1m: 5, output_price_per_1m: 30 }],
    future_global_option: 'inherit-only',
    processing_tiers: { priority: { price_multiplier: 2.5 }, fast: { price_multiplier: 2 } },
  }
  const editPriority = <T extends typeof inherited>(pricing: T, multiplier: number) => {
    const next = structuredClone(pricing)
    next.processing_tiers.priority.price_multiplier = multiplier
    return next
  }

  it('keeps an existing Provider Standard override while adding only the edited tier', () => {
    const providerStandard = { tiers: [{ up_to: null, input_price_per_1m: 7, output_price_per_1m: 42 }], provider_contract: 'keep' }
    const editor = { ...structuredClone(providerStandard), future_global_option: 'x', processing_tiers: structuredClone(inherited.processing_tiers) }
    expect(buildProviderTieredPricingOverride(editPriority(editor, 3), editor, providerStandard))
      .toEqual({ ...providerStandard, processing_tiers: { priority: { price_multiplier: 3 } } })
  })

  it('replaces Standard when the root pricing changes', () => {
    const edited = { ...structuredClone(inherited), tiers: [{ up_to: null, input_price_per_1m: 6, output_price_per_1m: 30 }] }
    expect(buildProviderTieredPricingOverride(edited, inherited, null)).toEqual({ tiers: edited.tiers, future_global_option: 'inherit-only' })
  })
})
