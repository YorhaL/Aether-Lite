<template>
  <div class="trace-timeline w-full">
    <Skeleton
      v-if="loading"
      class="my-4 h-32 w-full"
    />

    <Card
      v-else-if="error"
      class="border-red-200 dark:border-red-800"
    >
      <p class="p-4 text-sm text-red-600 dark:text-red-400">
        {{ error }}
      </p>
    </Card>

    <Card v-else-if="trace?.candidates.length">
      <div class="p-6">
        <div class="mb-4 flex items-center justify-between">
          <div class="flex items-center gap-3">
            <h4 class="text-sm font-semibold">
              {{ t('ui.requestTrace') }}
            </h4>
            <Badge :variant="FINAL_STATUS[finalStatus]?.[1] ?? 'default'">
              {{ FINAL_STATUS[finalStatus] ? t(FINAL_STATUS[finalStatus][0]) : finalStatus }}
            </Badge>
            <!-- 被跳过的候选从未发到上游，长时间线排查时可以收起 -->
            <button
              v-if="skippedCount > 0"
              type="button"
              class="skipped-toggle"
              :class="{ active: showSkipped }"
              :aria-pressed="showSkipped"
              :title="showSkipped ? t('ui.hideSkippedCandidates') : t('ui.skippedCandidatesWereDeemedUnavailableDuringSchedulingNoRequestWas')"
              data-timeline-skipped-toggle
              @click="showSkipped = !showSkipped"
            >
              {{ showSkipped ? t('ui.hide') : t('ui.show') }}{{ t('ui.skippedCandidates') }}{{ skippedCount }}）
            </button>
          </div>
          <div class="text-sm text-muted-foreground">
            {{ formatLatency(totalLatency) }}
          </div>
        </div>

        <div class="track">
          <div
            v-for="(group, groupIndex) in groups"
            :key="`${group.key}-${groupIndex}`"
            class="node-group"
            :class="{ selected: groupIndex === selectedGroupIndex }"
            @click="select(groupIndex)"
          >
            <div class="relative flex flex-col items-center">
              <div class="node-label">
                {{ group.providerName }}
              </div>
              <div
                class="node-dot"
                :class="getStatusColorClass(group.status)"
                @click.stop="select(groupIndex, 0)"
              />
              <div
                v-if="group.attempts.length > 1"
                class="sub-dots"
              >
                <button
                  v-for="(attempt, index) in group.attempts.slice(1)"
                  :key="attempt.id"
                  type="button"
                  class="sub-dot"
                  :class="[getStatusColorClass(getDisplayStatus(attempt)), { active: groupIndex === selectedGroupIndex && index + 1 === selectedAttemptIndex }]"
                  :title="attemptDotTitle(attempt)"
                  :aria-label="attemptDotTitle(attempt)"
                  @click.stop="select(groupIndex, index + 1)"
                />
              </div>
            </div>
            <div
              v-if="groupIndex < groups.length - 1"
              class="node-line"
              :class="{ 'conversion-boundary': groupIndex + 1 === conversionBoundary }"
            />
          </div>
        </div>

        <Transition name="slide-up">
          <TraceAttemptDetailPanel
            v-if="selectedGroup && currentAttempt"
            :group="selectedGroup"
            :attempt="currentAttempt"
            :group-index="selectedGroupIndex"
            :group-count="groups.length"
            :attempt-index="selectedAttemptIndex"
            :trace="trace"
            :final-status="finalStatus"
            :override-status-code="overrideStatusCode"
            :request-api-format="requestApiFormat"
            :request-metadata="requestMetadata"
            @navigate-group="direction => select(selectedGroupIndex + direction)"
            @navigate-attempt="direction => select(selectedGroupIndex, selectedAttemptIndex + direction)"
          />
        </Transition>
      </div>
    </Card>

    <Card
      v-else
      class="border-dashed"
    >
      <p class="p-8 text-center text-sm text-muted-foreground">
        {{ t('ui.noTraceData') }}
      </p>
    </Card>
  </div>
</template>

<script setup lang="ts">
import { computed, onBeforeUnmount, ref, watch } from 'vue'
import { isAxiosError } from 'axios'
import { useI18n, type MessageKey } from '@/i18n'
import Card from '@/components/ui/card.vue'
import Badge from '@/components/ui/badge.vue'
import Skeleton from '@/components/ui/skeleton.vue'
import { requestTraceApi, type CandidateRecord, type ImageProgress, type RequestTrace } from '@/api/requestTrace'
import { log } from '@/utils/logger'
import { parseApiError } from '@/utils/errorParser'
import { resolveTimelineFinalStatus } from '../utils/status'
import {
  formatLatency,
  getDisplayStatus,
  getProviderDisplayName,
  getStatusColorClass,
  getStatusLabel,
  imageProgressOf,
  type TraceNodeGroup,
} from '../utils/traceAttemptDisplay'
import TraceAttemptDetailPanel from './TraceAttemptDetailPanel.vue'

