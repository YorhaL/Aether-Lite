<template>
  <Drawer
    :open="isOpen"
    width="sm:w-[800px] sm:max-w-[90vw]"
    layout="column"
    @close="handleClose"
  >
    <div class="sticky top-0 z-10 flex-shrink-0 border-b bg-background px-3 py-3 sm:px-6 sm:py-4">
      <div class="mb-3 flex items-center justify-between gap-2 sm:gap-4">
        <div class="flex min-w-0 flex-1 flex-wrap items-center gap-2 sm:gap-3">
          <h3 class="text-lg font-semibold">
            {{ t('ui.requestDetails') }}
          </h3>
          <UsageModelDisplay
            v-if="headerModelRecord"
            :record="headerModelRecord"
            :cyber="detailCyberPolicyError"
            context="detail"
            data-request-detail-model-display
            class="min-w-0 max-w-[18rem] font-mono text-sm text-muted-foreground sm:max-w-none"
            model-row-class="rounded bg-muted px-2 py-0.5"
          />
          <div
            v-else
            data-request-detail-model-display
            class="rounded bg-muted px-2 py-0.5 font-mono text-sm text-muted-foreground"
          >
            -
          </div>
          <template v-if="detail">
            <Badge
              :variant="detail.status_code === 200 ? 'success' : 'destructive'"
              data-request-lifecycle-status
            >
              {{ detail.status_code }}
            </Badge>
            <UsageRecordStatusBadge
              :record="detail"
              transport-only
            />
          </template>
        </div>
        <div class="flex shrink-0 items-center gap-1">
          <Button
            variant="ghost"
            size="icon"
            class="h-8 w-8"
            :title="t('ui.replayRequest')"
            :disabled="loading"
            @click="replayDialogOpen = true"
          >
            <Play class="h-4 w-4" />
          </Button>
          <Button
            variant="ghost"
            size="icon"
            class="h-8 w-8"
            :disabled="loading && !autoRefreshing"
            :title="autoRefreshing ? t('ui.stopAutomaticRefresh') : isRequestCompleted() ? t('ui.refresh') : t('ui.turnOnAutoRefresh')"
            @click="refreshDetail"
          >
            <RefreshCw
              class="h-4 w-4"
              :class="{ 'animate-spin': loading || autoRefreshing, 'text-primary': autoRefreshing }"
            />
          </Button>
          <Button
            variant="ghost"
            size="icon"
            class="h-8 w-8"
            :title="t('ui.close')"
            @click="handleClose"
          >
            <X class="h-4 w-4" />
          </Button>
        </div>
      </div>
      <div
        v-if="detail"
        class="flex flex-wrap items-center gap-x-2 gap-y-1 text-xs text-muted-foreground sm:gap-x-4"
      >
        <template
          v-for="(item, index) in headerFacts"
          :key="index"
        >
          <span
            v-if="index > 0"
            class="hidden opacity-40 sm:inline"
          >|</span>
          <span
            v-if="index === 0"
            class="flex min-w-0 items-center gap-1"
          >
            <span class="font-medium text-foreground">ID:</span>
            <span
              class="font-mono"
              :title="fullRequestId"
            >{{ item }}</span>
          </span>
          <span v-else>{{ item }}</span>
        </template>
      </div>
    </div>

    <div class="scrollbar-thin min-h-0 flex-1 [scrollbar-gutter:stable] overflow-y-auto px-3 py-3 sm:px-6 sm:py-4">
      <div
        v-if="loading"
        class="space-y-4 py-8"
      >
        <Skeleton
          v-for="height in ['h-8', 'h-32', 'h-64']"
          :key="height"
          :class="`${height} w-full`"
        />
      </div>

      <Card
        v-else-if="error"
        class="border-red-200 dark:border-red-800"
      >
        <p class="p-4 text-sm text-red-600 dark:text-red-400">
          {{ error }}
        </p>
      </Card>

      <div
        v-else-if="detail"
        class="space-y-4"
      >
        <RequestCostOverviewCard
          :detail="detail"
          :service-tier="headerModelRecord?.service_tier"
        />

        <div>
          <HorizontalRequestTimeline
            v-if="showTimeline && traceTimelineRequestId"
            ref="timelineRef"
            :request-id="traceTimelineRequestId"
            :override-status-code="detail.status_code"
            :request-status="detail.status"
            :request-api-format="detail.api_format || null"
            :request-metadata="asRecord(detail.metadata)"
            @trace-state="handleTraceState"
          />
        </div>

        <Card>
          <div class="p-3 sm:p-4">
            <div class="mb-3 flex items-center border-b pb-2">
              <button
                v-for="tab in visibleTabs"
                :key="tab.name"
                class="-mb-[9px] whitespace-nowrap border-b-2 px-2 py-1.5 text-sm transition-colors sm:px-3"
                :class="activeTab === tab.name
                  ? 'border-primary font-medium text-foreground'
                  : 'border-transparent text-muted-foreground hover:text-foreground'"
                @click="activeTab = tab.name"
              >
                {{ t(tab.label) }}
              </button>
            </div>

            <JsonContentPanel
              class="content-block"
              :title="viewMode === 'compare' ? t('ui.compare') : conversationActive ? 'Chat' : 'JSON'"
              :data="activeJsonData"
              :is-dark="isDark"
              :expand-depth="currentExpandDepth"
              :copied="copiedTab === activeTab"
              :custom-copy="true"
              :expand-disabled="viewMode === 'compare' || conversationActive"
              :copy-disabled="viewMode === 'compare' || bodyCopying || (isBodyTab && !activeBodyDocument)"
              max-height="500px"
              @update:expand-depth="currentExpandDepth = $event"
              @copy="copyContent"
            >
              <template #toolbar-actions-before>
                <button
                  v-if="activeTab === 'request-headers' || activeTab === 'request-body'"
                  :title="curlCopied ? t('ui.curlCopied') : t('ui.copyCurl')"
                  class="rounded p-1 text-muted-foreground transition-colors hover:bg-muted"
                  :disabled="curlCopying"
                  @click="copyCurlCommand"
                >
                  <Check
                    v-if="curlCopied"
                    class="h-3.5 w-3.5 text-green-500"
                  />
                  <Terminal
                    v-else
                    class="h-3.5 w-3.5"
                    :class="{ 'animate-pulse': curlCopying }"
                  />
                </button>
                <button
                  v-if="isBodyTab"
                  :title="conversationActive ? t('ui.switchToJsonView') : t('ui.switchToConversationView')"
                  class="rounded p-1 transition-colors"
                  :class="activeBodyDocument || conversationActive
                    ? 'text-muted-foreground hover:bg-muted'
                    : 'cursor-not-allowed text-muted-foreground/40'"
                  :disabled="!activeBodyDocument && !conversationActive"
                  @click="contentViewMode = conversationActive || !activeBodyDocument ? 'json' : 'conversation'"
                >
                  <Code2
                    v-if="conversationActive"
                    class="h-3.5 w-3.5"
                  />
                  <MessageSquareText
                    v-else
                    class="h-3.5 w-3.5"
                  />
                </button>
                <button
                  v-if="isHeaderTab && showDataSourceToggle"
                  :title="t('ui.compare')"
                  class="rounded p-1 transition-colors"
                  :class="toggleClass(viewMode === 'compare')"
                  @click="viewMode = 'compare'"
                >
                  <Columns2 class="h-3.5 w-3.5" />
                </button>
                <template v-if="showDataSourceToggle">
                  <div class="mx-0.5 h-3.5 w-px bg-border" />
                  <button
                    v-for="option in DATA_SOURCE_OPTIONS"
                    :key="option.source"
                    :title="t(option.title)"
                    class="rounded p-1 transition-colors"
                    :class="toggleClass(viewMode !== 'compare' && dataSource === option.source)"
                    @click="setDataSource(option.source)"
                  >
                    <component
                      :is="option.icon"
                      class="h-3.5 w-3.5"
                    />
                  </button>
                </template>
                <div class="mx-0.5 h-3.5 w-px bg-border" />
              </template>

              <div class="mt-2">
                <div
                  v-if="isActiveBodyLoading"
                  class="p-4"
                >
                  <Skeleton class="h-32 w-full" />
                </div>
                <div
                  v-else-if="activeBodyLoadErrorVisible"
                  class="m-4 rounded-lg border border-destructive/30 bg-destructive/5 p-4 text-sm text-destructive"
                >
                  <div class="flex items-start gap-2">
                    <AlertTriangle class="mt-0.5 h-4 w-4 flex-shrink-0" />
                    <span>{{ bodyLoadError || formatStoredBodyLoadError(activeBodyErrorCode) }}</span>
                  </div>
                  <Button
                    v-if="activeBodyErrorCode !== 'too_large' && activeBodyErrorCode !== 'decode_failed'"
                    variant="outline"
                    size="sm"
                    class="mt-3 h-8 border-destructive/40 text-destructive hover:bg-destructive/10 hover:text-destructive"
                    @click="retryBodyContentLoad"
                  >
                    <RefreshCw class="mr-1.5 h-3.5 w-3.5" /> {{ t('common.retry') }}
                  </Button>
                </div>
                <RequestHeadersContent
                  v-else-if="viewMode === 'compare' && activeSides"
                  :detail="detail"
                  :view-mode="viewMode"
                  :data-source="dataSource"
                  :current-header-data="activeJsonData"
                  :current-expand-depth="currentExpandDepth"
                  :has-provider-headers="showDataSourceToggle"
                  :header-stats="headerStats"
                  :is-dark="isDark"
                  :client-headers="detail[activeSides.client]"
                  :provider-headers="detail[activeSides.provider]"
                  :client-label="t(activeTab === 'request-headers' ? 'ui.clientRequestHeaders' : 'ui.clientResponseHeaders')"
                  :provider-label="t(activeTab === 'request-headers' ? 'ui.providerRequestHeaders' : 'ui.providerResponseHeaders')"
                  :empty-message="t(activeTabDef.empty)"
                />
                <BodyConversationContent
                  v-else-if="conversationActive"
                  :body-document="activeBodyDocument"
                  :kind="activeTab === 'request-body' ? 'request' : 'response'"
                  :api-format="currentBodyApiFormat"
                  :empty-message="t(activeTabDef.empty)"
                  @load-error="handleBodyDocumentError"
                />
                <JsonContent
                  v-else
                  :data="activeJsonData"
                  :body-document="activeBodyDocument"
                  :view-mode="viewMode"
                  :expand-depth="currentExpandDepth"
                  :is-dark="isDark"
                  :empty-message="t(activeTabDef.empty)"
                  @load-error="handleBodyDocumentError"
                />
              </div>
            </JsonContentPanel>
          </div>
        </Card>
      </div>
    </div>
  </Drawer>

  <ReplayDialog
    :is-open="replayDialogOpen"
    :request-id="requestId"
    :detail="detail"
    @close="replayDialogOpen = false"
  />
