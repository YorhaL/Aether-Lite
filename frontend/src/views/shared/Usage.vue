<template>
  <div class="space-y-6 pb-8">
    <Teleport
      to="#header-actions-right"
      defer
    >
      <button
        v-if="!hasScopedRecordFilters"
        class="flex h-9 w-9 items-center justify-center rounded-lg text-muted-foreground hover:text-foreground hover:bg-muted/50 transition"
        :title="statsExpanded ? t('ui.collapseUsageAnalysis') : t('ui.expandUsageAnalysis')"
        @click="statsExpanded = !statsExpanded"
      >
        <PanelTopClose
          v-if="statsExpanded"
          class="h-4 w-4"
        />
        <PanelTopOpen
          v-else
          class="h-4 w-4"
        />
      </button>
    </Teleport>

    <div
      v-if="statsExpanded && !hasScopedRecordFilters"
      class="space-y-4"
    >
      <div
        v-if="!isAdminPage"
        class="grid grid-cols-1 xl:grid-cols-2 gap-4"
      >
        <ActivityHeatmapCard
          :data="heatmap"
          :title="t('ui.myActiveDays')"
          :is-loading="heatmapLoading"
          :has-error="!!heatmapError"
        />
        <IntervalTimelineCard
          :title="`我的请求间隔（${intervalTimelineWindow}）`"
          :is-admin="false"
          :hours="intervalTimelineHours"
          :refresh-interval-ms="0"
        />
      </div>
      <div
        class="grid grid-cols-1 gap-4"
        :class="isAdminPage ? 'lg:grid-cols-3' : 'lg:grid-cols-2'"
      >
        <UsageStatsTable
          v-for="table in statsTables"
          :key="table.kind"
          :kind="table.kind"
          :items="table.items"
          :is-admin="authStore.canAccessAdmin"
        />
      </div>
    </div>

    <div
      v-if="hasScopedRecordFilters"
      class="flex flex-wrap items-center justify-between gap-2 text-xs text-muted-foreground"
    >
      <span>{{ overviewT('请求筛选结果', 'Filtered requests') }}</span>
      <Button
        variant="ghost"
        size="sm"
        class="h-8"
        @click="clearRecordFilters"
      >
        <X class="mr-1 h-3 w-3" />{{ overviewT('清除筛选', 'Clear filters') }}
      </Button>
    </div>

    <div
      v-if="isAdminPage && deepLinkChips.length"
      class="flex flex-wrap gap-2 text-xs"
    >
      <span
        v-for="chip in deepLinkChips"
        :key="chip.key"
        class="inline-flex max-w-full items-center gap-1 rounded border px-2 py-1"
      >
        <span class="min-w-0 break-all">{{ chip.label }}: {{ chip.value }}</span>
        <button
          type="button"
          class="flex h-5 w-5 shrink-0 items-center justify-center hover:text-primary"
          :aria-label="`${overviewT('清除', 'Clear')} ${chip.label}`"
          :title="`${overviewT('清除', 'Clear')} ${chip.label}`"
          @click="router.replace({ query: { ...route.query, [chip.key]: undefined, page: undefined } })"
        ><X class="h-3 w-3" /></button>
      </span>
    </div>

    <UsageRecordsTable
      :records="displayRecords"
      :is-admin="isAdminPage"
      :show-actual-cost="authStore.canAccessAdmin"
      :time-range="timeRange"
      :filters="filters"
      :available-users="availableUsers"
      :available-models="availableModels"
      :available-providers="availableProviders"
      :available-client-families="availableClientFamilies"
      :current-page="currentPage"
      :page-size="pageSize"
      :total-records="effectiveTotalRecords"
      :auto-refresh="autoRefresh"
      :hide-unknown-records="hideUnknownRecords"
      @update:time-range="updateTimeRange"
      @filter="updateFilter"
      @update:current-page="updatePage"
      @update:page-size="updatePage(1, $event)"
      @update:auto-refresh="autoRefresh = $event"
      @update:hide-unknown-records="updateHideUnknownRecords"
      @prefetch-detail="prefetchRequestDetail"
      @show-detail="showRequestDetail"
    />

    <RequestDetailDrawer
      v-if="isAdminPage"
      :is-open="detailModalOpen"
      :request-id="selectedRequestId"
      :summary-record="selectedRequestSummary"
      @close="closeRequestDetail"
      @request-state="handleDetailRequestState"
    />
  </div>
