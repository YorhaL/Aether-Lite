import { ref, type Ref } from 'vue'
import { usageApi, type UsageByApiFormat, type UsageByModel, type UsageByProvider, type UsageRecordsFilterParams } from '@/api/usage'
import { meApi, type ApiFormatSummary, type ModelSummary } from '@/api/me'
import { log } from '@/utils/logger'
import { getErrorStatus } from '@/types/api-error'
import type { DateRangeParams, UsageRecord } from '../types'
import { isUsageProviderVisible, normalizeUsageProviderStats } from '../utils/providerStats'
import { mergeUsageRecordSnapshot } from '../utils/recordSync'

export type FilterParams = UsageRecordsFilterParams & { hideUnknownRecords?: boolean }

const sortedUnique = (values: Array<string | null | undefined>) => [...new Set(values.filter((value): value is string => !!value))].sort()
const withoutEmpty = (params: Record<string, unknown>) => Object.fromEntries(
  Object.entries(params).filter(([, value]) => value !== undefined && value !== null && value !== ''),
)

function logLoadError(error: unknown) {
  if (getErrorStatus(error) !== 403) log.error('加载统计数据失败:', error)
}

/** Keep what the drawer and active polling already resolved for rows the new page still shows. */
function mergeRecords(current: UsageRecord[], next: UsageRecord[]): UsageRecord[] {
  const byId = new Map(current.map(record => [record.id, record]))
  return next.map((record) => {
    const existing = byId.get(record.id)
    return existing ? mergeUsageRecordSnapshot(existing, record) : record
  })
}

export function useUsageData({ isAdminPage }: { isAdminPage: Ref<boolean> }) {
  const isLoadingRecords = ref(false)
  const modelStats = ref<Array<UsageByModel | ModelSummary>>([])
  const providerStats = ref<UsageByProvider[]>([])
  const apiFormatStats = ref<Array<UsageByApiFormat | ApiFormatSummary>>([])
  const currentRecords = ref<UsageRecord[]>([])
  const totalRecords = ref(0)
  const availableModels = ref<string[]>([])
  const availableProviders = ref<string[]>([])

  let currentDateRange: DateRangeParams | undefined
  let statsRequestId = 0
  let recordsRequestId = 0
  // The admin list returns a cheap estimated total first; exact totals are cached per filter set.
  let totalKey: string | null = null
  const exactTotals = new Map<string, number>()

  function applyUserRecords(records: UsageRecord[] | undefined, total: number | undefined) {
    currentRecords.value = mergeRecords(currentRecords.value, records ?? [])
    totalRecords.value = total ?? currentRecords.value.length
  }

  /** Admin breakdowns load sequentially so refreshes do not saturate backend workers. Returns whether anything failed. */
  async function loadStats(dateRange?: DateRangeParams): Promise<boolean> {
    const requestId = ++statsRequestId
    const isCurrent = () => requestId === statsRequestId
    currentDateRange = dateRange

    if (!isAdminPage.value) {
      try {
        const data = await meApi.getUsage(dateRange)
        if (!isCurrent()) return false
        modelStats.value = data.summary_by_model ?? []
        apiFormatStats.value = data.summary_by_api_format ?? []
        applyUserRecords(data.records as UsageRecord[] | undefined, data.pagination?.total)
        availableModels.value = sortedUnique(currentRecords.value.map(record => record.model))
        availableProviders.value = sortedUnique(currentRecords.value.map(record => record.provider).filter(isUsageProviderVisible))
        return false
      } catch (error) {
        if (!isCurrent()) return true
        logLoadError(error)
        // User records come with the summary, so a failed summary also empties the list.
        modelStats.value = []
        currentRecords.value = []
        totalRecords.value = 0
        return true
      }
    }

    modelStats.value = []
    providerStats.value = []
    apiFormatStats.value = []
    availableModels.value = []
    availableProviders.value = []
    const requestOptions = { skipCache: true }
    let hadFailure = false
    async function load<T>(fetch: () => Promise<T>, apply: (data: T) => void): Promise<boolean> {
      try {
        const data = await fetch()
        if (isCurrent()) apply(data)
      } catch (error) {
        hadFailure = true
        logLoadError(error)
      }
      return isCurrent()
    }

    const completed = await load(() => usageApi.getUsageByModel(dateRange, requestOptions), (data) => {
      modelStats.value = data
      availableModels.value = sortedUnique(data.map(item => item.model))
    }) && await load(() => usageApi.getUsageByProvider(dateRange, requestOptions), (data) => {
      providerStats.value = normalizeUsageProviderStats(data)
      availableProviders.value = sortedUnique(providerStats.value.map(item => item.provider))
    }) && await load(() => usageApi.getUsageByApiFormat(dateRange, requestOptions), (data) => {
      apiFormatStats.value = data
    })
    return completed ? hadFailure : true
  }

  async function refreshExactTotal(params: Record<string, unknown>, requestId: number, key: string) {
    try {
      const total = await usageApi.getAllUsageRecordTotal(params)
      if (requestId !== recordsRequestId) return
      exactTotals.set(key, total)
      totalRecords.value = total
    } catch (error) {
      log.warn('加载使用记录总数失败:', error)
    }
  }

  async function loadRecords(pagination: { page: number, pageSize: number }, filters: FilterParams = {}, dateRange?: DateRangeParams): Promise<void> {
    const requestId = ++recordsRequestId
    isLoadingRecords.value = true
    if (dateRange) currentDateRange = dateRange
    const { hideUnknownRecords, search, ...adminFilters } = filters
    const params = withoutEmpty({
      limit: pagination.pageSize,
      offset: (pagination.page - 1) * pagination.pageSize,
      ...currentDateRange,
      ...(isAdminPage.value
        ? { ...adminFilters, hide_unknown: hideUnknownRecords || undefined }
        : { status: filters.status, api_format: filters.api_format }),
      search: search?.trim(),
    })

    try {
      if (!isAdminPage.value) {
        const data = await meApi.getUsage(params)
        if (requestId === recordsRequestId) applyUserRecords(data.records as UsageRecord[] | undefined, data.pagination?.total)
        return
      }

      const response = await usageApi.getAllUsageRecords({ ...params, include_total: false })
      if (requestId !== recordsRequestId) return
      currentRecords.value = mergeRecords(currentRecords.value, response.records ?? [])
      const key = JSON.stringify(Object.entries(params)
        .filter(([name]) => name !== 'limit' && name !== 'offset')
        .sort(([left], [right]) => left.localeCompare(right)))
      const total = Number.isFinite(response.total) && response.total > 0 ? response.total : 0
      if (!response.total_is_estimated) {
        exactTotals.set(key, total)
        totalRecords.value = total
      } else {
        totalRecords.value = exactTotals.get(key) ?? Math.max(totalKey === key ? totalRecords.value : 0, total)
        void refreshExactTotal(params, requestId, key)
      }
      totalKey = key
    } catch (error) {
      if (requestId !== recordsRequestId) return
      log.error('加载记录失败:', error)
      currentRecords.value = []
      totalRecords.value = 0
    } finally {
      if (requestId === recordsRequestId) isLoadingRecords.value = false
    }
  }

  return {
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
  }
}
