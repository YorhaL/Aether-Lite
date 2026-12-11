<template>
  <Card>
    <div class="p-3 sm:p-4">
      <div class="mb-4 flex flex-wrap items-center gap-x-2 gap-y-1 text-xs sm:text-sm">
        <span class="mb-1 w-full sm:mb-0 sm:w-auto">
          <span class="rounded bg-muted px-1.5 py-0.5 text-[10px] text-muted-foreground/70">{{ pricingLabel }}</span>
        </span>
        <template
          v-for="(fact, index) in summaryFacts"
          :key="fact.label"
        >
          <span
            class="text-muted-foreground"
            :class="{ 'hidden sm:inline': index === 0 }"
          >|</span>
          <span class="whitespace-nowrap">
            <span class="text-muted-foreground">{{ fact.label }}</span>
            <span
              class="ml-1 font-bold"
              :class="fact.class"
              v-bind="fact.attrs"
            >{{ fact.value }}</span>
          </span>
        </template>
      </div>

      <dl
        v-if="tierLabel && multiplier === null"
        class="mb-4 grid grid-cols-1 gap-x-4 gap-y-1.5 text-xs sm:grid-cols-2"
        data-testid="service-tier-facts"
      >
        <div
          v-for="label in [t('ui.upstreamRequestTier'), t('ui.billingTier')]"
          :key="label"
          class="flex min-w-0 items-baseline justify-between gap-3 sm:block"
        >
          <dt class="text-muted-foreground">
            {{ label }}
          </dt>
          <dd
            class="truncate font-mono font-medium text-foreground sm:mt-0.5"
            :title="tierLabel"
          >
            {{ tierLabel }}
          </dd>
        </div>
      </dl>
      <div
        v-if="detail.chat_pii_redaction"
        data-request-detail-pii-redaction
        class="mb-4 flex items-start gap-2 rounded-lg border border-emerald-500/30 bg-emerald-500/5 px-3 py-2 text-xs text-emerald-700 dark:text-emerald-400"
      >
        <ShieldCheck class="mt-0.5 h-3.5 w-3.5 shrink-0" />
        <span>{{ t('ui.thisRequestTriggeredSensitiveInformationProtectionSensitiveInformationWasReplaced') }}</span>
      </div>

      <Separator class="mb-4" />

      <div
        v-if="!usageAvailable || !pricingAvailable"
        :data-request-detail-usage-unavailable="usageAvailable ? undefined : ''"
        :data-request-detail-usage-unpriced="usageAvailable ? '' : undefined"
        class="rounded-lg border border-dashed border-muted-foreground/30 bg-muted/20 p-3 text-xs text-muted-foreground"
      >
        <template v-if="!usageAvailable">
          {{ t('ui.theUpstreamDidNotProvideVerifiableTokenOrCostUsagebb920c5') }}
        </template>
        <template v-else>
          {{ t('ui.theUpstreamProvidedAuthoritativeTokenUsageIncludingAudioTokensThat') }}
          <span v-if="(detail.input_audio_tokens || 0) > 0 || (detail.output_audio_tokens || 0) > 0">
            {{ t('ui.audioInputOutput') }}{{ detail.input_audio_tokens || 0 }} / {{ detail.output_audio_tokens || 0 }}。
          </span>
        </template>
      </div>

      <template v-else>
        <!-- Token 阶梯计费 -->
        <div
          v-if="hasTokenCost"
          class="mb-3 space-y-2"
        >
          <div class="flex flex-wrap items-center gap-2 text-xs text-muted-foreground">
            <span class="font-medium text-foreground">{{ t('ui.tokenBilling') }}</span>
            <span class="font-mono font-medium text-foreground">
              <template v-if="multiplier !== null">${{ sum(costRows.map(row => row.cost)).toFixed(6) }} × {{ multiplier }} ({{ processingTierLabel }} {{ t('ui.tier0eeaab6') }}</template>
              <template v-else>${{ sum(rawCosts).toFixed(6) }}</template>
            </span>
            <span class="text-muted-foreground/60">{{ t('ui.input') }} {{ formatTokens(inputTokens) }} {{ t('ui.cacheWrite') }} {{ cacheCreationSummary }} {{ t('ui.cacheRead') }} {{ formatTokens(cacheReadTokens) }})</span>
            <Badge
              v-if="tiers.length > 1"
              variant="outline"
              class="h-4 px-1.5 py-0 text-[10px]"
            >
              {{ t('ui.matchedTier') }} {{ tierIndex + 1 }} {{ t('ui.tier0e13242') }}
            </Badge>
          </div>

          <div
            v-for="(tier, index) in tiers"
            :key="index"
            class="space-y-2 rounded-lg border p-3"
            :class="index === tierIndex ? 'border-primary/30 bg-primary/5' : 'border-border/50 bg-muted/20 opacity-60'"
          >
            <div class="flex flex-col gap-1 text-xs sm:flex-row sm:items-center sm:justify-between sm:gap-2">
              <div class="flex items-center gap-2">
                <span
                  class="font-medium"
                  :class="index === tierIndex ? 'text-primary' : 'text-muted-foreground'"
                >{{ t('ui.noaf50a0f') }} {{ index + 1 }} {{ t('ui.tier0e13242') }}</span>
                <span class="text-muted-foreground">{{ getTierRangeText(tiers, index) }}</span>
                <Badge
                  v-if="index === tierIndex"
                  variant="default"
                  class="h-4 px-1.5 py-0 text-[10px]"
                >
                  {{ t('ui.current') }}
                </Badge>
              </div>
              <div class="grid grid-cols-2 gap-x-4 gap-y-1 text-muted-foreground sm:flex sm:flex-wrap sm:items-center sm:gap-2">
                <span
                  v-for="item in tierPrices(tier)"
                  :key="item.label"
                  class="flex justify-between gap-1 sm:block"
                >{{ item.label }} <span>{{ formatPricePerMillion(item.price) }}</span></span>
              </div>
            </div>

            <template v-if="index === tierIndex">
              <div class="grid gap-x-8 gap-y-2 sm:grid-cols-2">
                <div
                  v-for="row in costRows"
                  :key="row.label"
                  class="grid grid-cols-[64px_minmax(0,1fr)_92px] items-center gap-x-2"
                >
                  <span class="text-xs text-muted-foreground">{{ row.label }}</span>
                  <span class="text-right font-mono text-sm font-semibold tabular-nums sm:text-center">{{ row.tokens }}</span>
                  <span class="text-right font-mono text-xs tabular-nums">${{ row.cost.toFixed(6) }}</span>
                </div>
              </div>
              <div
                v-for="row in cacheSplitRows"
                :key="row.label"
                class="grid grid-cols-[64px_minmax(0,1fr)_68px_92px] items-center gap-x-2 text-xs text-muted-foreground/70 sm:pl-[56px]"
              >
                <span>{{ row.label }}</span>
                <span class="text-right font-mono tabular-nums text-foreground/90">{{ formatTokens(row.tokens) }}</span>
                <span :class="{ invisible: row.price === null }">{{ formatPricePerMillion(row.price) }}</span>
                <span
                  class="text-right font-mono tabular-nums"
                  :class="{ invisible: row.price === null }"
                >${{ ((row.tokens * (row.price ?? 0)) / 1_000_000).toFixed(6) }}</span>
              </div>
            </template>
          </div>
        </div>

        <!-- 按次计费 -->
        <div
          v-if="requestCost > 0"
          class="mb-3 space-y-2"
        >
          <div class="flex items-center gap-2 text-xs">
            <span class="font-medium text-foreground">{{ t('ui.perRequestBilling') }}</span>
            <span class="font-mono font-medium text-foreground">${{ requestCost.toFixed(6) }}</span>
          </div>
          <div class="space-y-2 rounded-lg border border-primary/30 bg-primary/5 p-3">
            <div
              v-if="pricePerRequest > 0"
              class="text-right text-xs text-muted-foreground"
            >
              ${{ pricePerRequest.toFixed(6) }}{{ t('ui.requestad9c0d7') }}
            </div>
            <div class="flex items-center">
              <span class="w-[56px] text-xs text-muted-foreground">{{ t('ui.requestCount') }}</span>
              <span class="flex-1 text-center font-mono text-sm font-semibold">1</span>
              <span class="font-mono text-xs font-medium">${{ requestCost.toFixed(6) }}</span>
            </div>
          </div>
        </div>

        <!-- 图片输出计费 -->
        <div
          v-if="image.visible"
          class="mb-3 space-y-2 rounded-lg border border-primary/30 bg-primary/5 p-3"
        >
          <div class="flex flex-col gap-1 text-xs sm:flex-row sm:items-center sm:justify-between sm:gap-2">
            <div class="flex flex-wrap items-center gap-2">
              <span class="font-medium text-primary">{{ t('ui.imageOutput') }}</span>
              <Badge
                variant="outline"
                class="h-4 px-1.5 py-0 text-[10px]"
              >
                {{ image.billingLabel }}
              </Badge>
              <span
                v-if="image.descriptor"
                class="font-mono text-muted-foreground"
              >{{ image.descriptor }}</span>
            </div>
            <span
              v-if="image.pricePerImage !== null"
              class="font-mono text-muted-foreground"
            >{{ formatTokens(image.count) }} {{ t('ui.images') }}{{ image.pricePerImage.toFixed(6) }}{{ t('ui.image04480b6') }}{{ image.cost.toFixed(6) }}</span>
          </div>
          <div class="flex items-center">
            <div class="flex flex-1 items-center">
              <span class="w-[56px] text-xs text-muted-foreground">{{ t('ui.quantity') }}</span>
              <span class="flex-1 text-center font-mono text-sm font-semibold">{{ formatTokens(image.count) }}</span>
              <span class="font-mono text-xs">${{ image.cost.toFixed(6) }}</span>
            </div>
            <Separator
              orientation="vertical"
              class="mx-4 h-4"
            />
            <div class="flex flex-1 items-center">
              <span class="w-[56px] text-xs text-muted-foreground">{{ t('ui.format') }}</span>
              <span class="flex-1 text-center font-mono text-sm font-semibold">{{ image.format || '-' }}</span>
              <span class="font-mono text-xs text-muted-foreground">{{ image.billingLabel }}</span>
            </div>
          </div>
        </div>
      </template>
    </div>
  </Card>