</template>

<script setup lang="ts">
import { computed, onMounted, reactive, ref, watch, watchEffect } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { useAsyncState, useDocumentVisibility, useIntervalFn, useLocalStorage } from '@vueuse/core'
import { PanelTopClose, PanelTopOpen, X } from 'lucide-vue-next'
import { useI18n } from '@/i18n'
import { useAuthStore } from '@/stores/auth'
import { usageApi } from '@/api/usage'
import { usersApi } from '@/api/users'
import { meApi } from '@/api/me'
import { dashboardApi } from '@/api/dashboard'
import { log } from '@/utils/logger'
import { useToast } from '@/composables/useToast'
import { Button } from '@/components/ui'
import { queryString, rangeFromQuery, presetRange } from '@/features/overview/query'
import { useOverviewI18n } from '@/features/overview/i18n'
import { attributionLabel } from '@/features/overview/format'
import UsageStatsTable from '@/features/usage/components/UsageStatsTable.vue'
import UsageRecordsTable from '@/features/usage/components/UsageRecordsTable.vue'
import ActivityHeatmapCard from '@/features/usage/components/ActivityHeatmapCard.vue'
import RequestDetailDrawer from '@/features/usage/components/RequestDetailDrawer.vue'
import IntervalTimelineCard from '@/features/usage/components/IntervalTimelineCard.vue'
import type { UserOption } from '@/features/usage/components/ServerUserSelector.vue'
import { useUsageData, type FilterParams } from '@/features/usage/composables/useUsageData'
import { getDateRangeFromPeriod } from '@/features/usage/composables/useDateRange'
import { applyUsageRecordDetailState, mergeUsageRecordSnapshot } from '@/features/usage/utils/recordSync'
import { isUsageRecordActive } from '@/features/usage/utils/status'
import {
  ALL,
  hasUnknownModelOrProvider,
  matchesUserRecordFilters,
  shouldUseServerUserRecordFilters,
  type UsageRecordFilters,
} from '@/features/usage/utils/recordFilterPolicy'
import type { DateRangeParams, FilterStatusValue, PeriodValue } from '@/features/usage/types'

const SELECT_FILTERS = ['user_id', 'model', 'provider', 'api_format', 'status', 'client_family'] as const
const TEXT_DEEP_LINKS = ['provider_id', 'api_key_id', 'request_id', 'attribution_kind', 'endpoint_kind', 'request_type'] as const
const DEEP_LINKS = [...TEXT_DEEP_LINKS, 'is_stream', 'has_format_conversion', 'slow_threshold_ms'] as const
// Admin breakdowns are scoped by these filters; user-side search/format/status may be filtered by the server.
const ANALYTICS_FILTERS: readonly string[] = ['user_id', 'model', 'provider']
const USER_SERVER_FILTERS: readonly string[] = ['search', 'api_format', 'status']
const PRESET_HOURS: Record<string, number> = { today: 24, yesterday: 48, last7days: 168, last30days: 720, last90days: 720 }

const route = useRoute()
const router = useRouter()
const { t } = useI18n()
const { t: overviewT } = useOverviewI18n()
const { warning } = useToast()
const authStore = useAuthStore()

const isAdminPage = computed(() => route.path.startsWith('/admin'))
const statsExpanded = useLocalStorage('usage-stats-expanded', true)
const hideUnknownRecords = useLocalStorage('usage-hide-unknown-records', false)
const autoRefresh = ref(false)
const visibility = useDocumentVisibility()
const isPageVisible = computed(() => visibility.value === 'visible')