</template>

<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, shallowRef, watch } from 'vue'
import axios from 'axios'
import { AlertTriangle, Check, Code2, Columns2, MessageSquareText, Monitor, Play, RefreshCw, Server, Terminal, X } from 'lucide-vue-next'
import { useI18n } from '@/i18n'
import type { MessageKey } from '@/i18n/messages'
import Badge from '@/components/ui/badge.vue'
import Button from '@/components/ui/button.vue'
import Card from '@/components/ui/card.vue'
import Drawer from '@/components/ui/drawer/Drawer.vue'
import Skeleton from '@/components/ui/skeleton.vue'
import { useClipboard } from '@/composables/useClipboard'
import { useDarkMode } from '@/composables/useDarkMode'
import { useToast } from '@/composables/useToast'
import { dashboardApi, type RequestBodyField, type RequestDetail } from '@/api/dashboard'
import type { ImageProgress, RequestTrace } from '@/api/requestTrace'
import { formatApiFormat } from '@/api/endpoints/types/api-format'
import { formatDateTimeFull, formatShortRequestId } from '@/utils/format'
import { log } from '@/utils/logger'
import type { UsageRecord } from '../types'
import { resolveDisplayRequestStatus } from '../utils/status'
import { isCyberPolicyError } from '../utils/cyberError'
import { mergeUsageRecordErrorMessage, parseUsageTimestampMs } from '../utils/recordSync'
import { formatRequestBodyLoadError, formatStoredBodyLoadError } from '../utils/body-load-error'
import { BodyDocument } from '../utils/body-document'
import { BodyDocumentError, MAX_BODY_BYTES } from '../utils/body-document-protocol'
import {
  asRecord,
  detailCacheCreation1hTokens,
  detailCacheCreation5mTokens,
  detailEffectiveInputTokens,
  detailTotalCost,
  formatMetadataDisplayValue,
  getCaseInsensitiveString,
  getNestedString,
  hasContent,
  mapTraceFinalStatusToRequestStatus,
  resolveRequestStateStatus,
  resolveRequestStateStatusFromDetail,
  type RequestStateStatus,
} from '../utils/requestDetailDisplay'
import BodyConversationContent from './RequestDetailDrawer/BodyConversationContent.vue'
import JsonContent from './RequestDetailDrawer/JsonContent.vue'
import RequestHeadersContent from './RequestDetailDrawer/RequestHeadersContent.vue'
import HorizontalRequestTimeline from './HorizontalRequestTimeline.vue'
import JsonContentPanel from './JsonContentPanel.vue'
import ReplayDialog from './ReplayDialog.vue'
import RequestCostOverviewCard from './RequestCostOverviewCard.vue'
import UsageModelDisplay from './UsageModelDisplay.vue'
import UsageRecordStatusBadge from './UsageRecordStatusBadge.vue'

