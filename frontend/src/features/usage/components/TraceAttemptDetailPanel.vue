<template>
  <div class="detail-panel mt-4 overflow-hidden rounded-[14px] border">
    <div class="flex items-center gap-2.5 border-b py-2">
      <span
        class="dot h-2.5 w-2.5 rounded-full"
        :class="statusClass"
      />
      <span class="text-[0.95rem] font-semibold">{{ group.providerName }}</span>
      <a
        v-if="providerWebsite"
        :href="providerWebsite"
        target="_blank"
        rel="noopener noreferrer"
        class="provider-link ml-1 inline-flex rounded p-1 text-muted-foreground transition-colors hover:bg-muted hover:text-primary"
        @click.stop
      >
        <ExternalLink class="h-3 w-3" />
      </a>
      <span
        class="status-tag"
        :class="statusClass"
      >
        {{ attempt.status_code || getStatusLabel(displayStatus) }}
      </span>
      <!-- 组内多 Key 切换 + 组间导航 -->
      <div
        v-for="nav in navigators"
        :key="nav.small ? 'attempt' : 'group'"
        class="inline-flex items-center gap-1.5"
        :class="nav.small ? 'ml-2' : 'ml-auto'"
      >
        <button
          v-for="direction in [-1, 1]"
          :key="direction"
          class="nav-btn"
          :class="[nav.small ? 'h-5 w-5 rounded-full' : 'h-7 w-7 rounded-md', { 'order-last': direction > 0 }]"
          :disabled="nav.index + direction < 0 || nav.index + direction >= nav.count"
          @click.stop="nav.go(direction)"
        >
          <component
            :is="direction < 0 ? ChevronLeft : ChevronRight"
            :class="nav.small ? 'h-3 w-3' : 'h-4 w-4'"
          />
        </button>
        <span
          class="font-medium text-muted-foreground"
          :class="nav.small ? 'rounded bg-muted px-2 py-0.5 text-[0.7rem]' : 'min-w-[50px] px-2 text-center text-[0.8rem]'"
        >{{ nav.index + 1 }}{{ nav.small ? '/' : ' / ' }}{{ nav.count }}</span>
      </div>
    </div>

    <div class="py-3">
      <div class="grid grid-cols-2 gap-x-5 gap-y-2.5">
        <div
          v-for="item in infoItems"
          :key="item.label"
          class="info-item"
        >
          <span class="info-label">{{ item.label }}</span>
          <code
            v-if="item.code"
            class="code w-fit"
            :class="item.class"
          >{{ item.value }}</code>
          <span
            v-else
            class="text-sm font-medium"
          >{{ item.value }}</span>
          <span
            v-for="note in item.notes"
            :key="note"
            class="text-xs text-muted-foreground"
          >{{ note }}</span>
        </div>
      </div>

      <div
        v-if="imageProgress"
        class="mt-3.5 rounded-lg border bg-background p-3"
      >
        <div class="mb-2.5 flex items-center justify-between gap-3">
          <span class="text-[0.82rem] font-semibold">{{ t('ui.imageGenerationProgress') }}</span>
          <span
            class="whitespace-nowrap rounded-full border px-2 py-0.5 text-[0.7rem] font-semibold"
            :class="phaseBadge.class"
          >
            {{ phaseBadge.label }}
          </span>
        </div>
        <div class="grid grid-cols-2 gap-x-3.5 gap-y-2.5 md:grid-cols-4">
          <div
            v-for="metric in imageProgressMetrics"
            :key="metric.label"
            class="flex min-w-0 flex-col gap-0.5"
            :class="{ 'col-span-2': metric.code }"
          >
            <span class="whitespace-nowrap text-[0.68rem] text-muted-foreground">{{ metric.label }}</span>
            <code
              v-if="metric.code"
              class="code w-fit max-w-full truncate"
            >{{ metric.value }}</code>
            <span
              v-else
              class="font-mono text-[0.82rem] font-semibold"
            >{{ metric.value }}</span>
          </div>
        </div>
      </div>

      <div
        v-if="skipReason"
        class="mt-4 flex gap-3 rounded-lg bg-muted p-3 text-[0.85rem]"
      >
        <span class="shrink-0 text-muted-foreground">{{ attempt.status === 'skipped' ? '跳过原因（未向上游发起请求）' : '跳过原因' }}</span>
        <span class="flex min-w-0 flex-col gap-1.5">
          <span>{{ skipReason }}</span>
          <span
            v-if="skipFailure"
            class="break-words text-muted-foreground"
          >
            <code class="mr-1.5 rounded bg-background px-1.5 py-0.5 text-[0.8rem] text-foreground">{{ skipFailure.path }}</code>
            {{ skipFailure.message }}
          </span>
        </span>
      </div>

      <!-- 错误信息：实际上游响应头和响应体作为同一个对象展示 -->
      <div
        v-if="requestError"
        class="error-block mt-4 rounded-lg border border-red-500/20 bg-red-500/5 p-3.5"
      >
        <div class="mb-1 flex items-center justify-between gap-3">
          <span class="text-xs font-semibold uppercase tracking-wide text-red-500">{{ t('ui.errorMessage') }}</span>
          <span
            v-if="requestError.statusCode != null"
            class="shrink-0 rounded-full px-2 py-0.5 font-mono text-[0.72rem]"
            :class="requestError.statusCode >= 400
              ? 'bg-red-500/10 text-red-800 dark:text-red-200'
              : requestError.statusCode >= 300 ? 'bg-amber-500/10 text-amber-800 dark:text-amber-200' : 'bg-green-500/10 text-green-800 dark:text-green-200'"
          >
            HTTP {{ requestError.statusCode }}
          </span>
        </div>
        <div
          v-for="note in requestError.notes"
          :key="note"
          class="mb-1 text-xs text-muted-foreground"
        >
          {{ note }}
        </div>
        <div
          v-if="requestError.message"
          class="break-words text-[0.85rem] text-red-600"
        >
          {{ requestError.message }}
        </div>
        <div
          v-if="requestError.upstreamResponse"
          class="error-json error-upstream-response-json mt-3"
        >
          <JsonContentPanel
            :data="requestError.upstreamResponse"
            :is-dark="isDark"
            :title="t('ui.upstreamResponse')"
            :empty-message="t('ui.noUpstreamResponse')"
          />
        </div>
      </div>

      <template v-if="diagnosticDisplay">
        <div class="error-json error-diagnostic-json mt-3">
          <JsonContentPanel
            :data="diagnosticDisplay"
            :is-dark="isDark"
            :custom-copy="true"
            :copied="diagnosticCopied"
            :copy-disabled="diagnosticCopying"
            :title="t('ui.failureDiagnostics')"
            :empty-message="t('ui.noFailureDiagnostics')"
            @copy="copyFailureDiagnostic"
          />
        </div>
        <p class="mt-1 text-xs text-muted-foreground">
          {{ diagnosticCopying ? t('ui.loadingAndRedactingDiagnosticContext') : t('ui.copyLoadsAndRedactsCapturedBodiesMissingForbiddenOrOversized') }}
        </p>
      </template>

      <details
        v-if="extraDataDisplay"
        class="mt-4"
      >
        <summary class="cursor-pointer select-none py-2 text-[0.8rem] text-muted-foreground hover:text-foreground">
          {{ t('ui.additionalInformation') }}
        </summary>
        <JsonContentPanel
          class="mt-2"
          :data="extraDataDisplay"
          :is-dark="isDark"
          :empty-message="t('ui.noAdditionalInformation')"
        />
      </details>
    </div>
  </div>
