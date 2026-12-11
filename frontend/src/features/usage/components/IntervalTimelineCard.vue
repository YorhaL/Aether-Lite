<template>
  <Card class="p-4">
    <div class="flex items-center justify-between mb-3">
      <p class="text-sm font-semibold">
        {{ title }}
      </p>
      <div
        v-if="groups.length > 0"
        class="flex items-center gap-2 flex-wrap justify-end text-[11px]"
      >
        <div
          v-for="group in groups.slice(0, MAX_LEGEND_ITEMS)"
          :key="group.id"
          class="flex items-center gap-1"
        >
          <div
            class="w-2.5 h-2.5 rounded-full"
            :style="{ backgroundColor: group.color }"
          />
          <span class="text-muted-foreground">{{ group.name }}</span>
        </div>
        <span
          v-if="groups.length > MAX_LEGEND_ITEMS"
          class="text-muted-foreground"
        >
          +{{ groups.length - MAX_LEGEND_ITEMS }} {{ t('site.home.section.more') }} </span>
      </div>
    </div>
    <p
      v-if="truncatedHint"
      class="text-[11px] text-muted-foreground mb-2"
    >
      {{ truncatedHint }}
    </p>
    <div
      v-if="timelineData?.points?.length && !loading"
      class="h-[160px]"
    >
      <ScatterChart
        :data="chartData"
        :options="chartOptions"
      />
    </div>
    <div
      v-else
      class="h-[160px] flex items-center justify-center text-sm text-muted-foreground"
    >
      {{ loading ? 'Loading...' : t('ui.noRequestIntervalData') }}
    </div>
  </Card>
</template>

<script setup lang="ts">
import { computed, ref, onMounted } from 'vue'
import { computedAsync, useIntervalFn } from '@vueuse/core'
import type { ChartOptions } from 'chart.js'
import { useI18n } from '@/i18n'
import { Card } from '@/components/ui'
import ScatterChart from '@/components/charts/ScatterChart.vue'
import type { TimeScatterChartData } from '@/components/charts/types'
import { cacheAnalysisApi, type IntervalTimelineResponse } from '@/api/cache'
import { meApi } from '@/api/me'
import { log } from '@/utils/logger'

const props = withDefaults(defineProps<{
  title: string
  isAdmin: boolean
  hours?: number
  refreshIntervalMs?: number
  /** Preloaded timeline; when given, the card never fetches. */
  data?: IntervalTimelineResponse | null
}>(), {
  hours: 24,
  refreshIntervalMs: 30000,
  data: undefined,
})

const { t } = useI18n()

const MAX_LEGEND_ITEMS = 6
const DEFAULT_PRIMARY_RGB = '201, 100, 66'
// Distinguishes users (admin) or models (user) when the window has more than one.
const COLORS = [
  'rgba(59, 130, 246, 0.7)', 'rgba(236, 72, 153, 0.7)', 'rgba(34, 197, 94, 0.7)', 'rgba(249, 115, 22, 0.7)',
  'rgba(168, 85, 247, 0.7)', 'rgba(234, 179, 8, 0.7)', 'rgba(14, 165, 233, 0.7)', 'rgba(239, 68, 68, 0.7)',
  'rgba(20, 184, 166, 0.7)', 'rgba(99, 102, 241, 0.7)',
]

const loading = ref(false)
const refreshTick = ref(0)
const primaryColor = ref(DEFAULT_PRIMARY_RGB)

// Re-fetches whenever the window, scope or refresh tick changes; only the latest result is kept.
const timelineData = computedAsync<IntervalTimelineResponse | null>(async () => {
  void refreshTick.value
  if (props.data !== undefined) return props.data
  try {
    return props.isAdmin
      ? await cacheAnalysisApi.getIntervalTimeline({ hours: props.hours, include_user_info: true, limit: 1500 })
      : await meApi.getIntervalTimeline({ hours: props.hours, limit: 1200 })
  } catch (error) {
    log.error('加载请求间隔时间线失败:', error)
    return null
  }
}, null, loading)