const props = defineProps<{
  isOpen: boolean
  requestId: string | null
  summaryRecord?: UsageRecord | null
}>()

const emit = defineEmits<{
  close: []
  requestState: [state: RequestStateUpdate]
}>()

/** Detail fields forwarded verbatim (null when absent) to the list row via `requestState`. */
const FORWARDED_DETAIL_FIELDS = {
  cacheCreationInputTokens: 'cache_creation_input_tokens',
  cacheReadInputTokens: 'cache_read_input_tokens',
  actualCost: 'actual_cost',
  routingGroupId: 'routing_group_id',
  routingGroupName: 'routing_group_name',
  firstByteTimeMs: 'first_byte_time_ms',
  isStream: 'is_stream',
  isWebSocket: 'is_websocket',
  websocketTransport: 'websocket_transport',
  usageAvailable: 'usage_available',
  usagePricingAvailable: 'usage_pricing_available',
  inputAudioTokens: 'input_audio_tokens',
  outputAudioTokens: 'output_audio_tokens',
  upstreamIsStream: 'upstream_is_stream',
  clientRequestedStream: 'client_requested_stream',
  clientIsStream: 'client_is_stream',
  apiFormat: 'api_format',
  endpointApiFormat: 'endpoint_api_format',
  hasFormatConversion: 'has_format_conversion',
  chatPiiRedaction: 'chat_pii_redaction',
} as const satisfies Record<string, keyof RequestDetail>

/** Model facts forwarded only when non-empty. */
const FORWARDED_MODEL_FIELDS = {
  targetModel: 'target_model',
  requestedReasoningEffort: 'requested_reasoning_effort',
  reasoningEffort: 'reasoning_effort',
  serviceTier: 'service_tier',
  actualServiceTier: 'actual_service_tier',
  responseModel: 'response_model',
} as const

type RequestStateUpdate = {
  [K in keyof typeof FORWARDED_DETAIL_FIELDS]?: RequestDetail[(typeof FORWARDED_DETAIL_FIELDS)[K]] | null
} & {
  [K in keyof typeof FORWARDED_MODEL_FIELDS]?: string | null
} & {
  id: string
  requestId?: string | null
  status?: RequestStateStatus
  statusCode?: number | null
  inputTokens?: number | null
  effectiveInputTokens?: number | null
  outputTokens?: number | null
  totalTokens?: number | null
  cacheCreationEphemeral5mInputTokens?: number | null
  cacheCreationEphemeral1hInputTokens?: number | null
  cost?: number | null
  billingMultiplier?: number | null
  billingCost?: number | null
  responseTimeMs?: number | null
  imageProgress?: ImageProgress | null
  errorMessage?: string | null
  updatedAt?: string | null
}

type TabName = 'request-headers' | 'request-body' | 'response-headers' | 'response-body' | 'metadata'
type DataSource = 'client' | 'provider'
type SideField = 'request_headers' | 'provider_request_headers' | 'client_response_headers' | 'response_headers' | RequestBodyField
interface TabSides { client: SideField, provider: SideField, preferred: DataSource }