</template>

<script setup lang="ts">
import { computed, onBeforeUnmount, ref, watch } from 'vue'
import { ChevronLeft, ChevronRight, ExternalLink } from 'lucide-vue-next'
import { useI18n, type MessageKey } from '@/i18n'
import type { CandidateRecord, RequestTrace } from '@/api/requestTrace'
import { formatApiFormat } from '@/api/endpoints/types/api-format'
import { safeExternalWebUrl } from '@/utils/navigationSecurity'
import { useClipboard } from '@/composables/useClipboard'
import { useDarkMode } from '@/composables/useDarkMode'
import { diagnosticObject, visibleFailureRecords } from '../utils/failureDiagnostic'
import { prepareDiagnosticExport, sanitizeDiagnostic } from '../utils/diagnosticExport'
import { formatCandidateSkipReason } from '../utils/skipReason'
import JsonContentPanel from './JsonContentPanel.vue'
import {
  buildAttemptDiagnostic,
  chooseAttemptRawErrorMessage,
  firstVisibleDiagnosticMessage,
  formatAttemptErrorMessage,
  formatAuthType,
  formatLatency,
  formatProgressFrameTime,
  formatTime,
  getDisplayStatus,
  getStatusColorClass,
  getStatusLabel,
  imageProgressOf,
  isActionableDiagnosticMessage,
  isOAuthType,
  isRenderable,
  keyDisplayOf,
  keyFormatsOf,
  normalizeUpstreamResponse,
  proxyTimingBreakdown,
  resolveAttemptTimeRange,
  resolveRequestPath,
  text,
  type TraceNodeGroup,
} from '../utils/traceAttemptDisplay'