useIntervalFn(() => {
  if (props.data === undefined && !document.hidden) refreshTick.value++
}, () => props.refreshIntervalMs)

/** claude-3-5-sonnet-20241022 -> Claude 3.5 Sonnet; other long names are truncated. */
function formatModelName(model: string): string {
  const match = model.includes('claude') ? model.match(/claude-(\d+)-(\d+)?-?(\w+)?/i) : null
  if (match) {
    const [, major, minor, variant] = match
    return `Claude ${major}${minor ? `.${minor}` : ''}${variant ? ` ${variant.charAt(0).toUpperCase()}${variant.slice(1)}` : ''}`
  }
  return model.length > 20 ? `${model.slice(0, 17)}...` : model
}

// Window data above the display budget is sampled evenly by the backend.
const truncatedHint = computed(() => {
  const data = timelineData.value
  const total = data?.total_points || data?.points?.length || 0
  if (!data?.points?.length || total <= data.points.length) return ''
  return `窗口内共 ${total.toLocaleString()} 个间隔点，已均匀抽样展示 ${data.points.length.toLocaleString()} 个`
})

/** Admins see one series per user, users one per model; a single group uses the theme color. */
const groups = computed(() => {
  const data = timelineData.value
  const entries = props.isAdmin
    ? Object.entries(data?.users ?? {}).map(([id, name]) => ({ id, name: name || id.slice(0, 8) }))
    : (data?.models ?? []).map(model => ({ id: model, name: formatModelName(model) }))
  return entries.length > 1 ? entries.map((entry, index) => ({ ...entry, color: COLORS[index % COLORS.length] })) : []
})

const chartData = computed<TimeScatterChartData>(() => {
  const points = timelineData.value?.points ?? []
  const pointStyle = { pointRadius: 3, pointHoverRadius: 5 }
  if (groups.value.length === 0) {
    return {
      datasets: [{
        label: t('ui.requestInterval'),
        data: points.map(point => ({ x: point.x, y: point.y })),
        backgroundColor: `rgba(${primaryColor.value}, 0.6)`,
        borderColor: `rgba(${primaryColor.value}, 0.8)`,
        ...pointStyle,
      }],
    }
  }
  const byId = new Map(groups.value.map(group => [group.id, group]))
  const series = new Map<string, Array<{ x: string, y: number }>>()
  for (const point of points) {
    const id = (props.isAdmin ? point.user_id : point.model) || 'unknown'
    series.set(id, [...(series.get(id) ?? []), { x: point.x, y: point.y }])
  }
  return {
    datasets: [...series].map(([id, data]) => ({
      label: byId.get(id)?.name ?? (props.isAdmin ? id.slice(0, 8) : formatModelName(id)),
      data,
      backgroundColor: byId.get(id)?.color ?? 'rgba(59, 130, 246, 0.6)',
      borderColor: byId.get(id)?.color ?? 'rgba(59, 130, 246, 0.8)',
      ...pointStyle,
    })),
  }
})

const chartOptions = computed<ChartOptions<'scatter'>>(() => ({
  plugins: {
    legend: { display: false },
    tooltip: {
      callbacks: {
        label: (context) => {
          const point = context.raw as { y: number, _originalY?: number }
          const minutes = (point._originalY ?? point.y).toFixed(1)
          return groups.value.length > 0
            ? t('ui.valueValueMin', { value: context.dataset.label || '', value2: minutes })
            : `间隔: ${minutes} 分钟`
        },
      },
    },
  },
}))

onMounted(() => {
  // The theme variables are defined on body, not documentElement.
  primaryColor.value = getComputedStyle(document.body).getPropertyValue('--color-primary-rgb').trim() || DEFAULT_PRIMARY_RGB
})
</script>