</template>

<script setup lang="ts">
import { computed } from 'vue'
import { ShieldCheck } from 'lucide-vue-next'
import { useI18n } from '@/i18n'
import Card from '@/components/ui/card.vue'
import Badge from '@/components/ui/badge.vue'
import Separator from '@/components/ui/separator.vue'
import type { RequestDetail } from '@/api/dashboard'
import { formatTokens } from '@/utils/format'
import { formatDurationMs, formatOutputRateValue, getDisplayOutputRate } from '../performance'
import { getCacheCreationTokens } from '../token-normalization'
import { formatServiceTierFact } from '../utils/service-tier'
import {
  asRecord,
  detailCacheCreation1hTokens,
  detailCacheCreation5mTokens,
  detailEffectiveInputTokens,
  detailTotalCost,
  getNestedNumber,
  getNestedString,
  getNestedValue,
  toNumber,
} from '../utils/requestDetailDisplay'
import {
  findTierTtlEntry,
  formatCacheTtlLabel,
  formatImagePriceBucket,
  formatPixels,
  formatPricePerMillion,
  getTierRangeText,
  hasTierCacheCreationSplitPricing,
  normalizeCacheTtlPricing,
  parseImageSizePixels,
  resolveProcessingTierPriceMultiplier,
  resolveSettlementPricingSnapshot,
  resolveSettlementPricingSourceLabel,
  resolveSettlementPricingTiers,
  type CacheTTLPriceEntry,
  type PricingTierLike,
} from '../utils/settlement-pricing'