const timeRange = ref<DateRangeParams>(getDateRangeFromPeriod('today'))
const currentPage = ref(1)
const pageSize = ref(20)
const filters = reactive<UsageRecordFilters>({
  search: '', user_id: ALL, model: ALL, provider: ALL, api_format: ALL, status: ALL, client_family: ALL,
})
/** Drill-down filters that only arrive through links (e.g. from the overview), shown as chips. */
const deepLink = reactive<Pick<FilterParams, typeof DEEP_LINKS[number]>>({})

const availableUsers = ref<UserOption[]>([])
const { state: heatmap, isLoading: heatmapLoading, error: heatmapError, execute: loadHeatmap } = useAsyncState(() => meApi.getActivityHeatmap(), null, {
  immediate: false,
  onError: error => log.error('加载热力图数据失败:', error),
})
const detailModalOpen = ref(false)
const selectedRequestId = ref<string | null>(null)

const {
  isLoadingRecords,
  modelStats,
  providerStats,
  apiFormatStats,
  currentRecords,
  totalRecords,
  availableModels,
  availableProviders,
  loadStats,
  loadRecords,
} = useUsageData({ isAdminPage })

const statsTables = computed(() => [
  { kind: 'model' as const, items: modelStats.value },
  ...(isAdminPage.value ? [{ kind: 'provider' as const, items: providerStats.value }] : []),
  { kind: 'api_format' as const, items: apiFormatStats.value },
])

const intervalTimelineHours = computed(() => {
  const { preset, start_date: start, end_date: end } = timeRange.value
  if (preset && PRESET_HOURS[preset]) return PRESET_HOURS[preset]
  const spanMs = new Date(`${end}T23:59:59`).getTime() - new Date(`${start}T00:00:00`).getTime()
  return start && end && spanMs >= 0 ? Math.min(720, Math.max(1, Math.ceil(spanMs / 3_600_000))) : 24
})
const intervalTimelineWindow = computed(() => {
  const hours = intervalTimelineHours.value
  if (hours === 24) return t('ui.last24Hours')
  return hours % 24 === 0 ? `最近${hours / 24}天` : `最近${hours}小时`
})

const hasScopedRecordFilters = computed(() => isAdminPage.value && (
  !!filters.search.trim()
  || SELECT_FILTERS.some(key => filters[key] !== ALL)
  || Object.values(deepLink).some(value => value !== undefined)
  || hideUnknownRecords.value
))

const yesNo = (value: boolean | undefined) => (value === undefined ? '' : value ? overviewT('是', 'Yes') : overviewT('否', 'No'))
const deepLinkChips = computed(() => [
  { key: 'provider_id', label: overviewT('提供商 ID', 'Provider ID'), value: deepLink.provider_id ?? '' },
  { key: 'api_key_id', label: overviewT('凭证 ID', 'Credential ID'), value: deepLink.api_key_id ?? '' },
  { key: 'request_id', label: overviewT('请求 ID', 'Request ID'), value: deepLink.request_id ?? '' },
  { key: 'attribution_kind', label: overviewT('归属', 'Attribution'), value: deepLink.attribution_kind ? attributionLabel(deepLink.attribution_kind) : '' },
  { key: 'endpoint_kind', label: overviewT('端点类型', 'Endpoint kind'), value: deepLink.endpoint_kind ?? '' },
  { key: 'request_type', label: overviewT('请求类型', 'Request type'), value: deepLink.request_type ?? '' },
  { key: 'is_stream', label: overviewT('流式', 'Streaming'), value: yesNo(deepLink.is_stream) },
  { key: 'has_format_conversion', label: overviewT('格式转换', 'Format conversion'), value: yesNo(deepLink.has_format_conversion) },
  { key: 'slow_threshold_ms', label: overviewT('响应时间', 'Response time'), value: deepLink.slow_threshold_ms ? `>= ${deepLink.slow_threshold_ms} ms` : '' },
].filter(chip => chip.value !== ''))