const TABS: Array<{ name: TabName, label: MessageKey, empty: MessageKey, sides?: TabSides }> = [
  { name: 'request-headers', label: 'ui.requestHeaders', empty: 'ui.noRequestHeaders1eaacce', sides: { client: 'request_headers', provider: 'provider_request_headers', preferred: 'provider' } },
  { name: 'request-body', label: 'ui.requestBody', empty: 'ui.noRequestBodyInformation', sides: { client: 'request_body', provider: 'provider_request_body', preferred: 'provider' } },
  { name: 'response-headers', label: 'ui.responseHeaders', empty: 'ui.noResponseHeadersaf5d1b5', sides: { client: 'client_response_headers', provider: 'response_headers', preferred: 'client' } },
  { name: 'response-body', label: 'ui.responseBody', empty: 'ui.noResponseBodyInformation', sides: { client: 'client_response_body', provider: 'response_body', preferred: 'client' } },
  { name: 'metadata', label: 'ui.metadata', empty: 'ui.noMetadata' },
]
// Lightweight tabs first so opening the drawer does not trigger a large body load.
const INITIAL_TAB_ORDER: TabName[] = ['request-headers', 'response-headers', 'metadata', 'request-body', 'response-body']
const DATA_SOURCE_OPTIONS = [
  { source: 'client', title: 'ui.client', icon: Monitor },
  { source: 'provider', title: 'nav.providers', icon: Server },
] as const
const HEADER_MODEL_FIELDS = ['model', 'target_model', 'response_model', 'request_type', 'requested_reasoning_effort', 'reasoning_effort', 'service_tier'] as const
const FINAL_PROVIDER_FIELDS = new Set<string>(['target_model', 'response_model', 'reasoning_effort', 'service_tier', 'actual_service_tier'])
type ModelField = (typeof HEADER_MODEL_FIELDS)[number] | 'actual_service_tier' | 'model_version'
const TERMINAL_STATUSES: Array<string | undefined> = ['completed', 'failed', 'cancelled']
const SUCCESS_STATUSES: Array<string | undefined> = ['completed', 'cancelled']


const { t } = useI18n()
const { isDark } = useDarkMode()
const { copyToClipboard } = useClipboard()
const { error: showBodyError } = useToast()

const loading = ref(false)
const error = ref<string | null>(null)
const detail = shallowRef<RequestDetail | null>(null)
const timelineRef = ref<InstanceType<typeof HorizontalRequestTimeline> | null>(null)
const showTimeline = ref(false)
const replayDialogOpen = ref(false)
const activeTab = ref<TabName>('request-body')
const viewMode = ref<'compare' | 'formatted' | 'raw'>('formatted')
const contentViewMode = ref<'json' | 'conversation'>('json')
const dataSource = ref<DataSource>('provider')
const currentExpandDepth = ref(0)
const copiedTab = ref<TabName | null>(null)
const curlCopying = ref(false)
const curlCopied = ref(false)
const autoRefreshing = ref(false)
let autoRefreshTimer: ReturnType<typeof setInterval> | null = null
let timelineMountTimer: ReturnType<typeof setTimeout> | null = null
let loadDetailRequestId = 0
let loadDetailInFlight = false

const fullRequestId = computed(() => detail.value?.request_id || detail.value?.id || '-')
const headerFacts = computed(() => detail.value && [
  formatShortRequestId(fullRequestId.value),
  formatDateTimeFull(detail.value.created_at, 'N/A'),
  formatApiFormat(detail.value.api_format),
  `${t('ui.users')} ${detail.value.user?.username || 'Unknown'}`,
])

const traceTimelineRequestId = computed(() => {
  const d = detail.value
  return d?.request_id?.trim() || d?.id?.trim()
    || getNestedString(asRecord(d?.trace), 'trace_id')
    || getNestedString(asRecord(d?.metadata), 'trace_id')
    || getCaseInsensitiveString(asRecord(d?.request_headers), 'x-trace-id')
    || null
})

// ---- Header model facts: merge the list row (summary) with the lightweight detail ----

let modelSnapshotRevision = 0
const summaryModelRevision = ref(0)
const detailModelRevision = ref(0)

watch(
  () => [props.requestId, props.summaryRecord?.status, props.summaryRecord?.updated_at, props.summaryRecord?.model_version, props.summaryRecord?.actual_service_tier, ...HEADER_MODEL_FIELDS.map(field => props.summaryRecord?.[field])],
  () => { summaryModelRevision.value = ++modelSnapshotRevision },
  { immediate: true },
)

function updatedAtMs(source: UsageRecord | RequestDetail | null | undefined): number | null {
  return source?.updated_at?.trim() ? parseUsageTimestampMs(source.updated_at) : null
}

/** `undefined` = field not provided; `null` = explicitly empty. */
function readModelField(source: UsageRecord | RequestDetail | null | undefined, field: ModelField): string | null | undefined {
  const value = (source as Record<string, unknown> | null | undefined)?.[field]
  if (value === null) return null
  return typeof value === 'string' ? value.trim() || null : undefined
}

// A summary null is usually only a lightweight-contract placeholder, so a populated
// detail value still wins — except for final-provider facts when the summary is newer.
function summaryNullIsNewer(field: ModelField, nextDetail: RequestDetail | null | undefined): boolean {
  const summary = props.summaryRecord
  if (!FINAL_PROVIDER_FIELDS.has(field) || !summary) return false
  const [summaryAt, detailAt] = [updatedAtMs(summary), updatedAtMs(nextDetail)]
  if (summaryAt != null && detailAt != null && summaryAt !== detailAt) return summaryAt > detailAt
  // A terminal list row is a complete final-provider snapshot.
  return summaryModelRevision.value > detailModelRevision.value || TERMINAL_STATUSES.includes(summary.status)
}

