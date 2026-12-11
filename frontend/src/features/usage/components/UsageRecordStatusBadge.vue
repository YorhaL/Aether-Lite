<template>
  <Badge
    v-if="!transportOnly && isUsageRecordFailed(record)"
    variant="destructive"
    :class="baseClass"
  >
    {{ t('ui.failed28384d7') }}
  </Badge>
  <Badge
    v-else-if="!transportOnly && displayStatus === 'pending'"
    variant="outline"
    class="animate-pulse border-muted-foreground/30 text-muted-foreground"
    :class="baseClass"
  >
    {{ compact ? t('ui.waiting251bc40') : t('ui.waiting') }}
  </Badge>
  <Badge
    v-else-if="!transportOnly && displayStatus === 'streaming'"
    variant="outline"
    class="animate-pulse border-primary/50 text-primary"
    :class="baseClass"
  >
    {{ compact ? t('ui.transfer') : t('ui.transferring') }}
  </Badge>
  <Badge
    v-else-if="!transportOnly && record.status === 'cancelled'"
    variant="outline"
    class="border-amber-500/50 text-amber-600 dark:text-amber-400"
    :class="baseClass"
  >
    {{ compact ? t('common.cancel') : t('ui.canceled') }}
  </Badge>
  <Badge
    v-else-if="isUsageWebSocket(record)"
    variant="outline"
    data-usage-transport="websocket"
    :title="formatUsageWebSocketTransportTitle(record)"
    class="border-sky-500/50 text-sky-600 dark:text-sky-400"
    :class="baseClass"
  >
    WS
  </Badge>
  <Badge
    v-else-if="streamSegments.hasConversion"
    :data-usage-transport="transportOnly ? 'http' : undefined"
    :variant="conversionVariant"
    :class="`${baseClass} ${compact ? 'gap-0.5' : 'inline-flex items-center gap-1'} ${conversionVariant === 'secondary' ? '' : 'border-border/60 text-muted-foreground'}`"
  >
    <span>{{ transportOnly ? `HTTP ${streamSegments.client}` : streamSegments.client }}</span>
    <span class="opacity-60">→</span>
    <span>{{ transportOnly ? `HTTP ${streamSegments.upstream}` : streamSegments.upstream }}</span>
  </Badge>
  <Badge
    v-else
    :data-usage-transport="transportOnly ? 'http' : undefined"
    :variant="singleVariant"
    :class="`${baseClass} ${singleVariant === 'secondary' ? '' : 'border-border/60 text-muted-foreground'}`"
  >
    {{ transportOnly ? `HTTP ${streamLabel}` : streamLabel }}
  </Badge>
</template>

<script setup lang="ts">
import { computed } from 'vue'
import { useI18n } from '@/i18n'
import { Badge } from '@/components/ui'
import { useDarkMode } from '@/composables/useDarkMode'
import type { RequestDetail } from '@/api/dashboard'
import type { UsageRecord } from '../types'
import {
  formatUsageStreamLabel,
  isUsageRecordFailed,
  isUsageUpstreamStream,
  isUsageWebSocket,
  resolveDisplayRequestStatus,
  resolveUsageStreamLabelSegments,
} from '../utils/status'
import { formatUsageWebSocketTransportTitle } from '../utils/websocketTransport'

const props = withDefaults(defineProps<{
  record: UsageRecord | RequestDetail
  compact?: boolean
  transportOnly?: boolean
}>(), {
  compact: false,
  transportOnly: false,
})

const { t } = useI18n()
const { isDark } = useDarkMode()

const displayStatus = computed(() => resolveDisplayRequestStatus(props.record))
const streamSegments = computed(() => resolveUsageStreamLabelSegments(props.record))
const streamLabel = computed(() => formatUsageStreamLabel(props.record))

function streamBadgeVariant(isStream: boolean): 'secondary' | 'outline' {
  return isDark.value ? (isStream ? 'outline' : 'secondary') : (isStream ? 'secondary' : 'outline')
}

const conversionVariant = computed(() => streamBadgeVariant(streamSegments.value.client === '流式'))
const singleVariant = computed(() => streamBadgeVariant(isUsageUpstreamStream(props.record)))

const baseClass = computed(() => {
  if (props.transportOnly) return 'text-xs'
  if (props.compact) return 'whitespace-nowrap text-[10px] px-1.5 h-4 leading-4 inline-flex items-center flex-shrink-0'
  return 'whitespace-nowrap'
})
</script>
