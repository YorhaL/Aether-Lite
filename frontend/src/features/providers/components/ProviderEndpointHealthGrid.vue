<template>
  <div
    v-if="rows.length"
    class="grid grid-cols-3"
    :class="compact ? 'gap-x-3 gap-y-2 max-w-[240px]' : 'gap-x-2 gap-y-1.5 max-w-[205px]'"
  >
    <div
      v-for="row in rows"
      :key="row.format"
      class="flex flex-col"
      :class="compact ? 'gap-1.5' : 'gap-1'"
      :title="row.tooltip"
    >
      <div
        class="flex items-center justify-between text-[10px] leading-none font-medium text-muted-foreground/80"
        :class="{ 'gap-1 whitespace-nowrap tabular-nums': !compact }"
      >
        <span>{{ row.short }}</span>
        <span>{{ row.score === null ? '-' : `${row.percent}%` }}</span>
      </div>
      <div class="h-1.5 w-full bg-border dark:bg-border/80 rounded-full overflow-hidden">
        <div
          class="h-full rounded-full transition-all duration-300"
          :class="row.color"
          :style="{ width: row.score === null ? '100%' : `${Math.max(row.score * 100, 5)}%` }"
        />
      </div>
    </div>
  </div>
  <span
    v-else-if="showEmpty"
    class="text-xs text-muted-foreground/50"
  >{{ t('ui.noEndpoints') }}</span>
</template>

<script setup lang="ts">
import { computed } from 'vue'
import { formatApiFormatShort, type EndpointHealthDetail } from '@/api/endpoints'
import { compareApiFormats, formatApiFormat } from '@/api/endpoints/types/api-format'
import { useI18n } from '@/i18n'

const props = defineProps<{ endpoints?: EndpointHealthDetail[] | null; compact?: boolean; showEmpty?: boolean }>()
const { t } = useI18n()

// Unavailable endpoints show no score (gray) even when the backend defaults it to 1.
const rows = computed(() => [...props.endpoints ?? []]
  .sort((a, b) => compareApiFormats(a.api_format, b.api_format))
  .map((endpoint) => {
    const status = endpoint.is_active === false ? 'disabled'
      : (endpoint.active_keys ?? 0) > 0 ? null
        : (endpoint.total_keys ?? 0) > 0 ? 'keysDisabled' : 'noKeys'
    const raw = endpoint.health_score
    const score = !status && typeof raw === 'number' && Number.isFinite(raw) ? Math.min(1, Math.max(0, raw)) : null
    const percent = score === null ? '' : (score * 100).toFixed(0)
    const message = status ? t(`feedback.endpoint.${status}`)
      : score === null ? t('feedback.endpoint.unknownHealth') : t('feedback.endpoint.health', { value: percent })
    return {
      format: endpoint.api_format,
      short: formatApiFormatShort(endpoint.api_format),
      tooltip: `${formatApiFormat(endpoint.api_format)}: ${message}`,
      score,
      percent,
      color: score === null ? 'bg-muted-foreground/40' : score >= 0.8 ? 'bg-green-500' : score >= 0.5 ? 'bg-amber-500' : 'bg-red-500',
    }
  }))
</script>