function clearRecordFilters() {
  hideUnknownRecords.value = false
  const keys = ['search', ...SELECT_FILTERS, ...DEEP_LINKS, 'detail_id', 'page']
  void router.replace({ query: { ...route.query, ...Object.fromEntries(keys.map(key => [key, undefined])) } })
}

function currentFilters(): FilterParams {
  return {
    ...deepLink,
    ...Object.fromEntries(SELECT_FILTERS.map(key => [key, filters[key] === ALL ? undefined : filters[key]])),
    search: filters.search.trim() || undefined,
    hideUnknownRecords: hideUnknownRecords.value || undefined,
  }
}

// --- Records shown in the table ---------------------------------------------------------

// The user page loads all records with its summary and filters/pages them locally unless
// a search, API format or transport filter is pushed to the server.
const userUsesServerRecordFilters = computed(() => !isAdminPage.value && shouldUseServerUserRecordFilters(filters))
const pagesLocally = computed(() => !isAdminPage.value && !userUsesServerRecordFilters.value)
const filteredRecords = computed(() => currentRecords.value.filter(record =>
  !(hideUnknownRecords.value && hasUnknownModelOrProvider(record))
  && (isAdminPage.value || matchesUserRecordFilters(record, filters))))
const displayRecords = computed(() => (pagesLocally.value
  ? filteredRecords.value.slice((currentPage.value - 1) * pageSize.value, currentPage.value * pageSize.value)
  : filteredRecords.value))
const effectiveTotalRecords = computed(() => (pagesLocally.value ? filteredRecords.value.length : totalRecords.value))
const availableClientFamilies = computed(() => [...new Set(currentRecords.value
  .map(record => record.client_family?.trim())
  .filter((family): family is string => !!family))].sort())
const selectedRequestSummary = computed(() => currentRecords.value.find(record => record.id === selectedRequestId.value) ?? null)

// --- Loading ------------------------------------------------------------------------------

const reloadRecords = (page = currentPage.value) => loadRecords({ page, pageSize: pageSize.value }, currentFilters(), timeRange.value)

let analyticsGeneration = 0
async function refreshAdminAnalytics() {
  const generation = ++analyticsGeneration
  const { user_id, model, provider } = currentFilters()
  const failed = await loadStats({ ...timeRange.value, user_id, model, provider } as DateRangeParams).catch((error) => {
    log.error('加载统计数据失败:', error)
    return true
  })
  if (failed && generation === analyticsGeneration) warning(t('ui.failedToLoadStatisticsRefreshToTryAgain'))
}

async function loadAdminUsers() {
  try {
    availableUsers.value = (await usersApi.getAllUsers()).map(user => ({ id: user.id, username: user.username, email: user.email }))
  } catch (error) {
    log.error('加载用户列表失败:', error)
  }
}

let refreshInFlight: Promise<unknown> | null = null
function refreshData() {
  if (!isPageVisible.value) return
  refreshInFlight ??= (isAdminPage.value || userUsesServerRecordFilters.value ? reloadRecords() : loadStats(timeRange.value))
    .finally(() => {
      refreshInFlight = null
    })
  return refreshInFlight
}

// --- Filter, paging and time-range changes ---------------------------------------------------

async function updateFilter(key: keyof UsageRecordFilters, value: string) {
  if (key === 'status') filters.status = value as FilterStatusValue
  else filters[key] = value
  currentPage.value = 1
  if (isAdminPage.value) {
    await reloadRecords(1)
    if (ANALYTICS_FILTERS.includes(key)) await refreshAdminAnalytics()
  } else if (USER_SERVER_FILTERS.includes(key)) {
    await (userUsesServerRecordFilters.value ? reloadRecords(1) : loadStats(timeRange.value))
  }
}