function resolveModelField(field: ModelField, nextDetail: RequestDetail | null | undefined): string | null | undefined {
  const summaryValue = readModelField(props.summaryRecord, field)
  if (summaryValue) return summaryValue
  const detailValue = readModelField(nextDetail, field)
  if (detailValue) return summaryValue === null && summaryNullIsNewer(field, nextDetail) ? null : detailValue
  return summaryValue === null || detailValue === null ? null : undefined
}

const detailForCurrentRequest = computed(() => (
  detailMatchesRequestId(detail.value, props.requestId) ? detail.value : null
))

/** Which snapshot's error is authoritative; `null` means merge both. */
const authoritativeErrorSource = computed<'summary' | 'detail' | null>(() => {
  const summary = props.summaryRecord
  const current = detailForCurrentRequest.value
  if (!summary || !current) return null
  const summaryStatus = resolveRequestStateStatus(summary.status, summary.status_code, summary.error_message)
  const detailStatus = resolveRequestStateStatusFromDetail(current)
  const [summaryAt, detailAt] = [updatedAtMs(summary), updatedAtMs(current)]
  if (summaryAt != null && detailAt != null) {
    if (detailAt > summaryAt && TERMINAL_STATUSES.includes(detailStatus)) return 'detail'
    if (summaryAt > detailAt && TERMINAL_STATUSES.includes(summaryStatus)) return 'summary'
  }
  // A successful terminal snapshot clears a failure from the other source. A generic
  // failed detail stays non-authoritative so it cannot flash away a resolved Cyber refusal.
  const detailSucceeded = SUCCESS_STATUSES.includes(detailStatus)
  const summarySucceeded = SUCCESS_STATUSES.includes(summaryStatus)
  if (detailSucceeded && summarySucceeded) {
    return detailModelRevision.value >= summaryModelRevision.value ? 'detail' : 'summary'
  }
  return detailSucceeded ? 'detail' : summarySucceeded ? 'summary' : null
})

const headerModelRecord = computed(() => {
  const summary = props.summaryRecord
  const current = detailForCurrentRequest.value
  if (!summary && !current) return null
  const source = authoritativeErrorSource.value
  const facts = Object.fromEntries(HEADER_MODEL_FIELDS.map(field => [field, resolveModelField(field, current)])) as
    Record<(typeof HEADER_MODEL_FIELDS)[number], string | null | undefined>
  return {
    ...facts,
    model: facts.model ?? '-',
    error_message: source === 'summary'
      ? mergeUsageRecordErrorMessage(undefined, summary?.error_message, { authoritative: true })
      : mergeUsageRecordErrorMessage(summary?.error_message, current?.error_message, { authoritative: source === 'detail' }),
  }
})

const detailCyberPolicyError = computed(() => {
  const current = detailForCurrentRequest.value
  const summaryErrors = [props.summaryRecord?.error_message]
  const detailErrors = [current?.error_message, current?.upstream_error, current?.failure_summary, current?.response_body]
  const source = authoritativeErrorSource.value
  return isCyberPolicyError(source === 'summary' ? summaryErrors : source === 'detail' ? detailErrors : [...summaryErrors, ...detailErrors])
})

// ---- requestState emission ----

function emitDetailRequestState(next: RequestDetail) {
  if (!props.requestId) return
  const forwarded = Object.fromEntries((Object.entries(FORWARDED_DETAIL_FIELDS) as Array<[string, keyof RequestDetail]>)
    .map(([key, field]) => [key, next[field] ?? null]))
  const modelFacts = Object.fromEntries((Object.entries(FORWARDED_MODEL_FIELDS) as Array<[string, ModelField]>)
    .map(([key, field]) => [key, resolveModelField(field, next)])
    .filter(([, value]) => value))
  emit('requestState', {
    ...forwarded,
    ...modelFacts,
    id: props.requestId,
    requestId: next.request_id || next.id || null,
    status: resolveRequestStateStatusFromDetail(next),
    statusCode: next.status_code ?? undefined,
    inputTokens: next.input_tokens ?? next.tokens?.input ?? null,
    effectiveInputTokens: detailEffectiveInputTokens(next),
    outputTokens: next.output_tokens ?? next.tokens?.output ?? null,
    totalTokens: next.total_tokens ?? next.tokens?.total ?? null,
    cacheCreationEphemeral5mInputTokens: detailCacheCreation5mTokens(next),
    cacheCreationEphemeral1hInputTokens: detailCacheCreation1hTokens(next),
    cost: detailTotalCost(next),
    billingMultiplier: next.billing_multiplier,
    billingCost: next.billing_cost,
    responseTimeMs: next.response_time_ms ?? undefined,
    errorMessage: next.error_message ?? undefined,
    updatedAt: next.updated_at ?? undefined,
  })
}

function handleTraceState(state: {
  finalStatus?: RequestTrace['final_status'] | null
  statusCode?: number | null
  latencyMs?: number | null
  imageProgress?: ImageProgress | null
  errorMessage?: string | null
}) {
  if (!props.requestId) return
  const status = resolveRequestStateStatus(mapTraceFinalStatusToRequestStatus(state.finalStatus), state.statusCode, state.errorMessage)
  if (!status && !state.imageProgress && state.statusCode == null && state.latencyMs == null) return
  emit('requestState', {
    id: props.requestId,
    requestId: detail.value?.request_id || detail.value?.id || null,
    status: state.imageProgress?.phase === 'failed' ? 'failed' : status,
    statusCode: state.statusCode ?? undefined,
    responseTimeMs: state.latencyMs ?? undefined,
    imageProgress: state.imageProgress ?? null,
    errorMessage: state.errorMessage ?? undefined,
  })
}

