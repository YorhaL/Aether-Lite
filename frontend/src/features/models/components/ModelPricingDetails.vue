<template>
  <div class="space-y-3">
    <h4 class="font-semibold text-sm">
      {{ title }}
    </h4>

    <ProcessingTierPricingSummary :pricing="pricing" />

    <!-- 图片输出计费 -->
    <div
      v-if="showImagePricing && hasImagePricing"
      class="space-y-2"
    >
      <div class="flex items-center justify-between gap-3 text-sm text-muted-foreground">
        <div class="flex items-center gap-2">
          <span>{{ t('ui.imageOutputPricing') }}</span>
          <Badge
            v-if="imagePricingEntries.length > 0"
            variant="outline"
            class="text-[10px] h-5 px-1.5"
          >
            {{ t('ui.matrix') }}
          </Badge>
          <Badge
            v-if="imagePriceRangeEntries.length > 0"
            variant="outline"
            class="text-[10px] h-5 px-1.5"
          >
            {{ t('ui.range') }}
          </Badge>
        </div>
        <span
          v-if="imageOutputDefaultPrice !== null"
          class="text-xs font-mono"
        >{{ t('ui.default') }}{{ imageOutputDefaultPrice.toFixed(6) }}{{ t('ui.imagef4878ca') }}</span>
      </div>
      <div
        v-for="table in imageTables"
        :key="table.key"
        class="border rounded-lg overflow-hidden"
      >
        <Table>
          <TableHeader>
            <TableRow class="bg-muted/30">
              <TableHead class="text-xs h-9">
                {{ table.firstHeader }}
              </TableHead>
              <TableHead
                v-for="quality in IMAGE_OUTPUT_QUALITIES"
                :key="quality"
                class="text-xs h-9 text-right"
              >
                {{ quality }}
              </TableHead>
            </TableRow>
          </TableHeader>
          <TableBody>
            <TableRow
              v-for="row in table.rows"
              :key="row.key"
              class="text-xs"
            >
              <TableCell class="py-2 font-mono">
                {{ row.label }}
              </TableCell>
              <TableCell
                v-for="quality in IMAGE_OUTPUT_QUALITIES"
                :key="`${row.key}-${quality}`"
                class="py-2 text-right font-mono"
              >
                {{ formatImagePrice(row.prices[quality]) }}
              </TableCell>
            </TableRow>
          </TableBody>
        </Table>
      </div>
    </div>

    <!-- 单阶梯（固定价格）展示 -->
    <div
      v-if="getTierCount(pricing) <= 1"
      class="space-y-3"
    >
      <div class="grid grid-cols-2 gap-3">
        <div
          v-for="card in singleTierCards"
          :key="card.key"
          class="p-3 rounded-lg border"
        >
          <Label class="text-xs text-muted-foreground">{{ card.label }}</Label>
          <p :class="card.valueClass">
            {{ card.value }}
          </p>
        </div>
      </div>
      <div
        v-if="first1hCachePrice !== '-'"
        class="flex items-center gap-3 p-3 rounded-lg border bg-muted/20"
      >
        <Label class="text-xs text-muted-foreground whitespace-nowrap">
          {{ detailedCacheLabels ? t('ui.1HourCacheWrited3ac130') : t('ui.1hCache') }}
        </Label>
        <span class="text-sm font-mono">{{ first1hCachePrice }}</span>
      </div>
    </div>

    <!-- 多阶梯计费展示 -->
    <div
      v-else
      class="space-y-3"
    >
      <div class="flex items-center gap-2 text-sm text-muted-foreground">
        <Layers class="w-4 h-4" />
        <span>{{ t('ui.tieredPricing5233988') }}{{ getTierCount(pricing) }} {{ t('ui.tiers') }}</span>
      </div>

      <div class="border rounded-lg overflow-hidden">
        <Table>
          <TableHeader>
            <TableRow class="bg-muted/30">
              <TableHead class="text-xs h-9">
                {{ t('ui.tier') }}
              </TableHead>
              <TableHead class="text-xs h-9 text-right">
                {{ t('ui.inputM') }}
              </TableHead>
              <TableHead class="text-xs h-9 text-right">
                {{ t('ui.outputM') }}
              </TableHead>
              <TableHead class="text-xs h-9 text-right">
                {{ t('ui.cacheCreation') }}
              </TableHead>
              <TableHead class="text-xs h-9 text-right">
                {{ t('ui.cacheRead1ded655') }}
              </TableHead>
              <TableHead class="text-xs h-9 text-right">
                {{ t('ui.1hCache') }}
              </TableHead>
            </TableRow>
          </TableHeader>
          <TableBody>
            <TableRow
              v-for="(tier, index) in tiers"
              :key="index"
              class="text-xs"
            >
              <TableCell class="py-2">
                <span
                  v-if="tier.up_to === null"
                  class="text-muted-foreground"
                >
                  {{ index === 0 ? t('ui.all') : `> ${formatTierLimit(tiers[index - 1]?.up_to)}` }}
                </span>
                <span v-else>
                  {{ index === 0 ? '0' : formatTierLimit(tiers[index - 1]?.up_to) }} - {{ formatTierLimit(tier.up_to) }}
                </span>
              </TableCell>
              <TableCell class="py-2 text-right font-mono">
                ${{ tier.input_price_per_1m?.toFixed(2) || '0.00' }}
              </TableCell>
              <TableCell class="py-2 text-right font-mono">
                ${{ tier.output_price_per_1m?.toFixed(2) || '0.00' }}
              </TableCell>
              <TableCell class="py-2 text-right font-mono text-muted-foreground">
                {{ tier.cache_creation_price_per_1m != null ? `$${tier.cache_creation_price_per_1m.toFixed(2)}` : '-' }}
              </TableCell>
              <TableCell class="py-2 text-right font-mono text-muted-foreground">
                {{ tier.cache_read_price_per_1m != null ? `$${tier.cache_read_price_per_1m.toFixed(2)}` : '-' }}
              </TableCell>
              <TableCell class="py-2 text-right font-mono text-muted-foreground">
                {{ get1hCachePrice(tier) }}
              </TableCell>
            </TableRow>
          </TableBody>
        </Table>
      </div>
    </div>

    <!-- 按次计费 -->
    <div
      v-if="pricePerRequest && pricePerRequest > 0"
      class="flex items-center gap-3 p-3 rounded-lg border bg-muted/20"
    >
      <Label class="text-xs text-muted-foreground whitespace-nowrap">{{ t('ui.perRequestBilling') }}</Label>
      <span class="text-sm font-mono">${{ pricePerRequest.toFixed(3) }}{{ t('ui.requestad9c0d7') }}</span>
    </div>
  </div>