const props = defineProps<{
  requestId?: string | null
  /** 外部状态码，覆盖 trace.final_status 的判断 */
  overrideStatusCode?: number
  /** 外部请求状态，用于识别已失败/取消的终态请求 */
  requestStatus?: string | null
  /** 客户端入口 API 格式 */
  requestApiFormat?: string | null
  requestMetadata?: Record<string, unknown> | null
  /** 已获取的追踪数据；传入时不再内部拉取 */
  traceData?: RequestTrace | null
}>()
const emit = defineEmits<{
  traceState: [state: {
    loaded: boolean
    hasTrace: boolean
    finalStatus?: RequestTrace['final_status'] | null
    statusCode?: number | null
    latencyMs?: number | null
    imageProgress?: ImageProgress | null
    errorMessage?: string | null
  }]
}>()

const FINAL_STATUS: Record<string, [MessageKey, 'success' | 'destructive' | 'warning' | 'secondary']> = {
  success: ['ui.succeeded', 'success'],
  failed: ['ui.failed', 'destructive'],
  cancelled: ['ui.canceled', 'warning'],
  streaming: ['ui.streaming80abc0b', 'secondary'],
  pending: ['ui.inProgress', 'secondary'],
}
const STATUS_PRIORITY: Record<string, number> = {
  skipped: 1, failed: 2, cancelled: 2, stream_interrupted: 2, pending: 3, streaming: 3, success: 4,
}
const TERMINAL = ['failed', 'cancelled', 'stream_interrupted', 'skipped']

const { t } = useI18n()

const loading = ref(false)
const error = ref<string | null>(null)
const fetchedTrace = ref<RequestTrace | null>(null)
const trace = computed(() => props.traceData ?? fetchedTrace.value)
const showSkipped = ref(true)
const selectedGroupIndex = ref(0)
const selectedAttemptIndex = ref(0)
const pinnedByUser = ref(false)

const isLive = (attempt: CandidateRecord) =>
  attempt.status === 'streaming' || (attempt.status === 'pending' && Boolean(attempt.started_at))
const isSuccess = (attempt: CandidateRecord) => getDisplayStatus(attempt) === 'success'
const isTerminal = (attempt: CandidateRecord) => TERMINAL.includes(getDisplayStatus(attempt))
const lastIndex = <T>(items: T[], match: (item: T) => unknown) => {
  for (let index = items.length - 1; index >= 0; index--) if (match(items[index])) return index
  return -1
}

const finalStatus = computed(() => resolveTimelineFinalStatus({
  hasPendingCandidates: trace.value?.candidates.some(isLive),
  statusCode: props.overrideStatusCode,
  requestStatus: props.requestStatus,
  traceFinalStatus: trace.value?.final_status,
}))

// 按调度顺序排序；始终拉取全部候选，被跳过的候选是否显示由开关控制
const candidates = computed(() => [...(trace.value?.candidates ?? [])].sort((a, b) =>
  a.candidate_index - b.candidate_index || a.retry_index - b.retry_index || Date.parse(a.created_at) - Date.parse(b.created_at)))
const skippedCount = computed(() => candidates.value.filter(c => c.status === 'skipped').length)
const timeline = computed(() => showSkipped.value ? candidates.value : candidates.value.filter(c => c.status !== 'skipped'))

const groups = computed(() => timeline.value.reduce<TraceNodeGroup[]>((list, candidate) => {
  const key = candidate.provider_name || '未知'
  const status = getDisplayStatus(candidate)
  const conversion = candidate.extra_data?.needs_conversion === true
  const last = list[list.length - 1]
  if (last?.key !== key) {
    list.push({ key, providerName: getProviderDisplayName(candidate), attempts: [candidate], status, hasConversion: conversion })
    return list
  }
  last.attempts.push(candidate)
  last.hasConversion ||= conversion
  if ((STATUS_PRIORITY[status] ?? 0) > (STATUS_PRIORITY[last.status] ?? 0)) last.status = status
  return list
}, []))

// 格式转换分界点：首个需要转换的组（在最开头时无意义，模板里自然不会匹配）
const conversionBoundary = computed(() => groups.value.findIndex(group => group.hasConversion))

// 汇总延迟包含故障转移的失败尝试；历史传输失败可能缺 latency_ms，用时间戳跨度兜底
const totalLatency = computed(() => {
  const list = timeline.value
  if (!list.length) return 0
  const aggregate = trace.value?.total_latency_ms
  if (aggregate && aggregate > 0) return aggregate
  const summed = list.reduce((sum, candidate) => sum + Math.max(0, candidate.latency_ms ?? 0), 0)
  if (summed > 0) return summed
  const starts = list.flatMap(c => c.started_at ? [Date.parse(c.started_at)] : [])
  const ends = list.flatMap(c => c.finished_at ? [Date.parse(c.finished_at)] : [])
  return starts.length && ends.length ? Math.max(...ends) - Math.min(...starts) : 0
})