// ---- Tabs and client/provider data sources ----

function isAvailable(field: SideField): boolean {
  const record = detail.value as Record<string, unknown> | null
  return Boolean(record?.[`has_${field}`]) || hasContent(record?.[field])
}

/** The requested side when it has data, otherwise the other side. */
function resolveSide(sides: TabSides, source: DataSource): DataSource {
  const other = source === 'client' ? 'provider' : 'client'
  return isAvailable(sides[source]) || !isAvailable(sides[other]) ? source : other
}

function defaultDataSource(tab: TabName): DataSource {
  const sides = TABS.find(def => def.name === tab)?.sides
  return sides ? resolveSide(sides, sides.preferred) : dataSource.value
}

const metadataPanelData = computed(() => {
  const d = detail.value
  if (!d) return null
  const merged: Record<string, unknown> = hasContent(d.metadata) ? { ...d.metadata } : {}
  for (const key of ['routing', 'body_capture', 'trace', 'settlement'] as const) {
    if (hasContent(d[key])) merged[key] = d[key]
  }
  return hasContent(merged) ? formatMetadataDisplayValue(merged) as Record<string, unknown> : null
})

const visibleTabs = computed(() => detail.value
  ? TABS.filter(tab => tab.sides
    ? isAvailable(tab.sides.client) || isAvailable(tab.sides.provider)
    : hasContent(metadataPanelData.value))
  : [])

const activeTabDef = computed(() => TABS.find(tab => tab.name === activeTab.value) ?? TABS[0])
const activeSides = computed(() => activeTabDef.value.sides)
const isHeaderTab = computed(() => activeTab.value === 'request-headers' || activeTab.value === 'response-headers')
const isBodyTab = computed(() => activeTab.value === 'request-body' || activeTab.value === 'response-body')
const conversationActive = computed(() => isBodyTab.value && contentViewMode.value === 'conversation')
const activeField = computed(() => activeSides.value?.[resolveSide(activeSides.value, dataSource.value)] ?? null)
const activeBodyField = computed(() => (isBodyTab.value ? activeField.value as RequestBodyField : null))

const activeJsonData = computed(() => {
  if (activeTab.value === 'metadata') return metadataPanelData.value
  return isHeaderTab.value && activeField.value ? detail.value?.[activeField.value] ?? null : null
})

// Request tabs offer a source toggle whenever provider data exists; response tabs need both sides.
const showDataSourceToggle = computed(() => {
  const sides = activeSides.value
  return Boolean(sides && isAvailable(sides.provider) && (sides.preferred === 'provider' || isAvailable(sides.client)))
})

const headerStats = computed(() => {
  const counts = { added: 0, modified: 0, removed: 0, unchanged: 0 }
  const sides = activeSides.value
  const client = sides && asRecord(detail.value?.[sides.client])
  const provider = sides && asRecord(detail.value?.[sides.provider])
  if (activeTab.value === 'response-headers' ? !client || !provider : !client && !provider) return counts
  const [left, right] = [client ?? {}, provider ?? {}]
  for (const key of new Set([...Object.keys(left), ...Object.keys(right)])) {
    counts[!(key in right) ? 'removed' : !(key in left) ? 'added' : left[key] === right[key] ? 'unchanged' : 'modified']++
  }
  return counts
})

const currentBodyApiFormat = computed(() => {
  const d = detail.value
  if (!d) return undefined
  return dataSource.value === 'provider' ? d.endpoint_api_format || d.api_format : d.api_format || d.endpoint_api_format
})

watch(activeTab, (tab) => {
  if (!isHeaderTab.value && viewMode.value === 'compare') viewMode.value = 'formatted'
  if (!isBodyTab.value) contentViewMode.value = 'json'
  dataSource.value = defaultDataSource(tab)
})

function setDataSource(source: DataSource) {
  dataSource.value = source
  if (viewMode.value === 'compare') viewMode.value = 'formatted'
}

function toggleClass(active: boolean) {
  return active ? 'bg-primary text-primary-foreground' : 'text-muted-foreground hover:bg-muted'
}

// ---- On-demand body documents (at most two cached, bounded by decoded bytes) ----

const bodyLoading = ref(false)
const bodyLoadError = ref<string | null>(null)
const bodyCopying = ref(false)
const bodyDocuments = shallowRef(new Map<RequestBodyField, BodyDocument>())
const bodyLoadFailures = new Map<RequestBodyField, string>()
let bodyLoadController: AbortController | null = null
let bodyLoadRequestId = 0

const activeBodyDocument = computed(() => (
  activeBodyField.value ? bodyDocuments.value.get(activeBodyField.value) ?? null : null
))
const activeBodyErrorCode = computed(() => (
  activeBodyField.value ? detail.value?.body_load_error_codes?.[activeBodyField.value] : undefined
))
const isActiveBodyLoading = computed(() => bodyLoading.value && activeBodyField.value !== null && !activeBodyDocument.value)
const activeBodyLoadErrorVisible = computed(() => Boolean(
  activeBodyField.value && !activeBodyDocument.value
  && (bodyLoadError.value || detail.value?.body_load_errors?.[activeBodyField.value]),
))

watch([activeBodyField, () => props.isOpen, () => detail.value?.id], () => {
  cancelBodyContentLoad()
  void ensureBodyContentLoaded()
})

