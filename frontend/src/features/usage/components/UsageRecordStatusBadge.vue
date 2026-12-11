<template>
  <Badge
    v-if="lifecycle"
    :variant="lifecycle.variant"
    :class="`${baseClass} ${lifecycle.class}`"
  >
    {{ lifecycle.label }}
  </Badge>
  <Badge
    v-else-if="record.is_websocket"
    variant="outline"
    data-usage-transport="websocket"
    :title="webSocketTitle"
    class="border-sky-500/50 text-sky-600 dark:text-sky-400"
    :class="baseClass"
  >
    WS
  </Badge>
  <Badge
    v-else
    :data-usage-transport="transportOnly ? 'http' : undefined"
    :variant="variant"
    :class="transportClass"
  >
    <template v-if="segments.hasConversion">
      <span>{{ prefix }}{{ segments.client }}</span>
      <span class="opacity-60">→</span>
      <span>{{ prefix }}{{ segments.upstream }}</span>
    </template>
    <template v-else>
      {{ prefix }}{{ segments.client }}
    </template>
  </Badge>
</template>

<script setup lang="ts">
import { computed } from 'vue'
import { useI18n } from '@/i18n'
import { Badge } from '@/components/ui'
import { useDarkMode } from '@/composables/useDarkMode'
import type { RequestDetail } from '@/api/dashboard'
import type { UsageRecord } from '../types'
import { isUsageRecordFailed, resolveDisplayRequestStatus, resolveUsageStreamLabelSegments } from '../utils/status'

/** Lifecycle badge while a request is active, failed or cancelled; otherwise its transport. */
const props = defineProps<{
  record: UsageRecord | RequestDetail
  compact?: boolean
  /** Only the transport (HTTP standard/stream or WebSocket), as in the request detail header. */
  transportOnly?: boolean
}>()

const { t } = useI18n()
const { isDark } = useDarkMode()

const WEBSOCKET_TITLES: Record<string, string> = {
  responses: 'OpenAI Responses WebSocket',
  codex_live_direct: 'OpenAI Live 直连 WebSocket',
  codex_live_sideband: 'OpenAI Live Sideband WebSocket',
  openai_realtime: 'OpenAI Realtime WebSocket',
  realtime: 'OpenAI Realtime WebSocket',
}

const LIFECYCLE_BADGES = {
  failed: { variant: 'destructive', labels: ['ui.failed28384d7', 'ui.failed28384d7'], class: '' },
  pending: { variant: 'outline', labels: ['ui.waiting', 'ui.waiting251bc40'], class: 'animate-pulse border-muted-foreground/30 text-muted-foreground' },
  streaming: { variant: 'outline', labels: ['ui.transferring', 'ui.transfer'], class: 'animate-pulse border-primary/50 text-primary' },
  cancelled: { variant: 'outline', labels: ['ui.canceled', 'common.cancel'], class: 'border-amber-500/50 text-amber-600 dark:text-amber-400' },
} as const

function lifecycleKey(): keyof typeof LIFECYCLE_BADGES | null {
  if (isUsageRecordFailed(props.record)) return 'failed'
  const status = resolveDisplayRequestStatus(props.record)
  if (status === 'pending' || status === 'streaming') return status
  return props.record.status === 'cancelled' ? 'cancelled' : null
}

const lifecycle = computed(() => {
  const key = props.transportOnly ? null : lifecycleKey()
  if (!key) return null
  const badge = LIFECYCLE_BADGES[key]
  return { ...badge, label: t(badge.labels[props.compact ? 1 : 0]) }
})

const webSocketTitle = computed(() => {
  const transport = props.record.websocket_transport?.trim().toLowerCase() ?? ''
  return WEBSOCKET_TITLES[transport] ?? (transport ? `WebSocket transport: ${transport}` : 'WebSocket')
})
const segments = computed(() => resolveUsageStreamLabelSegments(props.record))
const prefix = computed(() => (props.transportOnly ? 'HTTP ' : ''))
// Streams are emphasised in light mode and de-emphasised in dark mode.
const variant = computed(() => ((segments.value.client === '流式') !== isDark.value ? 'secondary' : 'outline'))
const transportClass = computed(() => [
  baseClass.value,
  variant.value === 'outline' ? 'border-border/60 text-muted-foreground' : '',
  segments.value.hasConversion ? (props.compact ? 'gap-0.5' : 'inline-flex items-center gap-1') : '',
].join(' '))
const baseClass = computed(() => {
  if (props.transportOnly) return 'text-xs'
  return props.compact ? 'whitespace-nowrap text-[10px] px-1.5 h-4 leading-4 inline-flex items-center flex-shrink-0' : 'whitespace-nowrap'
})
</script>
