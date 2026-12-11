<script setup lang="ts">
import { ref, computed, nextTick, onMounted, watch, onBeforeUnmount } from 'vue'
import { useI18n } from '@/i18n'
import {
  Card,
  Button,
  Badge,
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
  Input,
  Pagination,
  RefreshButton,
  Select,
  SelectTrigger,
  SelectContent,
  SelectItem,
  SelectValue,
} from '@/components/ui'
import ResponsiveTableLayout from '@/components/common/ResponsiveTableLayout.vue'
import ScatterChart from '@/components/charts/ScatterChart.vue'
import { Trash2, Eraser, Search, X, BarChart3, ChevronDown, ChevronRight, Database, ArrowRight, HardDrive } from 'lucide-vue-next'
import { useToast } from '@/composables/useToast'
import { useConfirm } from '@/composables/useConfirm'
import { useClientPagination } from '@/composables/useClientPagination'
import {
  cacheApi,
  modelMappingCacheApi,
  redisCacheApi,
  type CacheStats,
  type CacheConfig,
  type UserAffinity,
  type ModelMappingCacheStats,
  type RedisCacheCategoriesResponse,
} from '@/api/cache'
import { formatNumber, formatTokens, formatCost, formatRemainingTime } from '@/utils/format'
import {
  useTTLAnalysis,
  ANALYSIS_HOURS_OPTIONS,
  getTTLBadgeVariant,
  getFrequencyLabel,
  getFrequencyClass,
} from '@/composables/useTTLAnalysis'
import { log } from '@/utils/logger'
import { formatApiFormat } from '@/api/endpoints/types/api-format'
import { formatClientFamily } from '@/features/usage/utils/clientFamily'
import { observeNearViewportOnce } from '@/utils/nearViewport'
import {
  truncateMiddle,
  affinityUserLabel,
  affinityUserTitle,
  affinityUserApiKeyLabel,
  affinityModelLabel,
  affinityModelSubtitle,
  providerKeyLabel,
  providerKeyTitle,
  formatAffinityRequestCount,
  formatAffinityRequestCountUnit,
  formatIntervalDescription,
  formatTTL,
  getUnmappedStatusBadge,
} from '@/features/cache/utils/cacheDisplay'

const { t } = useI18n()
const { success: showSuccess, error: showError, info: showInfo } = useToast()
const { confirm: showConfirm } = useConfirm()

const stats = ref<CacheStats | null>(null)
const config = ref<CacheConfig | null>(null)
const loading = ref(false)
const affinityList = ref<UserAffinity[]>([])
const listLoading = ref(false)
const tableKeyword = ref('')
const matchedUserId = ref<string | null>(null)
const clearingRowAffinityKey = ref<string | null>(null)
const clearingAllAffinity = ref(false)
const currentTime = ref(Math.floor(Date.now() / 1000))
const isPageVisible = ref(typeof document === 'undefined' ? true : !document.hidden)
const nextExpireAt = ref<number | null>(null)

const modelMappingStats = ref<ModelMappingCacheStats | null>(null)
const modelMappingLoading = ref(false)
const clearingModelMapping = ref(false)
const clearingModelName = ref<string | null>(null)

const redisCacheData = ref<RedisCacheCategoriesResponse | null>(null)
const redisCacheLoading = ref(false)
const clearingCategory = ref<string | null>(null)

let searchDebounceTimer: ReturnType<typeof setTimeout> | null = null
let skipNextKeywordWatch = false
let countdownTimer: ReturnType<typeof setInterval> | null = null
let stopAnalysisObserver: (() => void) | null = null
let initialDataPromise: Promise<void> | null = null
let analysisLoadRequested = false
let isUnmounted = false

const analysisSectionRef = ref<HTMLElement | null>(null)

const {
  ttlAnalysis,
  hitAnalysis,
  ttlAnalysisLoading,
  analysisHours,
  expandedUserId,
  userTimelineData,
  userTimelineLoading,
  userTimelineChartData,
  toggleUserExpand,
  refreshAnalysis,
} = useTTLAnalysis()

const { currentPage, pageSize, pageItems: paginatedAffinityList, resetPage } = useClientPagination(affinityList)

const TIMELINE_LEGEND = [
  { color: 'bg-green-500', labelKey: 'ui.05Minutes' },
  { color: 'bg-blue-500', labelKey: 'ui.515Minutes' },
  { color: 'bg-purple-500', labelKey: 'ui.1530Minutes' },
  { color: 'bg-orange-500', labelKey: 'ui.3060Minutes' },
  { color: 'bg-red-500', labelKey: 'ui.60Minutes' },
] as const

const affinityStatCards = computed(() => {
  const s = stats.value?.affinity_stats
  const dyn = config.value?.dynamic_reservation
  const reservationValue = dyn?.enabled
    ? `${(dyn.config.stable_min_reservation * 100).toFixed(0)}-${(dyn.config.stable_max_reservation * 100).toFixed(0)}%`
    : `${config.value ? (config.value.cache_reservation_ratio * 100).toFixed(0) : '30'}%`
  return [
    {
      key: 'active',
      label: t('ui.activeAffinities'),
      value: s?.active_affinities || s?.total_affinities || 0,
      valueClass: '',
      badge: '',
      sub: `TTL ${config.value?.cache_ttl_seconds || 300}s`,
    },
    {
      key: 'switches',
      label: t('ui.providerSwitches'),
      value: s?.provider_switches || 0,
      valueClass: (s?.provider_switches || 0) > 0 ? 'text-destructive' : '',
      badge: '',
      sub: `${t('ui.keySwitches')} ${s?.key_switches || 0}`,
    },
    {
      key: 'invalidations',
      label: t('ui.cacheInvalidations'),
      value: s?.cache_invalidations || 0,
      valueClass: (s?.cache_invalidations || 0) > 0 ? 'text-warning' : '',
      badge: '',
      sub: t('ui.dueToProviderUnavailability'),
    },
    {
      key: 'reservation',
      label: t('ui.reservedRatio'),
      value: reservationValue,
      valueClass: '',
      badge: dyn?.enabled ? t('ui.dynamic') : '',
      sub: `${t('ui.current')} ${stats.value ? (stats.value.cache_reservation_ratio * 100).toFixed(0) : '-'}%`,
    },
  ]
})