/** Cost and performance overview: totals, latency, throughput and token / per-request / image billing. */
const props = defineProps<{
  detail: RequestDetail
  /** Final provider request tier (the only tier used for display and billing). */
  serviceTier: string | null | undefined
}>()

const { t } = useI18n()
const sum = (values: number[]) => values.reduce((total, value) => total + value, 0)

const usageAvailable = computed(() => props.detail.usage_available !== false)
const pricingAvailable = computed(() => usageAvailable.value && props.detail.usage_pricing_available !== false)

const pricingLabel = computed(() => {
  if (!usageAvailable.value) return t('ui.usageUnavailable')
  if (!pricingAvailable.value) return t('ui.audioUsageUnpriced')
  return resolveSettlementPricingSourceLabel(props.detail) ?? t('ui.historicalPricing')
})

const summaryFacts = computed(() => {
  const d = props.detail
  const outputRate = getDisplayOutputRate({ ...d, output_tokens: d.tokens?.output ?? d.output_tokens ?? 0 })
  return [
    {
      label: t('ui.totalCost'),
      value: pricingAvailable.value
        ? `$${(detailTotalCost(d) ?? 0).toFixed(6)}`
        : t(usageAvailable.value ? 'ui.unpriced' : 'ui.unavailable460b357'),
      class: pricingAvailable.value ? 'text-green-600 dark:text-green-400' : 'text-muted-foreground',
      attrs: { 'data-request-detail-total-cost': '' },
    },
    {
      label: t('ui.duration'),
      value: `${formatDurationMs(d.end_to_end_first_byte_time_ms ?? d.first_byte_time_ms)} / ${formatDurationMs(d.end_to_end_time_ms ?? d.response_time_ms)}`,
    },
    { label: t('ui.outputSpeed'), value: `${formatOutputRateValue(outputRate)}tps`, class: 'text-primary' },
  ]
})

