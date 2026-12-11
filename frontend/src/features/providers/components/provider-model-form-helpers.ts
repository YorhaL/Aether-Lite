import type { ProviderTieredPricingConfig, TieredPricingConfig } from '@/api/endpoints'
import { tieredPricingHasImageOutputPricing } from '@/features/models/utils/tiered-pricing'

interface CapabilityCarrier {
  supported_capabilities?: string[] | null
  supports_embedding?: boolean | null
  effective_supports_embedding?: boolean | null
  supports_image_generation?: boolean | null
  effective_supports_image_generation?: boolean | null
  default_tiered_pricing?: TieredPricingConfig | null
  tiered_pricing?: ProviderTieredPricingConfig | null
  effective_tiered_pricing?: ProviderTieredPricingConfig | null
  config?: Record<string, unknown> | null
}

/** True when flags, capabilities, config type or an api-format suffix mark the model as `kind`. */
function hasCapability(model: CapabilityCarrier, kind: 'embedding' | 'image_generation', formatSuffix: RegExp) {
  const config = model.config || {}
  return model[`effective_supports_${kind}`] === true
    || model[`supports_${kind}`] === true
    || model.supported_capabilities?.includes(kind) === true
    || config[kind] === true
    || config.model_type === (kind === 'embedding' ? 'embedding' : 'image')
    || (Array.isArray(config.api_formats) && config.api_formats.some(format => formatSuffix.test(String(format).trim().toLowerCase())))
}

export const modelSupportsEmbedding = (model: CapabilityCarrier | null | undefined) =>
  !!model && hasCapability(model, 'embedding', /^(openai|gemini):embedding$/)

export const modelSupportsImageGeneration = (model: CapabilityCarrier | null | undefined) =>
  !!model && (hasCapability(model, 'image_generation', /:image$/)
    || [model.default_tiered_pricing, model.tiered_pricing, model.effective_tiered_pricing].some(tieredPricingHasImageOutputPricing))

const STANDARD_KEYS = ['tiers', 'image_output_prices', 'image_output_price_default', 'image_output_price_ranges',
  'image_output_price_per_image', 'image_output_price_matrix', 'image_prices']

type Json = Record<string, unknown>
const clone = <T>(value: T): T => JSON.parse(JSON.stringify(value)) as T
const isRecord = (value: unknown): value is Json => value !== null && typeof value === 'object' && !Array.isArray(value)
const root = (pricing: ProviderTieredPricingConfig): Json =>
  Object.fromEntries(Object.entries(pricing).filter(([key]) => key !== 'processing_tiers'))
const tiersOf = (pricing: ProviderTieredPricingConfig | null | undefined): Json =>
  isRecord(pricing?.processing_tiers) ? pricing.processing_tiers : {}
const hasEntries = (value: unknown) => (Array.isArray(value) ? value.length > 0 : isRecord(value) && Object.keys(value).length > 0)
const hasStandard = (pricing: ProviderTieredPricingConfig) =>
  hasEntries(pricing.tiers) || Number.isFinite(pricing.image_output_price_default)
  || STANDARD_KEYS.some(key => key !== 'tiers' && hasEntries(pricing[key]))

function equal(left: unknown, right: unknown): boolean {
  if (Object.is(left, right)) return true
  if (Array.isArray(left) && Array.isArray(right)) return left.length === right.length && left.every((v, i) => equal(v, right[i]))
  if (!isRecord(left) || !isRecord(right)) return false
  const keys = Object.keys(left)
  return keys.length === Object.keys(right).length && keys.every(key => key in right && equal(left[key], right[key]))
}

/**
 * The full catalog shown by the editor: GlobalModel Standard/default overlays plus Provider overrides.
 * A Provider override without Standard data inherits the global Standard but keeps its own metadata.
 */
export function mergeProviderTieredPricingForEditing(
  globalDefault: ProviderTieredPricingConfig | null | undefined,
  providerOverride: ProviderTieredPricingConfig | null | undefined,
): TieredPricingConfig | null {
  if (!providerOverride) return Array.isArray(globalDefault?.tiers) ? clone(globalDefault) as TieredPricingConfig : null
  let merged: Json
  if (hasStandard(providerOverride)) merged = root(providerOverride)
  else if (globalDefault) {
    const metadata = Object.entries(root(providerOverride)).filter(([key]) => !STANDARD_KEYS.includes(key))
    merged = { ...root(globalDefault), ...Object.fromEntries(metadata) }
  } else return null
  if (!Array.isArray(merged.tiers)) return null
  const processing = { ...tiersOf(globalDefault), ...tiersOf(providerOverride) }
  if (Object.keys(processing).length > 0) merged.processing_tiers = processing
  return clone(merged) as TieredPricingConfig
}

/**
 * Projects the edited catalog back to the smallest Provider override:
 * unchanged Standard and processing-tier values keep inheriting from the GlobalModel.
 */
export function buildProviderTieredPricingOverride(
  finalPricing: TieredPricingConfig | null,
  originalEditorPricing: TieredPricingConfig | null,
  originalOverride: ProviderTieredPricingConfig | null | undefined,
): ProviderTieredPricingConfig | null {
  if (!finalPricing) return null
  if (!originalEditorPricing) return clone(finalPricing)
  let result = clone(originalOverride || {}) as ProviderTieredPricingConfig
  if (!equal(root(finalPricing), root(originalEditorPricing))) {
    const kept = originalOverride && 'processing_tiers' in originalOverride ? originalOverride.processing_tiers : undefined
    result = clone(root(finalPricing)) as ProviderTieredPricingConfig
    if (kept !== undefined) result.processing_tiers = clone(kept)
  }
  const finalTiers = tiersOf(finalPricing)
  const baseline = tiersOf(originalEditorPricing)
  const next = { ...tiersOf(result) }
  let changed = false
  for (const key of new Set([...Object.keys(finalTiers), ...Object.keys(baseline)])) {
    if (equal(finalTiers[key], baseline[key])) continue
    changed = true
    if (finalTiers[key] === undefined) delete next[key]
    else next[key] = clone(finalTiers[key])
  }
  if (changed) {
    if (Object.keys(next).length > 0) result.processing_tiers = next as ProviderTieredPricingConfig['processing_tiers']
    else delete result.processing_tiers
  }
  return Object.keys(result).length > 0 ? result : null
}