/** 时间线中被选中尝试的详情：基础信息、图片生成进度、跳过原因、错误与失败诊断导出。 */
const props = defineProps<{
  group: TraceNodeGroup
  attempt: CandidateRecord
  groupIndex: number
  groupCount: number
  attemptIndex: number
  trace: RequestTrace | null
  finalStatus: string
  overrideStatusCode?: number
  requestApiFormat?: string | null
  requestMetadata?: Record<string, unknown> | null
}>()

const emit = defineEmits<{
  navigateGroup: [direction: number]
  navigateAttempt: [direction: number]
}>()

const navigators = computed(() => [
  ...props.group.attempts.length > 1
    ? [{ small: true, index: props.attemptIndex, count: props.group.attempts.length, go: (d: number) => emit('navigateAttempt', d) }]
    : [],
  { small: false, index: props.groupIndex, count: props.groupCount, go: (d: number) => emit('navigateGroup', d) },
])

const BLUE = 'text-blue-600 bg-blue-500/10 border-blue-500/20'
const PHASES: Record<string, [MessageKey, string]> = {
  upstream_connecting: ['ui.connectingToUpstream', BLUE],
  upstream_streaming: ['ui.upstreamGenerating', BLUE],
  upstream_completed: ['ui.upstreamComplete', 'text-green-600 bg-green-500/10 border-green-500/20'],
  failed: ['ui.failed28384d7', 'text-red-600 bg-red-500/10 border-red-500/20'],
}
const count = (value?: number | null) => typeof value === 'number' ? String(value) : '-'

const { t } = useI18n()
const { isDark } = useDarkMode()

const extra = computed(() => diagnosticObject(props.attempt.extra_data))
const displayStatus = computed(() => getDisplayStatus(props.attempt))
const statusClass = computed(() => getStatusColorClass(displayStatus.value))
const providerWebsite = computed(() => safeExternalWebUrl(props.attempt.provider_website))
const requestPath = computed(() => resolveRequestPath(props.attempt.extra_data, props.trace, props.requestMetadata))

/** 客户端格式与上游格式不同（或显式标记转换）时显示“请求 -> 上游”。 */
const formatDisplay = computed(() => {
  const provider = text(extra.value.provider_api_format)
  const request = text(extra.value.client_api_format) || text(props.requestApiFormat)
  const converted = extra.value.needs_conversion === true || (provider && request && provider.toLowerCase() !== request.toLowerCase())
  if (converted && provider && request) return `${formatApiFormat(request)} -> ${formatApiFormat(provider)}`
  return provider || request ? formatApiFormat(provider || request) : ''
})

type InfoItem = { label: string, value: string, code?: boolean, class?: string, notes?: Array<string | null | undefined> }
const infoItems = computed(() => {
  const attempt = props.attempt
  const authType = attempt.key_auth_type
  const firstByte = attempt.extra_data?.first_byte_time_ms
  const formats = keyFormatsOf(attempt).map(formatApiFormat).join(' / ')
  const proxy = attempt.extra_data?.proxy
  const range = resolveAttemptTimeRange(attempt)
  const items: Array<InfoItem | null | undefined> = [
    range && {
      label: t('ui.timeRange'),
      value: `${formatTime(range.start)} → ${range.end ? formatTime(range.end) : t('ui.inProgress')}`,
      notes: [range.end ? `+${range.duration}` : ''],
    },
    { label: t('ui.firstByteTtfb'), value: firstByte != null ? formatLatency(firstByte) : '' },
    { label: t('ui.format'), value: formatDisplay.value, code: true },
    { label: t('ui.requestPath'), value: requestPath.value, code: true, class: 'request-path-code' },
    {
      label: isOAuthType(authType) ? t('ui.account') : t('ui.key'),
      value: keyDisplayOf(attempt) && [keyDisplayOf(attempt), authType && authType !== 'api_key' ? formatAuthType(authType) : '']
        .filter(Boolean).join(' · '),
      notes: [attempt.key_preview],
    },
    { label: t('ui.supportedEndpoints'), value: formats, code: true, notes: [t('ui.endpointFormatsAllowedByTheKey')] },
    proxy && {
      label: t('ui.proxy'),
      value: `${proxy.node_name || proxy.url || t('chart.unknown')}${proxy.source === 'system' ? ` ${t('ui.system')}` : ''}`,
      notes: [[proxy.ttfb_ms != null ? formatLatency(proxy.ttfb_ms) : '', proxy.timing ? `(${proxyTimingBreakdown(proxy)})` : ''].join(' ').trim()],
    },
  ]
  return items.flatMap(item => item?.value ? [{ ...item, notes: item.notes?.filter((note): note is string => Boolean(note)) }] : [])
})