const tierLabel = computed(() => formatServiceTierFact(props.serviceTier))
const pricingSnapshot = computed(() => resolveSettlementPricingSnapshot(props.detail))
const multiplier = computed(() => resolveProcessingTierPriceMultiplier(props.detail))
const processingTierLabel = computed(() => (
  tierLabel.value ?? formatServiceTierFact(pricingSnapshot.value?.billing_processing_tier) ?? '处理'
))

// Fast/Priority catalogs are materialized from Standard by the backend. Tier prices and
// itemized costs are shown at the Standard base; the multiplier appears once in the title.
function toBase<T extends number | null | undefined>(value: T): T {
  const m = multiplier.value
  return (m && value != null ? value / m : value) as T
}

const metadata = computed(() => asRecord(props.detail.metadata))
const billingSnapshot = computed(() => (
  asRecord(props.detail.settlement?.billing_snapshot) ?? asRecord(metadata.value?.billing_snapshot)
))
const resolvedVariables = computed(() => asRecord(billingSnapshot.value?.resolved_variables))
const resolvedDimensions = computed(() => asRecord(billingSnapshot.value?.resolved_dimensions))
const costBreakdown = computed(() => asRecord(billingSnapshot.value?.cost_breakdown))

type DetailPriceKey = 'input_price_per_1m' | 'output_price_per_1m' | 'cache_creation_price_per_1m' | 'cache_read_price_per_1m' | 'price_per_request'
type DetailCostKey = 'input_cost' | 'output_cost' | 'cache_read_cost' | 'image_output_cost'
const price = (key: DetailPriceKey) => getNestedNumber(resolvedVariables.value, key) ?? toNumber(props.detail[key])
const cost = (key: DetailCostKey) => getNestedNumber(costBreakdown.value, key) ?? toNumber(props.detail[key]) ?? 0

const pricePerRequest = computed(() => price('price_per_request') ?? 0)
const cacheReadPrice = computed(() => price('cache_read_price_per_1m'))
const requestCost = computed(() => (
  getNestedNumber(costBreakdown.value, 'request_cost')
  ?? (pricePerRequest.value > 0 ? toNumber(props.detail.request_cost) ?? 0 : 0)
))
const cacheCreationCost = computed(() => {
  const snapshotCost = sum(['uncategorized', 'ephemeral_5m', 'ephemeral_1h'].map(kind => (
    getNestedNumber(costBreakdown.value, `cache_creation_${kind}_cost`) ?? 0
  )))
  return snapshotCost > 0 ? snapshotCost : toNumber(props.detail.cache_creation_cost) ?? 0
})
const rawCosts = computed(() => [cost('input_cost'), cost('output_cost'), cacheCreationCost.value, cost('cache_read_cost')])

