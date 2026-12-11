<template>
  <div class="flex items-center gap-1 shrink-0">
    <Badge
      v-if="routingKey.circuit_breaker_open"
      variant="destructive"
      :class="compact ? 'text-[9px] px-1 py-0 h-4 shrink-0 tabular-nums' : 'text-[10px] px-1.5 py-0 shrink-0 tabular-nums mr-2'"
    >
      {{ t('ui.circuitOpen') }}{{ probeCountdown }}
    </Badge>
    <div :class="compact ? 'w-8 h-1 bg-muted/80 rounded-full overflow-hidden' : 'w-10 h-1.5 bg-muted/80 rounded-full overflow-hidden'">
      <div
        class="h-full transition-all duration-300"
        :class="barColor"
        :style="{ width: `${(routingKey.health_score || 0) * 100}%` }"
      />
    </div>
    <span
      class="text-[10px] font-medium tabular-nums"
      :class="[textColor, compact ? '' : 'w-7 text-right']"
    >
      {{ ((routingKey.health_score || 0) * 100).toFixed(0) }}%
    </span>
    <Button
      v-if="!compact && needsRecovery"
      variant="ghost"
      size="icon"
      class="h-6 w-6 text-green-600 ml-2"
      :title="t('ui.refreshHealthStatus')"
      @click.stop="$emit('recover')"
    >
      <RefreshCw class="w-3 h-3" />
    </Button>
    <button
      v-else-if="compact && needsRecovery"
      class="p-0.5 rounded hover:bg-muted/50 text-green-600 shrink-0"
      :title="t('ui.refreshHealthStatus')"
      @click.stop="$emit('recover')"
    >
      <RefreshCw class="w-3 h-3" />
    </button>
  </div>
</template>

<script setup lang="ts">
import { computed } from 'vue'
import { RefreshCw } from 'lucide-vue-next'
import { useI18n } from '@/i18n'
import { Badge, Button } from '@/components/ui'
import type { RoutingKeyInfo } from '@/api/global-models'

const props = withDefaults(defineProps<{
  routingKey: RoutingKeyInfo
  probeCountdown?: string
  compact?: boolean
}>(), {
  probeCountdown: '',
  compact: false,
})

defineEmits<{ recover: [] }>()

const { t } = useI18n()

const score = computed(() => props.routingKey.health_score || 0)
const needsRecovery = computed(() =>
  props.routingKey.circuit_breaker_open || (props.routingKey.health_score ?? 1) < 0.5,
)
const barColor = computed(() => (
  score.value >= 0.8 ? 'bg-green-500 dark:bg-green-400'
    : score.value >= 0.5 ? 'bg-yellow-500 dark:bg-yellow-400'
      : 'bg-red-500 dark:bg-red-400'
))
const textColor = computed(() => (
  score.value >= 0.8 ? 'text-green-600 dark:text-green-400'
    : score.value >= 0.5 ? 'text-yellow-600 dark:text-yellow-400'
      : 'text-red-600 dark:text-red-400'
))
</script>
