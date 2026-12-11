<template>
  <div
    class="flex min-w-0 max-w-full flex-col gap-0.5 items-start"
    :class="{ 'w-full': stacked && stackFullWidth }"
    :data-usage-model-layout="layout"
    :data-request-detail-model-layout="isDetail ? layout : undefined"
  >
    <div
      class="flex min-w-0 max-w-full flex-wrap items-center gap-1"
      :class="modelRowClass"
    >
      <span
        class="min-w-0 truncate"
        :class="modelClass"
        data-usage-model-source
      >{{ record.model }}</span>
      <div
        v-if="mappingModel || responseModel"
        class="order-last basis-full flex min-w-0 flex-wrap items-center gap-x-2 gap-y-0.5 text-muted-foreground"
        data-usage-model-facts
      >
        <span
          v-if="mappingModel"
          class="min-w-0 break-all whitespace-normal"
          data-usage-model-mapping
        ><span class="mr-1 text-[10px] text-muted-foreground/70">{{ t('ui.mappedModel') }}</span>{{ mappingModel }}</span>
        <span
          v-if="responseModel"
          class="min-w-0 break-all whitespace-normal"
          data-usage-model-response
        ><span class="mr-1 text-[10px] text-muted-foreground/70">{{ t('ui.responseModel') }}</span>{{ responseModel }}</span>
      </div>
      <ModelBadges v-if="!stacked" />
    </div>
    <div
      v-if="stacked"
      class="flex min-w-0 max-w-full flex-wrap items-center gap-1"
      data-usage-model-badges-row
      :data-request-detail-model-badges-row="isDetail ? '' : undefined"
    >
      <ModelBadges />
    </div>
  </div>
</template>

<script setup lang="ts">
import { computed, h } from 'vue'
import { useI18n } from '@/i18n'
import { Badge } from '@/components/ui'
import { isCyberPolicyError } from '../utils/cyberError'
import { formatServiceTierFact } from '../utils/service-tier'

type ModelBadge = { key: string, label: string, variant: 'outline' | 'outline-transparent', className: string, title: string, ariaLabel?: string }

/** Request model plus the mapped/response models and request facts as badges. */
const props = withDefaults(defineProps<{
  record: {
    model: string
    target_model?: string | null
    response_model?: string | null
    request_type?: string | null
    requested_reasoning_effort?: string | null
    reasoning_effort?: string | null
    service_tier?: string | null
    reasoning_tokens?: number
    error_message?: string | null
  }
  modelClass?: string
  modelRowClass?: string
  context?: 'usage' | 'detail'
  /** Cyber Policy verdict resolved by the caller; derived from the error message when null. */
  cyber?: boolean | null
  stackFullWidth?: boolean
}>(), {
  modelClass: '',
  modelRowClass: '',
  context: 'usage',
  cyber: null,
  stackFullWidth: false,
})

const { t } = useI18n()

const trimmed = (value: string | null | undefined) => value?.trim() || null
const differentModel = (value: string | null | undefined) => {
  const model = trimmed(value)
  return model && model !== trimmed(props.record.model) ? model : null
}

const isDetail = computed(() => props.context === 'detail')
const mappingModel = computed(() => differentModel(props.record.target_model))
const responseModel = computed(() => differentModel(props.record.response_model))

const badges = computed<ModelBadge[]>(() => {
  const { record } = props
  const result: ModelBadge[] = []
  if (trimmed(record.request_type)?.toLowerCase() === 'compact') {
    result.push({ key: 'compact', label: t('ui.sessionCompaction'), variant: 'outline', className: 'border-sky-500/30 bg-sky-500/5 text-sky-700 dark:text-sky-300', title: t('ui.sessionCompaction'), ariaLabel: '会话压缩' })
  }
  const requested = trimmed(record.requested_reasoning_effort)
  const actual = trimmed(record.reasoning_effort)
  const reasoning = requested && actual && requested.toLowerCase() !== actual.toLowerCase() ? `${requested} -> ${actual}` : actual ?? requested
  if (reasoning) {
    result.push({ key: 'reasoning', label: reasoning, variant: 'outline', className: 'border-primary/30 bg-primary/5 text-primary', title: `Reasoning: ${reasoning}` })
  }
  const tier = formatServiceTierFact(record.service_tier)
  if (tier && !['auto', 'default', 'standard'].includes(tier.toLowerCase())) {
    result.push({
      key: tier === 'Fast' ? 'fast' : 'service-tier',
      label: tier,
      variant: 'outline-transparent',
      className: 'text-blue-500 dark:text-blue-300',
      title: `上游请求档位：${tier}\n计费档位：${tier}`,
      ariaLabel: `上游请求档位：${tier}，计费档位：${tier}`,
    })
  }
  if (props.cyber ?? isCyberPolicyError(record.error_message)) {
    result.push({ key: 'cyber', label: 'Cyber', variant: 'outline', className: 'border-primary/30 bg-primary/5 text-rose-500 dark:text-rose-300', title: t('ui.rejectedByUpstreamCyberPolicy'), ariaLabel: '上游 Cyber Policy 拒绝' })
  }
  const reasoningTokens = record.reasoning_tokens ?? 0
  if (reasoningTokens > 0) {
    const compact = reasoningTokens < 1000 ? `${reasoningTokens}` : `${(reasoningTokens / 1000).toFixed(reasoningTokens >= 10000 ? 0 : 1)}K`
    result.push({ key: 'reasoning_tokens', label: `推理 ${compact} Tokens`, variant: 'outline-transparent', className: 'text-muted-foreground', title: `推理 Token 数：${reasoningTokens}` })
  }
  return result
})

// Three or more badges get their own row unless mapping facts already take the second line.
const stacked = computed(() => !mappingModel.value && !responseModel.value && badges.value.length >= 3)
const layout = computed(() => (stacked.value ? 'stacked' : 'inline'))

const ModelBadges = () => badges.value.map(badge => h(Badge, {
  key: badge.key,
  'data-usage-model-badge': badge.key,
  'data-request-detail-model-badge': isDetail.value ? badge.key : undefined,
  variant: badge.variant,
  class: `h-4 max-w-full shrink-0 truncate rounded-full px-1.5 text-[10px] leading-4 ${badge.className}`,
  title: badge.title,
  'aria-label': badge.ariaLabel ?? badge.title,
}, () => badge.label))
</script>