const inputTokens = computed(() => detailEffectiveInputTokens(props.detail))
const outputTokens = computed(() => props.detail.tokens?.output || props.detail.output_tokens || 0)
const cacheReadTokens = computed(() => props.detail.cache_read_input_tokens || 0)
const cache5mTokens = computed(() => detailCacheCreation5mTokens(props.detail) ?? 0)
const cache1hTokens = computed(() => detailCacheCreation1hTokens(props.detail) ?? 0)
const cacheCreationTokens = computed(() => getCacheCreationTokens({
  cache_creation_input_tokens: props.detail.cache_creation_input_tokens,
  cache_creation_ephemeral_5m_input_tokens: cache5mTokens.value,
  cache_creation_ephemeral_1h_input_tokens: cache1hTokens.value,
}))

const cacheCreationSummary = computed(() => {
  const [c5m, c1h, total] = [cache5mTokens.value, cache1hTokens.value, cacheCreationTokens.value]
  if (c5m <= 0 && c1h <= 0) return formatTokens(total)
  const rest = total - c5m - c1h
  return [
    c5m > 0 && `5min ${formatTokens(c5m)}`,
    c1h > 0 && `1h ${formatTokens(c1h)}`,
    rest > 0 && `其他 ${formatTokens(rest)}`,
  ].filter(Boolean).join(' + ')
})

const hasTokenCost = computed(() => (
  (props.detail.tokens?.input || props.detail.input_tokens || 0) + outputTokens.value
  + cacheCreationTokens.value + cacheReadTokens.value > 0
  || sum(rawCosts.value) > 0
))

const activeCacheTtl = computed(() => {
  const snapshotTtl = getNestedNumber(resolvedDimensions.value, 'cache_ttl_minutes')
  if (snapshotTtl !== null && snapshotTtl > 0) return Math.trunc(snapshotTtl)
  if (cache1hTokens.value > 0 && cache5mTokens.value === 0) return 60
  if (cache5mTokens.value > 0 && cache1hTokens.value === 0) return 5
  return null
})

const tiers = computed<PricingTierLike[]>(() => {
  const vars = resolvedVariables.value
  const ttlPricing = normalizeCacheTtlPricing(getNestedValue(billingSnapshot.value, 'tier_info', 'cache_ttl_pricing'))
  const fallbackTtlPricing: CacheTTLPriceEntry[] = ttlPricing.length > 0 ? ttlPricing : ([[5, '5m'], [60, '1h']] as const)
    .map(([ttl, kind]) => ({ ttl, price: getNestedNumber(vars, `cache_creation_ephemeral_${kind}_price_per_1m`) }))
    .filter(({ price }) => price !== null)
    .map(({ ttl, price }) => ({ ttl_minutes: ttl, cache_creation_price_per_1m: price, cache_read_price_per_1m: cacheReadPrice.value }))
  const source = (resolveSettlementPricingTiers(props.detail) as PricingTierLike[] | null) ?? [{
    up_to: null,
    input_price_per_1m: price('input_price_per_1m') ?? 0,
    output_price_per_1m: price('output_price_per_1m') ?? 0,
    cache_creation_price_per_1m: price('cache_creation_price_per_1m'),
    cache_read_price_per_1m: cacheReadPrice.value,
    cache_ttl_pricing: fallbackTtlPricing,
  }]
  return source.map(tier => ({
    ...tier,
    input_price_per_1m: toBase(tier.input_price_per_1m),
    output_price_per_1m: toBase(tier.output_price_per_1m),
    cache_creation_price_per_1m: toBase(tier.cache_creation_price_per_1m),
    cache_read_price_per_1m: toBase(tier.cache_read_price_per_1m),
    cache_ttl_pricing: Array.isArray(tier.cache_ttl_pricing)
      ? tier.cache_ttl_pricing.map(entry => ({
          ...entry,
          cache_creation_price_per_1m: toBase(entry.cache_creation_price_per_1m),
          cache_read_price_per_1m: toBase(entry.cache_read_price_per_1m),
        }))
      : tier.cache_ttl_pricing,
  }))
})

const tierIndex = computed(() => {
  const snapshotIndex = getNestedNumber(billingSnapshot.value, 'tier_index')
  return props.detail.tiered_pricing?.tier_index
    ?? (snapshotIndex !== null ? Math.max(0, Math.trunc(snapshotIndex)) : 0)
})