const imageProgress = computed(() => imageProgressOf(props.attempt))
const phaseBadge = computed(() => {
  const phase = imageProgress.value?.phase
  const entry = PHASES[phase ?? '']
  return { label: entry ? t(entry[0]) : phase || t('chart.unknown'), class: (entry ?? PHASES.upstream_connecting)[1] }
})
const imageProgressMetrics = computed(() => {
  const progress = imageProgress.value
  if (!progress) return []
  const heartbeat = [progress.downstream_heartbeat_count, progress.last_downstream_heartbeat_at_unix_ms, progress.downstream_heartbeat_interval_ms]
    .some(value => typeof value === 'number')
  return [
    { label: t('ui.upstreamTtfb'), value: formatLatency(progress.upstream_ttfb_ms) },
    { label: t('ui.sseFrames'), value: count(progress.upstream_sse_frame_count) },
    { label: t('ui.partialImages'), value: count(progress.partial_image_count) },
    { label: t('ui.lastFrame'), value: formatProgressFrameTime(progress.last_upstream_frame_at_unix_ms) },
    ...heartbeat ? [
      { label: t('ui.downstreamHeartbeat'), value: count(progress.downstream_heartbeat_count) },
      { label: t('ui.heartbeatInterval'), value: formatLatency(progress.downstream_heartbeat_interval_ms) },
      { label: t('ui.lastHeartbeat'), value: formatProgressFrameTime(progress.last_downstream_heartbeat_at_unix_ms) },
    ] : [],
    { label: t('ui.upstreamEvents'), value: progress.last_upstream_event, code: true },
    { label: t('ui.clientVisibleEvents'), value: progress.last_client_visible_event, code: true },
  ].filter(metric => !metric.code || metric.value)
})

const skipReason = computed(() => formatCandidateSkipReason(props.attempt.skip_reason))

/** 跳过节点的请求体转换失败细节（失败诊断被标记为不可展示时整体隐藏）。 */
const skipFailure = computed(() => {
  const failure = diagnosticObject(extra.value.failure_diagnostic)
  if (failure.safe_to_show === false) return null
  const source = Object.keys(failure).length ? failure : diagnosticObject(extra.value.request_body_build_error)
  const path = text(source.path)
  const message = text(source.message)
  if (!path && !message) return null
  return { path: path || '$', message: formatAttemptErrorMessage(message) || '请求体转换失败' }
})

const diagnosticContext = (summary: string, statusCode: number | undefined, rawMessage: string) => ({
  trace: props.trace,
  requestApiFormat: props.requestApiFormat,
  requestPath: requestPath.value,
  summary,
  statusCode,
  upstreamResponse: normalizeUpstreamResponse(extra.value.upstream_response),
  rawMessage,
})

const requestError = computed(() => {
  const attempt = props.attempt
  if (attempt.status !== 'failed') return null
  const upstream = diagnosticObject(extra.value.upstream_response)
  const errorFlow = diagnosticObject(extra.value.error_flow)
  const upstreamStatusCode = typeof upstream.status_code === 'number' ? upstream.status_code : undefined
  const statusCode = attempt.status_code ?? upstreamStatusCode
    ?? (typeof errorFlow.status_code === 'number' ? errorFlow.status_code : undefined)
  const finalStatusCode = props.overrideStatusCode
  const notes = [
    upstreamStatusCode != null && upstreamStatusCode !== statusCode
      && `${t('ui.upstreamResponseStatusHttp')} ${upstreamStatusCode}${t('ui.seeThisAttemptSStatusAbove')}`,
    !['pending', 'streaming'].includes(props.finalStatus) && finalStatusCode != null && finalStatusCode !== statusCode
      && `${t('ui.finalRequestStatusHttp')} ${finalStatusCode}${t('ui.differsFromThisAttemptSStatus')}`,
  ].filter((note): note is string => Boolean(note))
  const fallbackType = text(attempt.error_type)
  const rawMessage = chooseAttemptRawErrorMessage(text(errorFlow.message), text(attempt.error_message), firstVisibleDiagnosticMessage(extra.value))
  const message = formatAttemptErrorMessage(rawMessage, statusCode) || fallbackType || '本次尝试失败，链路追踪未包含详细错误内容。'
  const upstreamResponse = normalizeUpstreamResponse(upstream)
  const response = Object.fromEntries(Object.entries({ header: upstreamResponse?.headers, body: upstreamResponse?.body })
    .filter(([, value]) => isRenderable(value)))
  // 已有上游响应体时，只有可操作的诊断信息才额外展示
  const showMessage = !isRenderable(upstreamResponse?.body) || isActionableDiagnosticMessage(text(rawMessage || fallbackType))
  const withDiagnostic = visibleFailureRecords(extra.value).length > 0 || isActionableDiagnosticMessage(rawMessage)
  return {
    message: showMessage ? message : '',
    statusCode,
    notes,
    upstreamResponse: Object.keys(response).length ? response : null,
    diagnostic: withDiagnostic ? buildAttemptDiagnostic(attempt, diagnosticContext(message, statusCode, rawMessage)) : null,
  }
})