</template>

<script setup lang="ts">
import { computed } from 'vue'
import { Layers } from 'lucide-vue-next'
import { useI18n } from '@/i18n'
import { Badge, Label, Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui'
import ProcessingTierPricingSummary from './ProcessingTierPricingSummary.vue'
import { sortResolutionEntries } from '@/utils/form'
import { formatCompactNumber } from '@/utils/format'
import type { TieredPricingConfig } from '@/api/endpoints/types'
import {
  formatImageSize,
  formatTierLimit,
  get1hCachePrice,
  getFirst1hCachePrice,
  getFirstTierPrice,
  getTierCount,
} from '../utils/pricingDisplay'

const props = withDefaults(defineProps<{
  title: string
  pricing: TieredPricingConfig | null | undefined
  pricePerRequest?: number | null
  showImagePricing?: boolean
  detailedCacheLabels?: boolean
}>(), {
  pricePerRequest: null,
  showImagePricing: false,
  detailedCacheLabels: false,
})

const { t } = useI18n()

const IMAGE_OUTPUT_QUALITIES = ['low', 'medium', 'high'] as const
type ImageQuality = typeof IMAGE_OUTPUT_QUALITIES[number]

const tiers = computed(() => props.pricing?.tiers || [])
const first1hCachePrice = computed(() => getFirst1hCachePrice(props.pricing))

const singleTierCards = computed(() => [
  {
    key: 'input',
    label: t('ui.inputPriceM'),
    value: getFirstTierPrice(props.pricing, 'input_price_per_1m'),
    valueClass: 'text-lg font-semibold mt-1',
  },
  {
    key: 'output',
    label: t('ui.outputPriceM'),
    value: getFirstTierPrice(props.pricing, 'output_price_per_1m'),
    valueClass: 'text-lg font-semibold mt-1',
  },
  {
    key: 'cache_write',
    label: props.detailedCacheLabels && first1hCachePrice.value !== '-'
      ? t('ui.5MinuteCacheWriteM')
      : t('ui.cacheWriteM'),
    value: getFirstTierPrice(props.pricing, 'cache_creation_price_per_1m'),
    valueClass: 'text-sm font-mono mt-1',
  },
  {
    key: 'cache_read',
    label: t('ui.cacheReadM'),
    value: getFirstTierPrice(props.pricing, 'cache_read_price_per_1m'),
    valueClass: 'text-sm font-mono mt-1',
  },
])

function toFiniteNumber(value: unknown): number | null {
  return typeof value === 'number' && Number.isFinite(value) ? value : null
}

function normalizeImageQualityPrices(value: unknown): Record<ImageQuality, number | null> {
  const object = value && typeof value === 'object' ? value as Record<string, unknown> : {}
  return {
    low: toFiniteNumber(object.low),
    medium: toFiniteNumber(object.medium),
    high: toFiniteNumber(object.high),
  }
}

const imageOutputDefaultPrice = computed(() => toFiniteNumber(props.pricing?.image_output_price_default))

const imagePricingEntries = computed(() => {
  const prices = props.pricing?.image_output_prices
  if (!prices || typeof prices !== 'object') return []
  return sortResolutionEntries(Object.entries(prices))
    .map(([size, qualityPrices]) => ({
      key: size,
      label: formatImageSize(size),
      prices: normalizeImageQualityPrices(qualityPrices),
    }))
    .filter(entry => Object.values(entry.prices).some(price => price !== null))
})

const imagePriceRangeEntries = computed(() => {
  const ranges = props.pricing?.image_output_price_ranges
  if (!Array.isArray(ranges)) return []
  return ranges
    .map((range, index) => {
      const object = range && typeof range === 'object' ? range as Record<string, unknown> : {}
      const rawPrices = object.prices && typeof object.prices === 'object' ? object.prices : object
      const upToPixels = toFiniteNumber(object.up_to_pixels)
      return {
        key: `${object.up_to_pixels ?? 'unbounded'}-${index}`,
        label: upToPixels === null ? t('ui.unlimited') : `<= ${formatCompactNumber(upToPixels)} px`,
        prices: normalizeImageQualityPrices(rawPrices),
      }
    })
    .filter(entry => Object.values(entry.prices).some(price => price !== null))
})

const imageTables = computed(() => [
  ...(imagePricingEntries.value.length > 0
    ? [{ key: 'matrix', firstHeader: t('ui.resolution'), rows: imagePricingEntries.value }]
    : []),
  ...(imagePriceRangeEntries.value.length > 0
    ? [{ key: 'range', firstHeader: t('ui.maxPixels'), rows: imagePriceRangeEntries.value }]
    : []),
])

const hasImagePricing = computed(() =>
  imageOutputDefaultPrice.value !== null || imageTables.value.length > 0,
)

function formatImagePrice(value: number | null): string {
  return value === null ? '-' : `$${value.toFixed(6)}`
}
</script>