function tierPrices(tier: PricingTierLike) {
  const entry = hasTierCacheCreationSplitPricing(tier) ? findTierTtlEntry(tier, activeCacheTtl.value) : undefined
  const creation = toNumber(entry?.cache_creation_price_per_1m) ?? toNumber(tier.cache_creation_price_per_1m)
  const read = toNumber(findTierTtlEntry(tier, activeCacheTtl.value)?.cache_read_price_per_1m)
    ?? toNumber(tier.cache_read_price_per_1m) ?? cacheReadPrice.value
  return [
    { label: t('ui.enter'), price: tier.input_price_per_1m },
    { label: t('ui.outputfb04add'), price: tier.output_price_per_1m },
    { label: entry ? formatCacheTtlLabel(entry.ttl_minutes) : t('ui.cacheCreation'), price: creation },
    { label: t('ui.cacheRead1ded655'), price: read },
  ].filter((item, index) => index < 2 || item.price !== null)
}

const cacheSplitRows = computed(() => {
  const tier = tiers.value[tierIndex.value]
  return [
    { ttl: 5, label: t('ui.5MinuteCacheWrite'), tokens: cache5mTokens.value },
    { ttl: 60, label: t('ui.1HourCacheWrite'), tokens: cache1hTokens.value },
  ].filter(row => row.tokens > 0).map(row => ({
    ...row,
    price: toNumber(findTierTtlEntry(tier, row.ttl)?.cache_creation_price_per_1m)
      ?? toNumber(tier?.cache_creation_price_per_1m)
      ?? toNumber(props.detail.cache_creation_price_per_1m),
  }))
})

const costRows = computed(() => {
  const [input, output, creation, read] = rawCosts.value.map(toBase)
  return [
    { label: t('ui.enter'), tokens: inputTokens.value, cost: input },
    { label: t('ui.outputfb04add'), tokens: outputTokens.value, cost: output },
    { label: t(cacheSplitRows.value.length > 0 ? 'ui.totalCacheWrites' : 'ui.cacheCreation'), tokens: cacheCreationTokens.value, cost: creation },
    { label: t('ui.cacheRead1ded655'), tokens: cacheReadTokens.value, cost: read },
  ]
})

const image = computed(() => {
  const dims = resolvedDimensions.value
  const dimString = (key: string) => getNestedString(dims, key)
    ?? getNestedString(metadata.value, 'billing_dimensions', key)
    ?? getNestedString(metadata.value, 'dimensions', key)
  const count = getNestedNumber(dims, 'image_count')
    ?? getNestedNumber(metadata.value, 'billing_dimensions', 'image_count')
    ?? getNestedNumber(metadata.value, 'dimensions', 'image_count')
    ?? 0
  const imageCost = cost('image_output_cost')
  const [size, quality] = [dimString('image_size'), dimString('image_quality')]
  const bucket = getNestedString(dims, 'image_output_price_bucket')
  const mode = getNestedString(dims, 'image_output_pricing_mode')
  const matrix = mode ? mode === 'matrix' : getNestedValue(dims, 'image_output_matrix_enabled') === true
  const range = mode ? mode === 'pixel_tiers' : getNestedValue(dims, 'image_output_range_enabled') === true
  const enabled = getNestedValue(dims, 'image_output_pricing_enabled') === true
    || ['matrix', 'pixel_tiers', 'per_image'].includes(mode ?? '') || imageCost > 0
  const pixels = getNestedNumber(dims, 'image_pixels') ?? parseImageSizePixels(size)
  const priceKey = getNestedString(dims, 'image_price_key') || [size, quality].filter(Boolean).join(':')

  const parts = [
    bucket && bucket !== 'default' ? formatImagePriceBucket(bucket) : '',
    [size, quality].filter(Boolean).join(' / '),
    range && pixels !== null ? formatPixels(pixels) : '',
  ].filter(Boolean)
  let descriptor: string | null = parts.join(' · ') || (bucket === 'default' ? t('ui.defaultPrice') : null)
  if (matrix && priceKey) descriptor = priceKey

  return {
    visible: enabled && (count > 0 || imageCost > 0),
    count,
    cost: imageCost,
    pricePerImage: getNestedNumber(resolvedVariables.value, 'image_output_price_per_image'),
    format: dimString('image_output_format'),
    billingLabel: t(matrix ? 'ui.matrixPricing' : range ? 'ui.pixelRange' : 'ui.defaultPricing'),
    descriptor,
  }
})
</script>
