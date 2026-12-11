<template>
  <div
    class="flex flex-col items-end gap-0.5"
    :class="compact ? 'text-[10px]' : 'text-xs'"
  >
    <template v-if="record.usage_available !== false && record.usage_pricing_available !== false">
      <span
        data-usage-cost="base"
        class="text-primary"
        :class="compact ? 'text-sm font-semibold leading-5' : 'font-medium'"
      >{{ formatCurrency(record.cost || 0) }}</span>
      <span
        v-if="billing.cost !== null"
        data-usage-cost="routing-group"
        class="whitespace-nowrap text-muted-foreground"
        :title="t('ui.actualCharge')"
      >{{ formatCurrency(billing.cost) }}</span>
      <span
        v-if="showKeyCost"
        data-usage-cost="provider-key"
        class="text-muted-foreground"
        :title="t('ui.providerKeyCostKeyMultiplierValue', { value: record.rate_multiplier ?? 1 })"
      >{{ formatCurrency(record.actual_cost ?? 0) }}</span>
    </template>
    <span
      v-else
      :data-usage-unavailable="record.usage_available === false ? 'cost' : undefined"
      :data-usage-unpriced="record.usage_available === false ? undefined : 'cost'"
      class="text-muted-foreground"
      :class="{ 'text-sm font-medium leading-5': compact }"
      :title="record.usage_available === false ? t('ui.theUpstreamDidNotProvideVerifiableTokenOrCostUsage') : t('ui.tokenUsageIsVerifiedButTheCurrentPricingRulesDo')"
    >{{ record.usage_available === false ? t('ui.unavailable460b357') : t('ui.unpriced') }}</span>
  </div>
</template>

<script setup lang="ts">
import { computed } from 'vue'
import { useI18n } from '@/i18n'
import { formatCurrency } from '@/utils/format'
import type { UsageRecord } from '../types'
import { resolveUsageBilling } from '../utils/usageBilling'

/** Base cost, the routing-group charge and (admins only) the provider Key cost. */
const props = defineProps<{
  record: UsageRecord
  showActualCost: boolean
  compact?: boolean
}>()

const { t } = useI18n()

const billing = computed(() => resolveUsageBilling(props.record))
// The provider Key cost only matters to admins when its multiplier differs from 1.
const showKeyCost = computed(() => {
  const { actual_cost: keyCost, rate_multiplier: multiplier } = props.record
  return props.showActualCost && Number.isFinite(keyCost) && multiplier != null && Number.isFinite(multiplier) && multiplier >= 0 && multiplier !== 1
})
</script>