async function updateTimeRange(value: DateRangeParams) {
  timeRange.value = value
  currentPage.value = 1
  if (isAdminPage.value) {
    await reloadRecords(1)
    await refreshAdminAnalytics()
    return
  }
  await loadStats(value)
  if (userUsesServerRecordFilters.value) await reloadRecords(1)
}

async function updatePage(page: number, size = pageSize.value) {
  pageSize.value = size
  currentPage.value = page
  if (!pagesLocally.value) await reloadRecords(page)
}

async function updateHideUnknownRecords(value: boolean) {
  hideUnknownRecords.value = value
  currentPage.value = 1
  if (isAdminPage.value) await reloadRecords(1)
}

// --- Live updates -------------------------------------------------------------------------
// Visible active rows always poll themselves to a terminal state. The auto-refresh switch only
// adds the periodic list refresh and discovery of new active requests.

const activeRequestIds = computed(() => currentRecords.value.filter(isUsageRecordActive).map(record => record.id))
const hasActiveRequests = computed(() => activeRequestIds.value.length > 0)
let pollInFlight = false
let discoveryInFlight = false
let discoveredActiveIds = new Set<string>()

const fetchActiveRequests = (ids?: string[]) => (isAdminPage.value
  ? usageApi.getActiveRequests(ids, timeRange.value)
  : meApi.getActiveRequests(ids?.length ? ids.join(',') : undefined))

async function pollActiveRequests() {
  if (!isPageVisible.value || !hasActiveRequests.value || pollInFlight) return
  pollInFlight = true
  try {
    const { requests } = await fetchActiveRequests(activeRequestIds.value)
    const recordsById = new Map(currentRecords.value.map(record => [record.id, record]))
    for (const update of requests) {
      const record = recordsById.get(update.id)
      if (record) Object.assign(record, mergeUsageRecordSnapshot(record, update))
    }
  } catch (error) {
    log.error('轮询活跃请求状态失败:', error)
  } finally {
    pollInFlight = false
  }
}

/** Refresh the list when an active request appears that the table has not shown yet. */
async function discoverActiveRequests() {
  if (!isPageVisible.value || discoveryInFlight || refreshInFlight || isLoadingRecords.value) return
  discoveryInFlight = true
  try {
    const { requests } = await fetchActiveRequests()
    const knownIds = new Set(currentRecords.value.map(record => record.id))
    const unknownIds = requests.map(request => request.id).filter(id => id && !knownIds.has(id))
    const unseenIds = unknownIds.filter(id => !discoveredActiveIds.has(id))
    discoveredActiveIds = new Set(unknownIds)
    if (unseenIds.length > 0) await refreshData()
  } catch (error) {
    log.error('发现新活跃请求失败:', error)
  } finally {
    discoveryInFlight = false
  }
}

const pollTimer = useIntervalFn(pollActiveRequests, 1000, { immediate: false })
const discoveryTimer = useIntervalFn(discoverActiveRequests, () => (hasActiveRequests.value ? 1000 : 5000), { immediate: false })
const refreshTimer = useIntervalFn(refreshData, 3000, { immediate: false })
watchEffect(() => {
  const pollActive = isPageVisible.value && hasActiveRequests.value
  const autoRefreshing = isPageVisible.value && autoRefresh.value
  if (pollActive) pollTimer.resume()
  else pollTimer.pause()
  for (const timer of [discoveryTimer, refreshTimer]) {
    if (autoRefreshing) timer.resume()
    else timer.pause()
  }
})
// Turning auto-refresh on, or coming back to the tab with it on, refreshes right away.
watch(() => isPageVisible.value && autoRefresh.value, (autoRefreshing) => {
  if (!autoRefreshing) return
  void refreshData()
  void discoverActiveRequests()
})

// --- Request detail -------------------------------------------------------------------------

function showRequestDetail(id: string) {
  if (!isAdminPage.value) return
  selectedRequestId.value = id
  detailModalOpen.value = true
  void router.push({ query: { ...route.query, detail_id: id } })
}