const hitAnalysisMetrics = computed(() => {
  const h = hitAnalysis.value
  if (!h) return []
  return [
    {
      key: 'req',
      label: t('ui.requestHitRate'),
      value: `${h.request_cache_hit_rate}%`,
      valueClass: 'text-success',
      sub: `${formatNumber(h.requests_with_cache_hit)} / ${formatNumber(h.total_requests)} ${t('ui.request')}`,
    },
    {
      key: 'tok',
      label: t('ui.tokenHitRate'),
      value: `${h.token_cache_hit_rate}%`,
      valueClass: '',
      sub: `${formatTokens(h.total_cache_read_tokens)} ${t('ui.tokensHit')}`,
    },
    {
      key: 'write',
      label: t('ui.cacheWriteCost2dd12ec'),
      value: formatCost(h.total_cache_creation_cost_usd),
      valueClass: '',
      sub: `${formatTokens(h.total_cache_creation_tokens)} tokens`,
    },
    {
      key: 'read',
      label: t('ui.cacheReadCost7694fad'),
      value: formatCost(h.total_cache_read_cost_usd),
      valueClass: '',
      sub: `${formatTokens(h.total_cache_read_tokens)} tokens`,
    },
    {
      key: 'save',
      label: t('ui.estimatedSavings'),
      value: formatCost(h.estimated_savings_usd),
      valueClass: 'text-success',
      sub: '',
    },
  ]
})

const hasMappings = computed(() => Boolean(modelMappingStats.value?.available && modelMappingStats.value.mappings?.length))
const hasUnmapped = computed(() => Boolean(modelMappingStats.value?.available && modelMappingStats.value.unmapped?.length))
const hasProviderMappings = computed(() => Boolean(modelMappingStats.value?.available && modelMappingStats.value.provider_model_mappings?.length))
const hasAnyMappingCache = computed(() => hasMappings.value || hasUnmapped.value || hasProviderMappings.value)

const redisCategoriesWithKeys = computed(() => (redisCacheData.value?.categories ?? []).filter(c => c.count > 0))
const redisCategoriesEmpty = computed(() => (redisCacheData.value?.categories ?? []).filter(c => c.count === 0))

const affinityRowKey = (item: UserAffinity) =>
  `${item.affinity_key}-${item.endpoint_id}-${item.key_id}-${item.global_model_id || item.model_name || 'unknown'}-${item.api_format || 'unknown'}-${item.client_family || 'unknown'}-${item.session_hash || 'legacy'}`

async function fetchCacheStats() {
  loading.value = true
  try {
    stats.value = await cacheApi.getStats()
  } catch (error) {
    showError(t('ui.failedToLoadCacheStatistics'))
    log.error(t('ui.failedToLoadCacheStatistics'), error)
  } finally {
    loading.value = false
  }
}

async function fetchCacheConfig() {
  try {
    config.value = await cacheApi.getConfig()
  } catch (error) {
    log.error('获取缓存配置失败', error)
  }
}

async function fetchAffinityList(keyword?: string) {
  listLoading.value = true
  try {
    const response = await cacheApi.listAffinities(keyword)
    affinityList.value = response.items
    matchedUserId.value = response.matched_user_id ?? null
    currentTime.value = Math.floor(Date.now() / 1000)
    pruneExpiredAffinities(currentTime.value, true)
    if (keyword && response.total === 0) showInfo(t('ui.noMatchingCacheRecordsFound'))
  } catch (error) {
    showError(t('ui.failedToLoadCacheList'))
    log.error(t('ui.failedToLoadCacheList'), error)
  } finally {
    listLoading.value = false
  }
}

async function resetAffinitySearch() {
  if (searchDebounceTimer) {
    clearTimeout(searchDebounceTimer)
    searchDebounceTimer = null
  }
  if (tableKeyword.value) {
    skipNextKeywordWatch = true
    tableKeyword.value = ''
  }
  resetPage()
  await fetchAffinityList()
}

async function clearSingleAffinity(item: UserAffinity) {
  const affinityKey = item.affinity_key?.trim()
  const endpointId = item.endpoint_id?.trim()
  const modelId = item.global_model_id?.trim()
  const apiFormat = item.api_format?.trim()
  if (!affinityKey || !endpointId || !modelId || !apiFormat) {
    showError(t('ui.cacheRecordInformationIsIncompleteAndCannotBeDeleted'))
    return
  }

  const confirmed = await showConfirm({
    title: t('ui.confirmClear'),
    message: t('ui.clearCacheAffinityForValueOnModelValue', {
      value: item.user_api_key_name || affinityKey,
      value2: item.model_display_name || item.model_name || modelId,
    }),
    confirmText: t('ui.confirmClear'),
    variant: 'destructive',
  })
  if (!confirmed) return

  clearingRowAffinityKey.value = affinityKey
  try {
    await cacheApi.clearSingleAffinity(affinityKey, endpointId, modelId, apiFormat, item.client_family, item.session_hash)
    showSuccess(t('ui.clearedSuccessfully'))
    await fetchCacheStats()
    await fetchAffinityList(tableKeyword.value.trim() || undefined)
  } catch (error) {
    showError(t('ui.failedToClear'))
    log.error('清除单条缓存失败', error)
  } finally {
    clearingRowAffinityKey.value = null
  }
}

async function clearAllCache() {
  const firstConfirm = await showConfirm({
    title: t('ui.dangerousAction'),
    message: t('ui.thisClearsCacheAffinityForAllUsersContinue'),
    confirmText: t('ui.continue'),
    variant: 'destructive',
  })
  if (!firstConfirm) return

  const secondConfirm = await showConfirm({
    title: t('ui.confirmAgain'),
    message: t('ui.thisAffectsAllUsersPleaseConfirmAgain'),
    confirmText: t('ui.confirmClear'),
    variant: 'destructive',
  })
  if (!secondConfirm) return

  clearingAllAffinity.value = true
  try {
    await cacheApi.clearAllCache()
    showSuccess('已清除所有缓存')
    await fetchCacheStats()
    await fetchAffinityList(tableKeyword.value.trim() || undefined)
  } catch (error) {
    showError(t('ui.failedToClear'))
    log.error('清除所有缓存失败', error)
  } finally {
    clearingAllAffinity.value = false
  }
}