function setBodyDocuments(update: (documents: Map<RequestBodyField, BodyDocument>) => void) {
  const documents = new Map(bodyDocuments.value)
  update(documents)
  bodyDocuments.value = documents
}

function patchBodyLoadState(field: RequestBodyField, failed: boolean, code?: 'too_large' | 'decode_failed') {
  if (!detail.value) return
  detail.value = {
    ...detail.value,
    ...(failed ? {} : { body_load_errors: { ...detail.value.body_load_errors, [field]: false } }),
    body_load_error_codes: { ...detail.value.body_load_error_codes, [field]: code },
  }
}

async function ensureBodyContentLoaded() {
  const field = activeBodyField.value
  const usageId = props.requestId
  const current = detail.value
  if (!props.isOpen || !field || !current || !detailMatchesRequestId(current, usageId) || bodyLoading.value) return
  const cached = bodyDocuments.value.get(field)
  if (cached) {
    // Re-insert to mark as most recently used.
    setBodyDocuments(documents => { documents.delete(field); documents.set(field, cached) })
    return
  }
  if (!isAvailable(field)) return
  const previousFailure = bodyLoadFailures.get(field)
  if (previousFailure) {
    bodyLoadError.value = previousFailure
    return
  }

  const requestId = ++bodyLoadRequestId
  const controller = new AbortController()
  const isStale = () => requestId !== bodyLoadRequestId || controller.signal.aborted
  bodyLoadController = controller
  bodyLoading.value = true
  bodyLoadError.value = null
  try {
    const response = await dashboardApi.getRequestBody(current.id, field, controller.signal)
    const document = await BodyDocument.load(response.bytes, response.encoding, controller.signal)
    if (isStale() || !props.isOpen || !detailMatchesRequestId(detail.value, usageId)) {
      document.dispose()
      return
    }
    setBodyDocuments((documents) => {
      let cachedBytes = document.byteLength + [...documents.values()].reduce((total, doc) => total + doc.byteLength, 0)
      for (const [cachedField, existing] of documents) {
        if (documents.size < 2 && cachedBytes <= MAX_BODY_BYTES) break
        existing.dispose()
        documents.delete(cachedField)
        cachedBytes -= existing.byteLength
      }
      documents.set(field, document)
    })
    patchBodyLoadState(field, false)
  } catch (err) {
    if (isStale() || axios.isCancel(err)) return
    log.error('Failed to load request bodies:', err)
    bodyLoadError.value = formatRequestBodyLoadError(err)
    bodyLoadFailures.set(field, bodyLoadError.value)
    const code = err instanceof BodyDocumentError ? err.code
      : axios.isAxiosError(err) ? err.response?.headers?.['x-aether-body-error'] : undefined
    if (code === 'too_large' || code === 'decode_failed') patchBodyLoadState(field, true, code)
  } finally {
    if (requestId === bodyLoadRequestId) {
      bodyLoading.value = false
      bodyLoadController = null
    }
  }
}

function handleBodyDocumentError(err: unknown) {
  const field = activeBodyField.value
  if (!field) return
  setBodyDocuments((documents) => {
    documents.get(field)?.dispose()
    documents.delete(field)
  })
  bodyLoadError.value = formatRequestBodyLoadError(err)
  bodyLoadFailures.set(field, bodyLoadError.value)
}

function retryBodyContentLoad() {
  if (activeBodyField.value) bodyLoadFailures.delete(activeBodyField.value)
  bodyLoadError.value = null
  void ensureBodyContentLoaded()
}

function cancelBodyContentLoad() {
  ++bodyLoadRequestId
  bodyLoadController?.abort()
  bodyLoadController = null
  bodyLoading.value = false
  bodyLoadError.value = null
}

function resetBodyContentState() {
  cancelBodyContentLoad()
  for (const document of bodyDocuments.value.values()) document.dispose()
  bodyDocuments.value = new Map()
  bodyLoadFailures.clear()
}

// ---- Detail loading and auto refresh ----

function detailMatchesRequestId(candidate: RequestDetail | null | undefined, requestId: string | null | undefined): boolean {
  return Boolean(candidate && requestId && (candidate.id === requestId || candidate.request_id === requestId))
}

function clearTimelineMountTimer() {
  if (timelineMountTimer) clearTimeout(timelineMountTimer)
  timelineMountTimer = null
}

watch([() => props.isOpen, () => props.requestId], async ([isOpen, requestId]) => {
  if (isOpen && requestId) {
    if (!detailMatchesRequestId(detail.value, requestId)) detail.value = null
    await loadDetail(requestId)
  } else if (!isOpen) {
    stopAutoRefresh()
    showTimeline.value = false
    clearTimelineMountTimer()
    resetBodyContentState()
    detail.value = null
    activeTab.value = 'request-headers'
    ++loadDetailRequestId
    loadDetailInFlight = false
  }
})