const selectedGroup = computed(() => groups.value[selectedGroupIndex.value] ?? null)
const currentAttempt = computed(() => selectedGroup.value
  ? selectedGroup.value.attempts[selectedAttemptIndex.value] ?? selectedGroup.value.attempts[0]
  : null)

const attemptDotTitle = (attempt: CandidateRecord) => [
  attempt.retry_index > 0 ? `#${attempt.candidate_index}.${attempt.retry_index}` : `#${attempt.candidate_index}`,
  attempt.key_name || attempt.key_account_label || attempt.key_preview || '未知 Key',
  getStatusLabel(getDisplayStatus(attempt)),
].join(' · ')

/** 用户手动选择：未指定尝试时默认选成功的尝试，否则最后一个。 */
function select(groupIndex: number, attemptIndex?: number) {
  const attempts = groups.value[groupIndex]?.attempts
  if (!attempts) return
  const success = attempts.findIndex(attempt => attempt.status === 'success')
  const index = attemptIndex ?? (success >= 0 ? success : attempts.length - 1)
  if (!attempts[index]) return
  pinnedByUser.value = true
  selectedGroupIndex.value = groupIndex
  selectedAttemptIndex.value = index
}

/** 自动选择：成功 > 进行中 > 最后一个有终态结果的组 > 第一个组。 */
function bestSelection(list: TraceNodeGroup[]): [number, number] {
  for (const match of [isSuccess, isLive]) {
    const groupIndex = list.findIndex(group => group.attempts.some(match))
    if (groupIndex >= 0) return [groupIndex, list[groupIndex].attempts.findIndex(match)]
  }
  const groupIndex = lastIndex(list, group => TERMINAL.includes(group.status))
  return groupIndex >= 0 ? [groupIndex, lastIndex(list[groupIndex].attempts, isTerminal)] : [0, 0]
}

function selectionStillBest(list: TraceNodeGroup[]): boolean {
  const attempt = list[selectedGroupIndex.value]?.attempts[selectedAttemptIndex.value]
  if (!attempt) return false
  const all = list.flatMap(group => group.attempts)
  const match = [isSuccess, isLive, isTerminal].find(predicate => all.some(predicate))
  return !match || match(attempt)
}

let silentRefresh = false
let inFlight: Promise<void> | null = null

function loadTrace(silent = false): Promise<void> | undefined {
  const requestId = props.requestId
  if (!requestId || props.traceData) return
  if (inFlight) return inFlight
  inFlight = (async () => {
    silentRefresh = silent
    if (!silent) loading.value = true
    error.value = null
    try {
      fetchedTrace.value = await requestTraceApi.getRequestTrace(requestId, { attemptedOnly: false })
    } catch (err: unknown) {
      if (isAxiosError(err) && err.response?.status === 404) {
        fetchedTrace.value = null
        return
      }
      if (!silent) error.value = parseApiError(err, t('ui.failedToLoad'))
      log.error('加载请求追踪失败:', err)
    } finally {
      if (!silent) loading.value = false
      inFlight = null
    }
  })()
  return inFlight
}

watch([() => props.requestId, () => props.traceData], () => {
  selectedGroupIndex.value = 0
  selectedAttemptIndex.value = 0
  pinnedByUser.value = false
  if (props.traceData || !props.requestId) {
    fetchedTrace.value = null
    loading.value = false
    error.value = null
  } else {
    void loadTrace()
  }
}, { immediate: true })

// 静默刷新时保留用户的手动选择；未手动选择时跟随成功/进行中的 Key
watch(groups, list => {
  if (!list.length) return
  const silent = silentRefresh
  silentRefresh = false
  const keep = pinnedByUser.value
    ? Boolean(list[selectedGroupIndex.value]?.attempts[selectedAttemptIndex.value])
    : selectionStillBest(list)
  if (silent && keep) return
  ;[selectedGroupIndex.value, selectedAttemptIndex.value] = bestSelection(list)
}, { immediate: true })

const progressOfTimeline = computed(() => timeline.value.map(imageProgressOf))

watch(
  [trace, loading, progressOfTimeline, timeline, finalStatus],
  ([value, isLoading, progress, list, status]) => {
    // 跳过/未使用候选没有状态码与错误信息，不能代表本次请求的最终结果
    const attempt = list[lastIndex(list, c => !['available', 'unused', 'skipped'].includes(c.status))]
    emit('traceState', {
      loaded: !isLoading,
      hasTrace: Boolean(value?.candidates?.length),
      finalStatus: status ?? value?.final_status ?? null,
      statusCode: attempt?.status_code ?? null,
      latencyMs: attempt?.latency_ms ?? value?.total_latency_ms ?? null,
      imageProgress: progress[lastIndex(progress, Boolean)] ?? null,
      errorMessage: attempt?.error_message ?? null,
    })
  },
  { immediate: true },
)