const attemptDiagnostic = computed(() => {
  if (props.attempt.status === 'failed') return requestError.value?.diagnostic ?? null
  if (props.attempt.status !== 'skipped' || !skipFailure.value) return null
  return buildAttemptDiagnostic(props.attempt, diagnosticContext(
    skipFailure.value.message, props.attempt.status_code, firstVisibleDiagnosticMessage(extra.value)))
})

const { copyToClipboard } = useClipboard()
const diagnosticCopying = ref(false)
const diagnosticCopied = ref(false)
const exportedDiagnostic = ref<Record<string, unknown> | null>(null)
let diagnosticController: AbortController | null = null
let copiedTimer: ReturnType<typeof setTimeout> | undefined

const diagnosticDisplay = computed(() => exportedDiagnostic.value
  ?? (attemptDiagnostic.value ? sanitizeDiagnostic(attemptDiagnostic.value) as Record<string, unknown> : null))

function resetDiagnosticCopy() {
  diagnosticController?.abort()
  diagnosticController = null
  clearTimeout(copiedTimer)
  diagnosticCopying.value = false
  diagnosticCopied.value = false
  exportedDiagnostic.value = null
}

/** 复制时才拉取并脱敏请求体证据；切换尝试或卸载会取消进行中的导出。 */
async function copyFailureDiagnostic() {
  if (!attemptDiagnostic.value || diagnosticCopying.value) return
  const bundle = JSON.parse(JSON.stringify(attemptDiagnostic.value)) as Record<string, unknown>
  const attempt = JSON.parse(JSON.stringify(props.attempt)) as CandidateRecord
  const controller = new AbortController()
  diagnosticController = controller
  diagnosticCopying.value = true
  diagnosticCopied.value = false
  const diagnostic = await prepareDiagnosticExport(bundle, attempt, props.trace && { ...props.trace, candidates: [] }, controller.signal)
    .catch(() => sanitizeDiagnostic({ ...bundle, reproduction: { status: 'insufficient_context', missing_context: ['export_failed'] } }) as Record<string, unknown>)
  if (controller.signal.aborted) return
  exportedDiagnostic.value = diagnostic
  const copied = await copyToClipboard(JSON.stringify(diagnostic, null, 2))
  if (controller.signal.aborted) return
  diagnosticController = null
  diagnosticCopying.value = false
  diagnosticCopied.value = copied
  if (copied) copiedTimer = setTimeout(() => { diagnosticCopied.value = false }, 2000)
}

watch([() => props.trace?.request_id, () => props.attempt.id, () => props.attempt.error_message], resetDiagnosticCopy)
onBeforeUnmount(resetDiagnosticCopy)

// 上游响应与错误流已在上方展示，附加信息里不再重复
const HIDDEN_EXTRA = ['upstream_response', 'error_flow', 'client_response', 'provider_response']
const extraDataDisplay = computed(() => {
  const entries = Object.entries(extra.value).filter(([key]) => !HIDDEN_EXTRA.includes(key))
  return entries.length ? Object.fromEntries(entries) : null
})
</script>

<style scoped>
.dot { background: var(--tone); }
.status-tag {
  @apply ml-2 inline-flex min-w-[52px] justify-center rounded-md px-2 py-0.5 text-xs font-semibold;
  color: var(--tone);
  background: color-mix(in srgb, var(--tone) 12%, transparent);
}
.status-tag.status-available { @apply bg-muted text-muted-foreground; }
.nav-btn { @apply inline-flex items-center justify-center border bg-background text-muted-foreground transition-all hover:enabled:bg-muted hover:enabled:text-foreground disabled:cursor-not-allowed disabled:opacity-40; }
.info-item { @apply flex flex-col items-start gap-1; }
.info-label { @apply text-[0.7rem] font-medium uppercase tracking-wider text-muted-foreground; }
.code { @apply rounded-sm bg-muted px-1 py-px font-mono text-xs text-muted-foreground; }
</style>