const getRemainingTime = (expireAt?: number) => formatRemainingTime(expireAt, currentTime.value)
const handlePageChange = () => window.scrollTo({ top: 0, behavior: 'smooth' })

function recalculateNextExpireAt(now: number = currentTime.value) {
  let nearest: number | null = null
  for (const item of affinityList.value) {
    if (!item.expire_at || item.expire_at <= now) continue
    if (nearest === null || item.expire_at < nearest) nearest = item.expire_at
  }
  nextExpireAt.value = nearest
}

function pruneExpiredAffinities(now: number, silent = false) {
  const beforeCount = affinityList.value.length
  const activeItems = affinityList.value.filter(item => item.expire_at && item.expire_at > now)
  if (activeItems.length !== beforeCount) {
    affinityList.value = activeItems
    if (!silent) showInfo(`${beforeCount - activeItems.length} 个缓存已自动过期移除`)
  }
  recalculateNextExpireAt(now)
}

function startCountdown() {
  if (!isPageVisible.value) return
  if (countdownTimer) clearInterval(countdownTimer)
  countdownTimer = setInterval(() => {
    currentTime.value = Math.floor(Date.now() / 1000)
    if (nextExpireAt.value !== null && currentTime.value >= nextExpireAt.value) {
      pruneExpiredAffinities(currentTime.value)
    }
  }, 1000)
}

function stopCountdown() {
  if (countdownTimer) {
    clearInterval(countdownTimer)
    countdownTimer = null
  }
}

function handleVisibilityChange() {
  isPageVisible.value = !document.hidden
  if (!isPageVisible.value) {
    stopCountdown()
    return
  }
  currentTime.value = Math.floor(Date.now() / 1000)
  if (nextExpireAt.value !== null && currentTime.value >= nextExpireAt.value) {
    pruneExpiredAffinities(currentTime.value)
  }
  startCountdown()
}

async function fetchModelMappingStats() {
  modelMappingLoading.value = true
  try {
    modelMappingStats.value = await modelMappingCacheApi.getStats()
  } catch (error) {
    showError('获取模型映射缓存统计失败')
    log.error('获取模型映射缓存统计失败', error)
  } finally {
    modelMappingLoading.value = false
  }
}

async function clearAllModelMappingCache() {
  const confirmed = await showConfirm({
    title: t('ui.confirmClear'),
    message: t('ui.clearAllModelMappingCachesThisAffectsNameResolutionFor'),
    confirmText: t('ui.confirmClear'),
    variant: 'destructive',
  })
  if (!confirmed) return

  clearingModelMapping.value = true
  try {
    const result = await modelMappingCacheApi.clearAll()
    showSuccess(`已清除 ${result.deleted_count} 个缓存键`)
    await fetchModelMappingStats()
  } catch (error) {
    showError('清除模型映射缓存失败')
    log.error('清除模型映射缓存失败', error)
  } finally {
    clearingModelMapping.value = false
  }
}

async function clearModelMappingByName(modelName: string) {
  clearingModelName.value = modelName
  try {
    await modelMappingCacheApi.clearByName(modelName)
    showSuccess(`已清除 ${modelName} 的映射缓存`)
    await fetchModelMappingStats()
  } catch (error) {
    showError('清除缓存失败')
    log.error('清除模型映射缓存失败', error)
  } finally {
    clearingModelName.value = null
  }
}

async function clearProviderModelMapping(providerId: string, globalModelId: string, displayName?: string) {
  const confirmed = await showConfirm({
    title: t('ui.confirmClear'),
    message: `确定要清除 ${displayName || 'Provider 模型映射'} 的缓存吗？`,
    confirmText: t('ui.confirmClear'),
    variant: 'destructive',
  })
  if (!confirmed) return

  try {
    await modelMappingCacheApi.clearProviderModel(providerId, globalModelId)
    showSuccess('已清除 Provider 模型映射缓存')
    await fetchModelMappingStats()
  } catch (error) {
    showError('清除缓存失败')
    log.error('清除 Provider 模型映射缓存失败', error)
  }
}

async function fetchRedisCacheCategories() {
  redisCacheLoading.value = true
  try {
    redisCacheData.value = await redisCacheApi.getCategories()
  } catch (error) {
    showError('获取 Redis 缓存分类失败')
    log.error('获取 Redis 缓存分类失败', error)
  } finally {
    redisCacheLoading.value = false
  }
}

async function clearRedisCategory(categoryKey: string, categoryName: string, count: number) {
  if (count === 0) {
    showInfo(`${categoryName} 缓存为空，无需清理`)
    return
  }
  const confirmed = await showConfirm({
    title: `清除 ${categoryName} 缓存`,
    message: `确定要清除 ${categoryName} 的所有缓存吗？共 ${count} 个键。`,
  })
  if (!confirmed) return

  clearingCategory.value = categoryKey
  try {
    const result = await redisCacheApi.clearCategory(categoryKey)
    showSuccess(`已清除 ${categoryName} 缓存（${result.deleted_count} 个键）`)
    await fetchRedisCacheCategories()
  } catch (error) {
    showError(`清除 ${categoryName} 缓存失败`)
    log.error('清除 Redis 缓存分类失败', error)
  } finally {
    clearingCategory.value = null
  }
}

async function refreshData() {
  await Promise.all([
    fetchCacheStats(),
    fetchCacheConfig(),
    fetchAffinityList(),
    fetchModelMappingStats(),
    fetchRedisCacheCategories(),
  ])
}

function requestAnalysisLoad() {
  if (analysisLoadRequested) return
  analysisLoadRequested = true

  const waitForInitialData = initialDataPromise ?? Promise.resolve()
  void waitForInitialData.then(() => {
    if (!isUnmounted) {
      return refreshAnalysis()
    }
  })
}

function setupAnalysisObserver() {
  const target = analysisSectionRef.value
  if (!target) {
    requestAnalysisLoad()
    return
  }

  const scrollRoot = target.closest('.app-shell__content')
  stopAnalysisObserver = observeNearViewportOnce({
    target,
    root: scrollRoot,
    rootMargin: '600px 0px',
    onNearViewport: requestAnalysisLoad,
  })
}