const shouldPoll = computed(() => {
  if (!props.requestId || props.traceData) return false
  const imageActive = progressOfTimeline.value.some(p => p?.phase && !['upstream_completed', 'failed'].includes(p.phase))
  if (imageActive || timeline.value.some(isLive)) return true
  return (props.requestStatus === 'pending' || props.requestStatus === 'streaming')
    && !['success', 'failed', 'cancelled'].includes(trace.value?.final_status ?? '')
})

let pollTimer: ReturnType<typeof setTimeout> | undefined
function schedulePolling() {
  clearTimeout(pollTimer)
  if (!shouldPoll.value) return
  pollTimer = setTimeout(async () => {
    await loadTrace(true)
    schedulePolling()
  }, 1000)
}
watch(shouldPoll, schedulePolling, { immediate: true })
onBeforeUnmount(() => clearTimeout(pollTimer))

defineExpose({ refresh: () => loadTrace(true) })
</script>

<style scoped>
/* 溢出时居左、不溢出时居中 */
.track {
  @apply flex items-center gap-16 overflow-x-auto overflow-y-hidden px-8 pb-11 pt-8;
  justify-content: safe center;
  scrollbar-width: thin;
  scrollbar-color: var(--border) transparent;
}

.node-group { @apply relative flex cursor-pointer items-center; }
.node-label { @apply absolute bottom-[calc(100%+8px)] left-1/2 max-w-[80px] -translate-x-1/2 truncate text-[0.65rem] text-muted-foreground; }
.sub-dots { @apply absolute left-1/2 top-[calc(100%+8px)] z-[3] flex -translate-x-1/2 gap-1.5; }
.node-line { @apply absolute -right-16 top-1/2 z-[1] h-0.5 w-16 -translate-y-1/2 bg-border; }
.node-line.conversion-boundary { @apply h-0 border-t-2 border-dashed border-muted-foreground bg-transparent opacity-40; }

/* 主节点：外圈轮廓 + 内部实心圆；选中时呼吸 + 涟漪 */
.node-dot {
  @apply relative z-[2] h-4 w-4 rounded-full border-2 border-current transition-all;
  color: var(--tone);
}
.node-dot::before,
.selected .node-dot::after { @apply absolute left-1/2 top-1/2 rounded-full content-['']; transform: translate(-50%, -50%); }
.node-dot::before { @apply h-2 w-2 bg-current; }
.selected .node-dot { animation: breathe 2s ease-in-out infinite; }
.selected .node-dot::after { @apply -z-[1] h-4 w-4 border-2 border-current; animation: ripple 1.5s ease-out infinite; }
.node-group:not(.selected):hover .node-dot { transform: scale(1.3); }

.sub-dot {
  @apply relative h-2.5 w-2.5 rounded-full opacity-50 transition-all hover:scale-[1.2] hover:opacity-90;
  background: var(--tone);
  color: var(--tone);
}
.sub-dot::before { @apply absolute -inset-1 content-['']; } /* 扩大点击热区 */
.sub-dot.active {
  @apply scale-[1.15] opacity-100;
  box-shadow: 0 0 0 2px var(--background), 0 0 0 3px currentColor;
}

.skipped-toggle { @apply rounded-full border border-dashed px-2 py-0.5 text-xs text-muted-foreground transition-all hover:border-muted-foreground hover:text-foreground; }
.skipped-toggle.active { @apply border-solid border-primary text-primary; }

@keyframes breathe { 50% { transform: scale(1.5); } 0%, 100% { transform: scale(1.3); } }
@keyframes ripple { from { transform: translate(-50%, -50%) scale(1); opacity: 0.4; } to { transform: translate(-50%, -50%) scale(2.5); opacity: 0; } }

.slide-up-enter-active,
.slide-up-leave-active { transition: all 0.25s ease; }
.slide-up-enter-from,
.slide-up-leave-to { opacity: 0; transform: translateY(10px); }
</style>

<style>
/* 时间线与详情面板共用的状态色（详情面板只在时间线内渲染） */
.trace-timeline .status-success { --tone: #22c55e; }
.trace-timeline .status-failed { --tone: #ef4444; }
.trace-timeline .status-cancelled { --tone: #f59e0b; }
.trace-timeline .status-pending { --tone: #3b82f6; }
.trace-timeline .status-skipped { --tone: var(--foreground); }
.trace-timeline .status-available { --tone: #d1d5db; }
</style>