async function loadDetail(id: string, silent = false) {
  if (silent && loadDetailInFlight) return
  const requestId = ++loadDetailRequestId
  loadDetailInFlight = true
  if (!silent) {
    if (!detailMatchesRequestId(detail.value, id)) detail.value = null
    loading.value = true
    showTimeline.value = false
    clearTimelineMountTimer()
    resetBodyContentState()
  }
  error.value = null
  try {
    const response = await dashboardApi.getRequestDetail(id, { includeBodies: false, cacheTtlMs: silent ? 0 : 5_000 })
    if (requestId !== loadDetailRequestId) return

    const previous = detail.value
    const previousKey = previous?.request_id || previous?.id
    const sameRequest = Boolean(previousKey) && previousKey === (response.request_id || response.id)
    // A request that just left pending/streaming has new body snapshots.
    const bodySnapshotChanged = sameRequest && ['pending', 'streaming'].includes(previous?.status ?? '') && previous?.status !== response.status
    const preserveBodies = sameRequest && !bodySnapshotChanged
    const next: RequestDetail = {
      ...response,
      status: resolveRequestStateStatusFromDetail(response) ?? response.status,
      body_load_errors: preserveBodies ? previous?.body_load_errors : response.body_load_errors,
      body_load_error_codes: preserveBodies ? previous?.body_load_error_codes : response.body_load_error_codes,
    }
    for (const field of ['request_body', 'provider_request_body', 'response_body', 'client_response_body'] as const) {
      next[field] = preserveBodies ? previous?.[field] : undefined
    }
    detailModelRevision.value = ++modelSnapshotRevision
    detail.value = next
    if (!preserveBodies) resetBodyContentState()
    emitDetailRequestState(next)

    if (!silent) {
      const visible = visibleTabs.value.map(tab => tab.name)
      const preferred = INITIAL_TAB_ORDER.find(name => visible.includes(name))
      if (preferred) activeTab.value = preferred
      clearTimelineMountTimer()
      timelineMountTimer = setTimeout(() => { showTimeline.value = true }, 120)
    }
    if (!silent || !sameRequest) dataSource.value = defaultDataSource(activeTab.value)
    if (bodySnapshotChanged) void nextTick().then(ensureBodyContentLoaded)
    if (silent) timelineRef.value?.refresh()

    if (props.isOpen) {
      if (isRequestCompleted()) stopAutoRefresh()
      else if (!silent) startAutoRefresh()
    }
  } catch (err) {
    if (requestId !== loadDetailRequestId) return
    log.error('Failed to load request detail:', err)
    if (!silent) error.value = t('ui.failedToLoadRequestDetails')
  } finally {
    if (requestId === loadDetailRequestId) {
      if (!silent) loading.value = false
      loadDetailInFlight = false
    }
  }
}

function handleClose() {
  stopAutoRefresh()
  emit('close')
}

function isRequestCompleted(): boolean {
  if (!detail.value?.status) return true
  const status = resolveDisplayRequestStatus(detail.value)
  return status !== 'pending' && status !== 'streaming'
}

function stopAutoRefresh() {
  if (autoRefreshTimer) clearInterval(autoRefreshTimer)
  autoRefreshTimer = null
  autoRefreshing.value = false
}

function canAutoRefresh() {
  return !document.hidden && Boolean(props.requestId) && props.isOpen
}

function startAutoRefresh() {
  autoRefreshing.value = Boolean(autoRefreshTimer) || canAutoRefresh()
  if (autoRefreshTimer || !autoRefreshing.value) return
  autoRefreshTimer = setInterval(async () => {
    if (!canAutoRefresh() || !props.requestId) return stopAutoRefresh()
    await loadDetail(props.requestId, true)
    if (isRequestCompleted()) stopAutoRefresh()
  }, 1000)
}

/** Completed: one silent refresh. In progress: toggle auto refresh. */
async function refreshDetail() {
  if (!props.requestId) return
  const completed = isRequestCompleted()
  if (!completed && autoRefreshing.value) return stopAutoRefresh()
  if (!completed) autoRefreshing.value = true
  await loadDetail(props.requestId, true)
  if (completed) return
  if (isRequestCompleted()) stopAutoRefresh()
  else startAutoRefresh()
}

function handleVisibilityChange() {
  if (document.hidden) stopAutoRefresh()
}

onMounted(() => document.addEventListener('visibilitychange', handleVisibilityChange))

onBeforeUnmount(() => {
  document.removeEventListener('visibilitychange', handleVisibilityChange)
  stopAutoRefresh()
  clearTimelineMountTimer()
  loadDetailRequestId += 1
  loadDetailInFlight = false
  resetBodyContentState()
})

// ---- Copy actions ----

async function copyContent() {
  const tab = activeTab.value
  if (!detail.value || viewMode.value === 'compare' || bodyCopying.value) return
  const usageId = detail.value.id
  const document = activeBodyDocument.value
  bodyCopying.value = true
  try {
    let text: string
    if (document) {
      text = await document.copy(conversationActive.value
        ? { kind: tab === 'request-body' ? 'request' : 'response', apiFormat: currentBodyApiFormat.value }
        : undefined)
    } else {
      if (activeJsonData.value == null) return
      text = JSON.stringify(activeJsonData.value, null, 2)
    }
    if (!props.isOpen || detail.value?.id !== usageId) return
    if (await copyToClipboard(text, false)) {
      copiedTab.value = tab
      setTimeout(() => { if (copiedTab.value === tab) copiedTab.value = null }, 2000)
    } else {
      showBodyError('复制失败，请检查剪贴板权限后重试。')
    }
  } catch (err) {
    if (props.isOpen && detail.value?.id === usageId) showBodyError(formatRequestBodyLoadError(err))
  } finally {
    bodyCopying.value = false
  }
}

async function copyCurlCommand() {
  if (!props.requestId || curlCopying.value) return
  curlCopying.value = true
  try {
    const { curl } = await dashboardApi.getCurlData(props.requestId)
    if (curl) {
      copyToClipboard(curl, false)
      curlCopied.value = true
      setTimeout(() => { curlCopied.value = false }, 2000)
    }
  } catch (err) {
    log.error('Failed to generate cURL command:', err)
  } finally {
    curlCopying.value = false
  }
}
</script>

<style scoped>
/* Child cards merge into the panel toolbar: no own border/radius. */
.content-block :deep(.rounded-2xl) {
  border: none !important;
  border-radius: 0 !important;
  box-shadow: none !important;
}
</style>