watch(tableKeyword, (value) => {
  if (skipNextKeywordWatch) {
    skipNextKeywordWatch = false
    return
  }
  if (searchDebounceTimer) clearTimeout(searchDebounceTimer)
  const keyword = value.trim()
  searchDebounceTimer = setTimeout(() => {
    void fetchAffinityList(keyword || undefined)
    searchDebounceTimer = null
  }, 600)
})

onMounted(() => {
  document.addEventListener('visibilitychange', handleVisibilityChange)
  const initialLoad = refreshData()
  initialDataPromise = initialLoad
  void initialLoad.finally(() => {
    if (initialDataPromise === initialLoad) initialDataPromise = null
  })
  startCountdown()
  void nextTick().then(() => {
    if (!isUnmounted) setupAnalysisObserver()
  })
})

onBeforeUnmount(() => {
  isUnmounted = true
  document.removeEventListener('visibilitychange', handleVisibilityChange)
  if (searchDebounceTimer) clearTimeout(searchDebounceTimer)
  stopAnalysisObserver?.()
  stopAnalysisObserver = null
  stopCountdown()
})
</script>

<template>
  <div class="space-y-6">
    <div>
      <h2 class="text-2xl font-bold">
        {{ t('nav.cacheMonitoring') }}
      </h2>
      <p class="text-sm text-muted-foreground mt-1">
        {{ t('ui.manageCacheAffinityToImprovePromptCachingHitRate') }}
      </p>
    </div>

    <div class="grid grid-cols-2 md:grid-cols-4 gap-4">
      <Card
        v-for="card in affinityStatCards"
        :key="card.key"
        class="p-4"
      >
        <div class="text-xs text-muted-foreground flex items-center gap-1">
          {{ card.label }}
          <Badge
            v-if="card.badge"
            variant="outline"
            class="text-[10px] px-1"
          >
            {{ card.badge }}
          </Badge>
        </div>
        <div
          class="text-2xl font-bold mt-1"
          :class="card.valueClass"
        >
          {{ card.value }}
        </div>
        <div class="text-xs text-muted-foreground mt-1">
          {{ card.sub }}
        </div>
      </Card>
    </div>

    <ResponsiveTableLayout
      :title="t('ui.affinities')"
      :loading="listLoading"
      :empty="affinityList.length === 0"
      breakpoint="xl"
      mobile-class="divide-y divide-border/40"
    >
      <template #actions>
        <div class="relative">
          <Search class="absolute left-2.5 top-1/2 -translate-y-1/2 h-3.5 w-3.5 text-muted-foreground z-10 pointer-events-none" />
          <Input
            id="cache-affinity-search"
            v-model="tableKeyword"
            :placeholder="t('ui.searchUsersOrKeys')"
            class="w-32 sm:w-48 h-8 text-sm pl-8 pr-8"
          />
          <button
            v-if="tableKeyword"
            type="button"
            class="absolute right-2.5 top-1/2 -translate-y-1/2 text-muted-foreground hover:text-foreground z-10"
            @click="resetAffinitySearch"
          >
            <X class="h-3.5 w-3.5" />
          </button>
        </div>
        <div class="hidden sm:block h-4 w-px bg-border" />
        <Button
          variant="ghost"
          size="icon"
          class="h-8 w-8 text-muted-foreground/70 hover:text-destructive"
          :disabled="clearingAllAffinity"
          :title="t('ui.clearAllCaches')"
          @click="clearAllCache"
        >
          <Eraser class="h-4 w-4" />
        </Button>
        <RefreshButton
          :loading="loading || listLoading"
          @click="refreshData"
        />
      </template>

      <template #loading>
        <div class="text-center py-6 text-sm text-muted-foreground">
          {{ t('common.loading') }}
        </div>
      </template>

      <template #empty>
        <div class="text-center py-6 text-sm text-muted-foreground">
          {{ t('ui.noCacheRecords') }}
        </div>
      </template>

      <template #desktop>
        <Table>
          <TableHeader>
            <TableRow>
              <TableHead class="w-36">
                {{ t('auth.role.user') }}
              </TableHead>
              <TableHead class="w-28">
                Key
              </TableHead>
              <TableHead class="w-28">
                Provider
              </TableHead>
              <TableHead class="w-40">
                {{ t('ui.model') }}
              </TableHead>
              <TableHead class="w-24">
                {{ t('ui.client') }}
              </TableHead>
              <TableHead class="w-36">
                {{ t('ui.apiFormatKey') }}
              </TableHead>
              <TableHead class="w-20 text-center">
                {{ t('ui.remainingd6822b0') }}
              </TableHead>
              <TableHead class="w-14 text-center">
                {{ t('ui.count') }}
              </TableHead>
              <TableHead class="w-12 text-right">
                {{ t('ui.actionsed31fbb') }}
              </TableHead>
            </TableRow>
          </TableHeader>
          <TableBody>
            <TableRow
              v-for="item in paginatedAffinityList"
              :key="affinityRowKey(item)"
            >
              <TableCell>
                <div class="flex items-center gap-1.5">
                  <Badge
                    v-if="item.is_standalone"
                    variant="outline"
                    class="text-warning border-warning/30 text-[10px] px-1"
                  >
                    {{ t('ui.independent') }}
                  </Badge>
                  <span
                    class="text-sm font-medium truncate max-w-[120px]"
                    :title="affinityUserTitle(item)"
                  >{{ affinityUserLabel(item) }}</span>
                </div>
              </TableCell>
              <TableCell>
                <div class="flex items-center gap-1.5">
                  <span
                    class="text-sm truncate max-w-[80px]"
                    :title="item.user_api_key_name || item.affinity_key"
                  >{{ affinityUserApiKeyLabel(item) }}</span>
                  <Badge
                    v-if="item.api_format && item.rate_multipliers?.[item.api_format] && item.rate_multipliers[item.api_format] !== 1.0"
                    variant="outline"
                    class="text-warning border-warning/30 text-[10px] px-2"
                  >
                    {{ item.rate_multipliers[item.api_format] }}x
                  </Badge>
                </div>
                <div class="text-xs text-muted-foreground font-mono">
                  {{ item.user_api_key_prefix || '---' }}
                </div>
              </TableCell>
              <TableCell>
                <div
                  class="text-sm truncate max-w-[100px]"
                  :title="item.provider_name || undefined"
                >
                  {{ item.provider_name || t('chart.unknown') }}
                </div>
              </TableCell>
              <TableCell>
                <div
                  class="text-sm truncate max-w-[150px]"
                  :title="affinityModelLabel(item)"
                >
                  {{ affinityModelLabel(item) }}
                </div>
                <div
                  v-if="affinityModelSubtitle(item)"
                  class="text-xs text-muted-foreground"
                  :title="item.model_name || undefined"
                >
                  {{ affinityModelSubtitle(item) }}
                </div>
              </TableCell>
              <TableCell>
                <Badge
                  variant="outline"
                  class="text-[10px] px-2 font-normal"
                >
                  {{ formatClientFamily(item.client_family) }}
                </Badge>
              </TableCell>
              <TableCell>
                <div class="text-sm">
                  {{ formatApiFormat(item.api_format) }}
                </div>
                <div
                  class="text-xs text-muted-foreground truncate max-w-[130px]"
                  :title="providerKeyTitle(item)"
                >
                  {{ providerKeyLabel(item) }}
                </div>
              </TableCell>
              <TableCell class="text-center text-xs">
                {{ getRemainingTime(item.expire_at) }}
              </TableCell>
              <TableCell class="text-center">
                <span
                  class="text-sm"
                  :title="item.request_count_known === false ? t('ui.exactCountsAreUnavailableForThisCacheSource') : undefined"
                >{{ formatAffinityRequestCount(item) }}</span>
              </TableCell>
              <TableCell class="text-right">
                <Button
                  size="icon"
                  variant="ghost"
                  class="h-7 w-7 text-muted-foreground/70 hover:text-destructive"
                  :disabled="clearingRowAffinityKey === item.affinity_key"
                  :title="t('ui.clearCache')"
                  @click="clearSingleAffinity(item)"
                >
                  <Trash2 class="h-3.5 w-3.5" />
                </Button>
              </TableCell>
            </TableRow>
          </TableBody>
        </Table>
      </template>

      <template #mobile>
        <div
          v-for="item in paginatedAffinityList"
          :key="`m-${affinityRowKey(item)}`"
          class="p-4 space-y-2"
        >
          <div class="flex items-start justify-between gap-3">
            <div class="flex-1 min-w-0">
              <div class="flex items-center gap-1.5">
                <Badge
                  v-if="item.is_standalone"
                  variant="outline"
                  class="text-warning border-warning/30 text-[10px] px-1"
                >
                  {{ t('ui.independent') }}
                </Badge>
                <span class="text-sm font-medium truncate">{{ affinityUserLabel(item) }}</span>
              </div>
              <div class="text-xs text-muted-foreground mt-0.5">
                {{ affinityUserApiKeyLabel(item) }} · {{ item.user_api_key_prefix || truncateMiddle(item.affinity_key) }}
              </div>
            </div>
            <Button
              size="icon"
              variant="ghost"
              class="h-7 w-7 text-muted-foreground/70 hover:text-destructive shrink-0"
              :disabled="clearingRowAffinityKey === item.affinity_key"
              @click="clearSingleAffinity(item)"
            >
              <Trash2 class="h-3.5 w-3.5" />
            </Button>
          </div>
          <div class="flex flex-wrap items-center gap-2 text-xs text-muted-foreground">
            <span>{{ item.provider_name || t('chart.unknown') }}</span>
            <span>·</span>
            <span class="truncate max-w-[100px]">{{ affinityModelLabel(item) }}</span>
            <span>·</span>
            <Badge
              variant="outline"
              class="text-[10px] px-1.5 font-normal"
            >
              {{ formatClientFamily(item.client_family) }}
            </Badge>
          </div>
          <div class="flex items-center justify-between text-xs">
            <span class="text-muted-foreground">{{ formatApiFormat(item.api_format) }} · {{ providerKeyLabel(item) }}</span>
            <span>{{ getRemainingTime(item.expire_at) }} · {{ formatAffinityRequestCountUnit(item) }}</span>
          </div>
        </div>
      </template>

      <template #pagination>
        <Pagination
          v-if="affinityList.length > 0"
          :current="currentPage"
          :total="affinityList.length"
          :page-size="pageSize"
          cache-key="cache-monitoring-page-size"
          @update:current="currentPage = $event; handlePageChange()"
          @update:page-size="pageSize = $event"
        />
      </template>
    </ResponsiveTableLayout>

    <Card class="overflow-hidden">
      <div class="px-4 sm:px-6 py-3 sm:py-3.5 border-b border-border/60 flex flex-col sm:flex-row sm:items-center sm:justify-between gap-3 sm:gap-4">
        <div class="flex items-center gap-3 shrink-0">
          <Database class="h-5 w-5 text-muted-foreground hidden sm:block" />
          <h3 class="text-sm sm:text-base font-semibold">
            {{ t('ui.modelMappingCache') }}
          </h3>
        </div>
        <div class="flex flex-wrap items-center gap-2">
          <Button
            variant="ghost"
            size="icon"
            class="h-8 w-8 text-muted-foreground/70 hover:text-destructive"
            :title="t('ui.clearAllMappingCaches')"
            :disabled="clearingModelMapping || !modelMappingStats?.available"
            @click="clearAllModelMappingCache"
          >
            <Eraser class="h-4 w-4" />
          </Button>
          <RefreshButton
            :loading="modelMappingLoading"
            @click="fetchModelMappingStats"
          />
        </div>
      </div>

      <template v-if="hasMappings && modelMappingStats">
        <Table class="hidden md:table">
          <TableHeader>
            <TableRow>
              <TableHead class="w-[25%]">
                {{ t('ui.globalModel') }}
              </TableHead>
              <TableHead class="w-8 text-center" />
              <TableHead class="w-[30%]">
                {{ t('ui.mappedModel') }}
              </TableHead>
              <TableHead class="w-[25%]">
                {{ t('nav.providers') }}
              </TableHead>
              <TableHead class="w-[10%] text-center">
                {{ t('ui.remainingd6822b0') }}
              </TableHead>
              <TableHead class="w-[5%] text-right">
                {{ t('ui.actionsed31fbb') }}
              </TableHead>
            </TableRow>
          </TableHeader>
          <TableBody>
            <TableRow
              v-for="mapping in modelMappingStats.mappings"
              :key="mapping.mapping_name"
            >
              <TableCell>
                <div v-if="mapping.global_model_name">
                  <div class="text-sm font-medium">
                    {{ mapping.global_model_display_name || mapping.global_model_name }}
                  </div>
                  <div
                    v-if="mapping.global_model_display_name && mapping.global_model_display_name !== mapping.global_model_name"
                    class="text-xs text-muted-foreground font-mono"
                  >
                    {{ mapping.global_model_name }}
                  </div>
                </div>
                <span
                  v-else
                  class="text-sm text-muted-foreground"
                >-</span>
              </TableCell>
              <TableCell class="text-center">
                <ArrowRight class="h-4 w-4 text-muted-foreground" />
              </TableCell>
              <TableCell class="text-sm font-mono">
                {{ mapping.mapping_name }}
              </TableCell>
              <TableCell>
                <div
                  v-if="mapping.providers?.length"
                  class="flex flex-wrap gap-1"
                >
                  <Badge
                    v-for="provider in mapping.providers.slice(0, 3)"
                    :key="provider"
                    variant="outline"
                    class="text-xs"
                  >
                    {{ provider }}
                  </Badge>
                  <Badge
                    v-if="mapping.providers.length > 3"
                    variant="outline"
                    class="text-xs"
                  >
                    +{{ mapping.providers.length - 3 }}
                  </Badge>
                </div>
                <span
                  v-else
                  class="text-sm text-muted-foreground"
                >-</span>
              </TableCell>
              <TableCell class="text-center text-xs text-muted-foreground">
                {{ formatTTL(mapping.ttl) }}
              </TableCell>
              <TableCell class="text-right">
                <Button
                  size="icon"
                  variant="ghost"
                  class="h-6 w-6 text-muted-foreground/50 hover:text-destructive"
                  :disabled="clearingModelName === mapping.mapping_name"
                  :title="t('ui.clearCache')"
                  @click="clearModelMappingByName(mapping.mapping_name)"
                >
                  <X class="h-3.5 w-3.5" />
                </Button>
              </TableCell>
            </TableRow>
          </TableBody>
        </Table>

        <div class="md:hidden divide-y divide-border/40">
          <div
            v-for="mapping in modelMappingStats.mappings"
            :key="`m-${mapping.mapping_name}`"
            class="p-4 space-y-2"
          >
            <div class="flex items-center justify-between gap-2">
              <span class="text-sm font-medium truncate">{{ mapping.global_model_display_name || mapping.global_model_name || '-' }}</span>
              <Button
                size="icon"
                variant="ghost"
                class="h-6 w-6 text-muted-foreground/50 hover:text-destructive shrink-0"
                :disabled="clearingModelName === mapping.mapping_name"
                @click="clearModelMappingByName(mapping.mapping_name)"
              >
                <X class="h-3.5 w-3.5" />
              </Button>
            </div>
            <div class="flex items-center gap-2 text-xs text-muted-foreground">
              <ArrowRight class="h-3.5 w-3.5 shrink-0" />
              <span class="font-mono">{{ mapping.mapping_name }}</span>
            </div>
            <div
              v-if="mapping.providers?.length"
              class="flex flex-wrap gap-1"
            >
              <Badge
                v-for="provider in mapping.providers"
                :key="provider"
                variant="outline"
                class="text-xs"
              >
                {{ provider }}
              </Badge>
            </div>
          </div>
        </div>
      </template>

      <div
        v-if="hasUnmapped && modelMappingStats"
        class="px-6 py-4 border-t border-border/40"
      >
        <div class="text-xs text-muted-foreground mb-2">
          {{ t('ui.unmappedCacheEntries') }}
        </div>
        <div class="flex flex-wrap gap-1.5">
          <Badge
            v-for="entry in modelMappingStats.unmapped"
            :key="entry.mapping_name"
            :variant="getUnmappedStatusBadge(entry.status).variant"
            class="text-xs font-mono cursor-pointer"
            :title="t('ui.valueClickToClear', { value: getUnmappedStatusBadge(entry.status).text })"
            @click="clearModelMappingByName(entry.mapping_name)"
          >
            {{ entry.mapping_name }}
          </Badge>
        </div>
      </div>

      <div
        v-if="hasProviderMappings && modelMappingStats"
        class="border-t border-border/40"
      >
        <div class="px-6 py-3 text-xs text-muted-foreground border-b border-border/30 bg-muted/20">
          {{ t('ui.providerModelMappingCache') }}
        </div>
        <Table class="hidden md:table">
          <TableHeader>
            <TableRow>
              <TableHead class="w-[15%]">
                {{ t('nav.providers') }}
              </TableHead>
              <TableHead class="w-[25%]">
                {{ t('ui.requestedName') }}
              </TableHead>
              <TableHead class="w-8 text-center" />
              <TableHead class="w-[25%]">
                {{ t('ui.mappedModel') }}
              </TableHead>
              <TableHead class="w-[10%] text-center">
                {{ t('ui.remainingd6822b0') }}
              </TableHead>
              <TableHead class="w-[10%] text-center">
                {{ t('ui.count') }}
              </TableHead>
              <TableHead class="w-[7%] text-right">
                {{ t('ui.actionsed31fbb') }}
              </TableHead>
            </TableRow>
          </TableHeader>
          <TableBody>
            <template
              v-for="(mapping, index) in modelMappingStats.provider_model_mappings"
              :key="index"
            >
              <TableRow
                v-for="(alias, aliasIndex) in (mapping.aliases || [])"
                :key="`${index}-${aliasIndex}`"
              >
                <TableCell>
                  <Badge
                    variant="outline"
                    class="text-xs"
                  >
                    {{ mapping.provider_name }}
                  </Badge>
                </TableCell>
                <TableCell class="text-sm font-mono">
                  {{ alias }}
                </TableCell>
                <TableCell class="text-center">
                  <ArrowRight class="h-4 w-4 text-muted-foreground" />
                </TableCell>
                <TableCell class="text-sm font-mono font-medium">
                  {{ mapping.provider_model_name }}
                </TableCell>
                <TableCell class="text-center text-xs text-muted-foreground">
                  {{ formatTTL(mapping.ttl) }}
                </TableCell>
                <TableCell class="text-center text-sm">
                  {{ mapping.hit_count || 0 }}
                </TableCell>
                <TableCell class="text-right">
                  <Button
                    size="icon"
                    variant="ghost"
                    class="h-7 w-7 text-muted-foreground/70 hover:text-destructive"
                    :title="t('ui.clearCache')"
                    @click="clearProviderModelMapping(mapping.provider_id, mapping.global_model_id, `${mapping.provider_name} - ${alias}`)"
                  >
                    <Trash2 class="h-3.5 w-3.5" />
                  </Button>
                </TableCell>
              </TableRow>
            </template>
          </TableBody>
        </Table>
        <div class="md:hidden divide-y divide-border/40">
          <template
            v-for="(mapping, index) in modelMappingStats.provider_model_mappings"
            :key="`m-pm-${index}`"
          >
            <div
              v-for="(alias, aliasIndex) in (mapping.aliases || [])"
              :key="`m-pm-${index}-${aliasIndex}`"
              class="p-4 space-y-2"
            >
              <div class="flex items-center justify-between">
                <Badge
                  variant="outline"
                  class="text-xs"
                >
                  {{ mapping.provider_name }}
                </Badge>
                <div class="flex items-center gap-2">
                  <span class="text-xs text-muted-foreground">{{ formatTTL(mapping.ttl) }}</span>
                  <span class="text-xs">{{ mapping.hit_count || 0 }}{{ t('ui.times') }}</span>
                  <Button
                    size="icon"
                    variant="ghost"
                    class="h-6 w-6 text-muted-foreground/70 hover:text-destructive"
                    :title="t('ui.clearCache')"
                    @click="clearProviderModelMapping(mapping.provider_id, mapping.global_model_id, `${mapping.provider_name} - ${alias}`)"
                  >
                    <Trash2 class="h-3 w-3" />
                  </Button>
                </div>
              </div>
              <div class="flex items-center gap-2 text-sm">
                <span class="font-mono">{{ alias }}</span>
                <ArrowRight class="h-3.5 w-3.5 shrink-0 text-muted-foreground/60" />
                <span class="font-mono font-medium">{{ mapping.provider_model_name }}</span>
              </div>
            </div>
          </template>
        </div>
      </div>

      <div
        v-else-if="modelMappingStats?.available && !hasAnyMappingCache"
        class="px-6 py-8 text-center text-sm text-muted-foreground"
      >
        {{ t('ui.noModelResolutionCache') }}
      </div>
      <div
        v-else-if="modelMappingStats && !modelMappingStats.available"
        class="px-6 py-8 text-center text-sm text-muted-foreground"
      >
        {{ modelMappingStats.message || t('ui.redisIsDisabled') }}
      </div>
      <div
        v-else-if="modelMappingLoading"
        class="px-6 py-8 text-center text-sm text-muted-foreground"
      >
        {{ t('common.loading') }}
      </div>
    </Card>

    <Card class="overflow-hidden">
      <div class="px-4 sm:px-6 py-3 sm:py-3.5 border-b border-border/60 flex flex-col sm:flex-row sm:items-center sm:justify-between gap-3 sm:gap-4">
        <div class="flex items-center gap-3 shrink-0">
          <HardDrive class="h-5 w-5 text-muted-foreground hidden sm:block" />
          <h3 class="text-sm sm:text-base font-semibold">
            {{ t('ui.redisCacheManagement') }}
          </h3>
          <Badge
            v-if="redisCacheData?.total_keys !== undefined"
            variant="secondary"
          >
            {{ redisCacheData.total_keys }} {{ t('ui.keys') }}
          </Badge>
        </div>
        <RefreshButton
          :loading="redisCacheLoading"
          size="sm"
          :title="t('ui.refreshCacheCategories')"
          @click="fetchRedisCacheCategories"
        />
      </div>

      <div v-if="redisCacheData?.available && redisCacheData.categories.length > 0">
        <div
          v-if="redisCategoriesWithKeys.length > 0"
          class="divide-y divide-border/40"
        >
          <div
            v-for="cat in redisCategoriesWithKeys"
            :key="cat.key"
            class="flex items-center justify-between px-4 sm:px-6 py-2.5 hover:bg-muted/30 transition-colors"
          >
            <div class="flex-1 min-w-0">
              <div class="flex items-center gap-2">
                <span class="text-sm font-medium">{{ cat.name }}</span>
                <Badge variant="outline">
                  {{ cat.count }}
                </Badge>
              </div>
              <p class="text-xs text-muted-foreground mt-0.5 truncate">
                {{ cat.description }}
              </p>
            </div>
            <Button
              variant="ghost"
              size="sm"
              class="shrink-0 ml-3 text-destructive hover:text-destructive hover:bg-destructive/10"
              :disabled="clearingCategory === cat.key"
              :title="t('ui.clearThisCacheCategory')"
              @click="clearRedisCategory(cat.key, cat.name, cat.count)"
            >
              <Trash2 class="h-3.5 w-3.5" />
            </Button>
          </div>
        </div>
        <div
          v-if="redisCategoriesEmpty.length > 0"
          class="px-4 sm:px-6 py-3 border-t border-border/40 text-xs text-muted-foreground"
        >
          {{ t('ui.another') }} {{ redisCategoriesEmpty.length }} {{ t('ui.categoriesAreEmpty') }}{{ redisCategoriesEmpty.map(c => c.name).join('、') }}
        </div>
        <div
          v-if="redisCategoriesWithKeys.length === 0"
          class="px-6 py-8 text-center"
        >
          <HardDrive class="h-10 w-10 text-muted-foreground/30 mx-auto mb-2" />
          <p class="text-sm text-muted-foreground">
            {{ t('ui.allCacheCategoriesAreEmpty') }}
          </p>
        </div>
      </div>
      <div
        v-else-if="redisCacheData && !redisCacheData.available"
        class="px-6 py-8 text-center text-sm text-muted-foreground"
      >
        {{ redisCacheData.message || t('ui.redisIsDisabled') }}
      </div>
      <div
        v-else-if="redisCacheLoading"
        class="px-6 py-8 text-center text-sm text-muted-foreground"
      >
        {{ t('ui.scanningRedisCache') }}
      </div>
    </Card>

    <Card class="overflow-hidden">
      <div
        ref="analysisSectionRef"
        class="px-4 sm:px-6 py-3 sm:py-3.5 border-b border-border/60 flex flex-col sm:flex-row sm:items-center sm:justify-between gap-3 sm:gap-4"
      >
        <div class="flex items-center gap-3 shrink-0">
          <BarChart3 class="h-5 w-5 text-muted-foreground hidden sm:block" />
          <h3 class="text-sm sm:text-base font-semibold">
            {{ t('ui.ttlAnalysis') }}
          </h3>
          <span class="text-xs text-muted-foreground hidden sm:inline">{{ t('ui.analyzeUserRequestIntervalsAndRecommendAnAppropriateCacheTtl') }}</span>
        </div>
        <Select v-model="analysisHours">
          <SelectTrigger class="w-24 sm:w-28 h-8">
            <SelectValue :placeholder="t('ui.timePeriod')" />
          </SelectTrigger>
          <SelectContent>
            <SelectItem
              v-for="option in ANALYSIS_HOURS_OPTIONS"
              :key="option.value"
              :value="option.value"
            >
              {{ option.label }}
            </SelectItem>
          </SelectContent>
        </Select>
      </div>

      <div
        v-if="hitAnalysis"
        class="px-6 py-4 border-b border-border/40 bg-muted/30 grid grid-cols-2 md:grid-cols-5 gap-6"
      >
        <div
          v-for="metric in hitAnalysisMetrics"
          :key="metric.key"
        >
          <div class="text-xs text-muted-foreground">
            {{ metric.label }}
          </div>
          <div
            class="text-2xl font-bold"
            :class="metric.valueClass"
          >
            {{ metric.value }}
          </div>
          <div
            v-if="metric.sub"
            class="text-xs text-muted-foreground"
          >
            {{ metric.sub }}
          </div>
        </div>
      </div>

      <Table v-if="ttlAnalysis && ttlAnalysis.users.length > 0">
        <TableHeader>
          <TableRow>
            <TableHead class="w-10" />
            <TableHead class="w-[20%]">
              {{ t('auth.role.user') }}
            </TableHead>
            <TableHead class="w-[15%] text-center">
              {{ t('stats.metric.requests') }}
            </TableHead>
            <TableHead class="w-[15%] text-center">
              {{ t('ui.usageFrequency') }}
            </TableHead>
            <TableHead class="w-[15%] text-center">
              {{ t('ui.recommendedTtl') }}
            </TableHead>
            <TableHead>{{ t('ui.description') }}</TableHead>
          </TableRow>
        </TableHeader>
        <TableBody>
          <template
            v-for="user in ttlAnalysis.users"
            :key="user.group_id"
          >
            <TableRow
              class="cursor-pointer hover:bg-muted/50"
              @click="toggleUserExpand(user.group_id)"
            >
              <TableCell class="p-2">
                <button class="p-1 hover:bg-muted rounded">
                  <component
                    :is="expandedUserId === user.group_id ? ChevronDown : ChevronRight"
                    class="h-4 w-4 text-muted-foreground"
                  />
                </button>
              </TableCell>
              <TableCell class="text-sm font-medium">
                {{ user.username || t('ui.unknownUser') }}
              </TableCell>
              <TableCell class="text-center text-sm font-medium">
                {{ user.request_count }}
              </TableCell>
              <TableCell class="text-center">
                <span
                  class="text-sm"
                  :class="getFrequencyClass(user.recommended_ttl_minutes)"
                >{{ getFrequencyLabel(user.recommended_ttl_minutes) }}</span>
              </TableCell>
              <TableCell class="text-center">
                <Badge :variant="getTTLBadgeVariant(user.recommended_ttl_minutes)">
                  {{ user.recommended_ttl_minutes }} {{ t('ui.minutesbd957bc') }}
                </Badge>
              </TableCell>
              <TableCell class="text-xs text-muted-foreground">
                {{ formatIntervalDescription(user) }}
              </TableCell>
            </TableRow>
            <TableRow
              v-if="expandedUserId === user.group_id"
              class="bg-muted/30"
            >
              <TableCell
                colspan="6"
                class="p-0"
              >
                <div class="px-6 py-4">
                  <div class="flex items-center justify-between mb-3">
                    <h4 class="text-sm font-medium">
                      {{ t('ui.requestIntervalTimeline') }}
                    </h4>
                    <div class="flex items-center gap-3 text-xs text-muted-foreground">
                      <span
                        v-for="item in TIMELINE_LEGEND"
                        :key="item.labelKey"
                        class="flex items-center gap-1"
                      >
                        <span
                          class="w-2 h-2 rounded-full"
                          :class="item.color"
                        /> {{ t(item.labelKey) }}
                      </span>
                      <span
                        v-if="userTimelineData"
                        class="ml-2"
                      >{{ t('ui.total76e547a') }} {{ userTimelineData.total_points }} {{ t('ui.dataPoints') }}</span>
                    </div>
                  </div>
                  <div
                    v-if="userTimelineLoading"
                    class="h-64 flex items-center justify-center text-sm text-muted-foreground"
                  >
                    {{ t('common.loading') }}
                  </div>
                  <div
                    v-else-if="userTimelineData && userTimelineData.points.length > 0"
                    class="h-64"
                  >
                    <ScatterChart :data="userTimelineChartData" />
                  </div>
                  <div
                    v-else
                    class="h-64 flex items-center justify-center text-sm text-muted-foreground"
                  >
                    {{ t('stats.empty.title') }}
                  </div>
                </div>
              </TableCell>
            </TableRow>
          </template>
        </TableBody>
      </Table>

      <div
        v-else-if="ttlAnalysis && ttlAnalysis.users.length === 0"
        class="px-6 py-12 text-center"
      >
        <BarChart3 class="h-12 w-12 text-muted-foreground/50 mx-auto mb-3" />
        <p class="text-sm text-muted-foreground">
          {{ t('ui.noUserDataMatchesTheseCriteria') }}
        </p>
        <p class="text-xs text-muted-foreground mt-1">
          {{ t('ui.tryIncreasingTheAnalysisPeriodOrLoweringTheMinimumRequest') }}
        </p>
      </div>
      <div
        v-else-if="ttlAnalysisLoading"
        class="px-6 py-12 text-center text-sm text-muted-foreground"
      >
        {{ t('ui.analyzingUserRequestData') }}
      </div>
    </Card>
  </div>
</template>