function closeRequestDetail() {
  detailModalOpen.value = false
  void router.replace({ query: { ...route.query, detail_id: undefined } })
}

function handleDetailRequestState(state: { id: string } & Record<string, unknown>) {
  const record = currentRecords.value.find(item => item.id === state.id)
  if (record) applyUsageRecordDetailState(record, state)
}

function prefetchRequestDetail(id: string) {
  if (!isAdminPage.value) return
  void dashboardApi.prefetchRequestDetail(id).catch(error => log.debug('预取请求详情失败', error))
}

// --- URL state (admin page) --------------------------------------------------------------------

const routeState = () => JSON.stringify([timeRange.value, currentPage.value, pageSize.value, filters, deepLink])

/** Applies the query string to the page state; returns whether anything changed. */
function applyUsageRoute(): boolean {
  const query = route.query ?? {}
  const param = (key: string) => queryString(query, key)
  const flag = (key: string) => (['true', 'false'].includes(param(key)) ? param(key) === 'true' : undefined)
  const before = routeState()
  const [from, to] = [Date.parse(param('from')), Date.parse(param('to'))]
  if (param('from') && param('to') && Number.isFinite(from) && from < to) {
    timeRange.value = { ...rangeFromQuery(query, presetRange('today')) }
  } else if (param('preset')) {
    timeRange.value = getDateRangeFromPeriod(param('preset') as PeriodValue)
  } else if (param('start_date')) {
    timeRange.value = { start_date: param('start_date'), end_date: param('end_date'), timezone: param('timezone') || undefined }
  }
  filters.search = param('search')
  for (const key of SELECT_FILTERS) {
    if (key !== 'status') filters[key] = param(key) || ALL
  }
  filters.status = (param('status') === 'success' ? 'completed' : param('status') || ALL) as FilterStatusValue
  for (const key of TEXT_DEEP_LINKS) deepLink[key] = param(key) || undefined
  deepLink.is_stream = flag('is_stream')
  deepLink.has_format_conversion = flag('has_format_conversion')
  const slowThreshold = Number(param('slow_threshold_ms'))
  deepLink.slow_threshold_ms = Number.isFinite(slowThreshold) && slowThreshold > 0 ? slowThreshold : undefined
  currentPage.value = Math.max(1, Number(param('page')) || 1)
  pageSize.value = Math.min(100, Math.max(10, Number(param('page_size')) || 20))
  selectedRequestId.value = param('detail_id') || null
  detailModalOpen.value = isAdminPage.value && !!selectedRequestId.value
  return before !== routeState()
}

function syncUsageRoute() {
  if (!isAdminPage.value) return
  const next: Record<string, unknown> = {
    ...route.query,
    ...timeRange.value,
    ...currentFilters(),
    hideUnknownRecords: undefined,
    page: currentPage.value > 1 ? String(currentPage.value) : undefined,
    page_size: String(pageSize.value),
  }
  for (const key of timeRange.value.from ? ['start_date', 'end_date', 'preset'] : ['from', 'to']) next[key] = undefined
  void router.replace({
    query: Object.fromEntries(Object.entries(next).map(([key, value]) => [key, typeof value === 'boolean' || typeof value === 'number' ? String(value) : value])) as Record<string, string | undefined>,
  })
}

let routeReady = false
applyUsageRoute()
watch(() => route.query, async () => {
  if (applyUsageRoute() && routeReady && isAdminPage.value) {
    await reloadRecords()
    await refreshAdminAnalytics()
  }
})
watch([timeRange, currentPage, pageSize, filters], () => {
  if (routeReady) syncUsageRoute()
})

onMounted(async () => {
  routeReady = true
  if (isAdminPage.value) {
    void loadAdminUsers()
    await reloadRecords()
    void refreshAdminAnalytics()
  } else {
    await Promise.all([loadStats(timeRange.value), loadHeatmap()])
  }
})
</script>
