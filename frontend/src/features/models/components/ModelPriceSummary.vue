<script setup lang="ts">
import { computed } from 'vue'
import { useI18n } from '@/i18n'
import type { TieredPricingConfig } from '@/api/endpoints/types'
import { getFirstTierPriceNumber, hasTieredPricing } from '@/features/models/utils/pricingDisplay'

const props = withDefaults(
  defineProps<{
    tieredPricing?: TieredPricingConfig | null
    pricePerRequest?: number | null
    compact?: boolean
    compactLabeled?: boolean
  }>(),
  {
    tieredPricing: null,
    pricePerRequest: null,
    compact: false,
    compactLabeled: false,
  }
)

const { t } = useI18n()

const inputPrice = computed(() => getFirstTierPriceNumber(props.tieredPricing, 'input'))
const outputPrice = computed(() => getFirstTierPriceNumber(props.tieredPricing, 'output'))
const hasTokenPrice = computed(() => Boolean(inputPrice.value || outputPrice.value))
const isTiered = computed(() => hasTieredPricing(props.tieredPricing))
const hasRequestPrice = computed(() => Boolean(props.pricePerRequest && props.pricePerRequest > 0))
</script>

<template>
  <span
    v-if="compact && hasTokenPrice"
    class="font-mono"
  >
    <template v-if="compactLabeled">
      In: ${{ inputPrice?.toFixed(2) || '-' }} / Out: ${{ outputPrice?.toFixed(2) || '-' }}
    </template>
    <template v-else>
      ${{ inputPrice?.toFixed(2) || '-' }}/${{ outputPrice?.toFixed(2) || '-' }}
    </template>
  </span>
  <div
    v-else-if="!compact"
    class="text-xs space-y-0.5"
  >
    <div v-if="hasTokenPrice">
      <span class="text-muted-foreground">In:</span>
      <span class="font-mono ml-1">{{ inputPrice?.toFixed(2) || '-' }}</span>
      <span class="text-muted-foreground mx-1">/</span>
      <span class="text-muted-foreground">Out:</span>
      <span class="font-mono ml-1">{{ outputPrice?.toFixed(2) || '-' }}</span>
      <span
        v-if="isTiered"
        class="ml-1 text-muted-foreground"
        :title="t('ui.tieredPricing')"
      >{{ t('ui.tiered') }}</span>
    </div>
    <div v-if="hasRequestPrice">
      <span class="text-muted-foreground">{{ t('ui.perRequest5b310fa') }}</span>
      <span class="font-mono ml-1">${{ pricePerRequest?.toFixed(3) }}{{ t('ui.requestad9c0d7') }}</span>
    </div>
    <div
      v-if="!hasTokenPrice && !hasRequestPrice"
      class="text-muted-foreground"
    >
      -
    </div>
  </div>
</template>
