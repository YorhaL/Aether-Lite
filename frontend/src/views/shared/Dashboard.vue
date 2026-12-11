<template>
  <div class="space-y-6 px-4 sm:px-6 lg:px-0">
    <!-- 页面头部：统计卡片与系统公告 -->
    <div class="grid min-w-0 grid-cols-1 gap-4 min-[1440px]:grid-cols-[minmax(0,1fr)_240px] 2xl:grid-cols-[minmax(0,1fr)_260px]">
      <div class="min-w-0 flex flex-col">
        <Badge
          :variant="authStore.isAdmin ? 'default' : 'secondary'"
          class="mb-4 self-start uppercase tracking-[0.45em]"
        >
          {{ dashboardModeLabel }}
        </Badge>

        <div
          v-if="dashboardError && !isAdmin"
          role="alert"
          class="mb-4 flex items-center justify-between gap-3 text-sm text-destructive"
        >
          <span>{{ dashboardError }}</span>
          <Button
            variant="outline"
            size="sm"
            :disabled="loading"
            @click="loadDashboardData"
          >
            {{ getI18nLocale() === 'en-US' ? 'Retry' : kt('common.retry') }}
          </Button>
        </div>

        <!-- 主要统计卡片 -->
        <div
          class="grid gap-3 sm:gap-4"
          :class="isAdmin ? 'grid-cols-1 min-[480px]:grid-cols-2 xl:grid-cols-5' : 'grid-cols-2 xl:grid-cols-4'"
        >
          <template v-if="loading">
            <Card
              v-for="i in statSkeletonCount"
              :key="`skeleton-${i}`"
              class="p-5"
            >
              <Skeleton class="h-4 w-20 mb-4" />
              <Skeleton class="h-8 w-32 mb-2" />
              <Skeleton class="h-4 w-16" />
            </Card>
          </template>
          <template v-else>
            <Card
              v-for="(stat, index) in displayedStatCards"
              :key="stat.isEmpty ? `empty-${index}` : stat.name"
              :class="`relative overflow-hidden p-3 ${statCardBorders[index % statCardBorders.length]} ${isAdmin ? 'sm:p-4' : 'sm:p-5'}`"
            >
              <div
                class="pointer-events-none absolute -right-4 -top-6 h-28 w-28 rounded-full blur-3xl"
                :class="[statCardGlows[index % statCardGlows.length], stat.isEmpty ? 'opacity-20' : 'opacity-40']"
              />
              <div
                v-if="!isAdmin"
                class="absolute top-3 right-3 sm:top-5 sm:right-5 rounded-xl sm:rounded-2xl border border-border bg-card/50 p-2 sm:p-3 shadow-inner backdrop-blur-sm text-muted-foreground"
              >
                <component
                  :is="stat.icon"
                  class="h-4 w-4 sm:h-5 sm:w-5"
                />
              </div>
              <div :class="isAdmin ? 'grid min-w-0 grid-rows-[20px_36px_auto] gap-y-1' : ''">
                <p
                  class="text-xs font-semibold tracking-normal text-muted-foreground"
                  :class="isAdmin ? 'whitespace-nowrap leading-5' : 'min-h-10 pr-10 sm:pr-14 leading-snug break-words'"
                  :title="isAdmin ? statisticsScope : undefined"
                >
                  {{ stat.name }}
                </p>
                <template v-if="stat.isEmpty">
                  <p
                    class="font-semibold text-muted-foreground/50"
                    :class="isAdmin ? 'flex h-9 items-center text-3xl leading-none' : 'mt-2 sm:mt-4 text-xl sm:text-3xl'"
                  >
                    {{ isAdmin ? '—' : '--' }}
                  </p>
                  <p
                    class="text-[10px] sm:text-sm text-muted-foreground/50"
                    :class="isAdmin ? 'leading-5' : 'mt-0.5 sm:mt-1'"
                  >
                    {{ kt('stats.empty.title') }}
                  </p>
                </template>
                <template v-else>
                  <div
                    v-if="isAdmin"
                    class="flex h-9 min-w-0 items-center"
                  >
                    <MetricValue
                      :value="stat.value"
                      :max-font-size="30"
                      :title="stat.valueHint || stat.value"
                      class="w-full font-semibold leading-none tabular-nums text-foreground"
                    />
                  </div>
                  <p
                    v-else
                    :title="stat.valueHint"
                    class="mt-2 sm:mt-4 text-xl sm:text-3xl font-semibold tabular-nums text-foreground"
                  >
                    {{ stat.value }}
                  </p>
                  <p
                    v-if="stat.subValue"
                    :title="stat.totalHint || (isAdmin ? statisticsScope : undefined)"
                    class="break-words text-[10px] sm:text-sm text-muted-foreground"
                    :class="isAdmin ? 'leading-5' : 'mt-0.5 sm:mt-1'"
                  >
                    <span>{{ stat.subValue }}</span>
                    <span
                      v-if="stat.userChange"
                      class="ml-2 inline-flex gap-2 whitespace-nowrap tabular-nums"
                    >
                      <span
                        class="text-red-600 dark:text-red-400"
                        :title="t('今日新增', 'Added today')"
                      >+{{ metricCount(stat.userChange.added) }}</span>
                      <span
                        class="text-green-600 dark:text-green-400"
                        :title="t('今日减少', 'Removed today')"
                      >-{{ metricCount(stat.userChange.removed) }}</span>
                    </span>
                  </p>
                  <div
                    v-if="!isAdmin && (stat.change || stat.extraBadge)"
                    class="mt-1.5 sm:mt-2 flex items-center gap-1 sm:gap-1.5 flex-wrap"
                  >
                    <Badge
                      v-if="stat.change"
                      variant="secondary"
                      class="text-[9px] sm:text-xs"
                    >
                      {{ stat.change }}
                    </Badge>
                    <Badge
                      v-if="stat.extraBadge"
                      variant="secondary"
                      class="text-[9px] sm:text-xs"
                    >
                      {{ stat.extraBadge }}
                    </Badge>
                  </div>
                </template>
              </div>
            </Card>
          </template>
        </div>

        <div
          v-if="!isAdmin"
          data-testid="account-admission-status"
          class="mt-6"
        >
          <div class="mb-3 flex items-center justify-between">
            <h3 class="text-sm font-medium text-foreground">
              {{ keyedT('lite.textd36ec292') }}
            </h3>
            <Badge
              variant="outline"
              class="text-[10px]"
            >
              {{ keyedT('lite.textc3d92b20') }}
            </Badge>
          </div>
          <div class="divide-y divide-border border-y border-border">
            <template v-if="loadingAdmissionStatus">
              <div
                v-for="index in 3"
                :key="`admission-skeleton-${index}`"
                class="flex min-h-16 items-center gap-3 px-1 py-3"
              >
                <Skeleton class="h-9 w-9 flex-none" />
                <div class="min-w-0 flex-1">
                  <Skeleton class="h-4 w-24" />
                  <Skeleton class="mt-2 h-3 w-36" />
                </div>
                <Skeleton class="h-5 w-24 flex-none" />
              </div>
            </template>
            <template v-else-if="admissionRules.length > 0">
              <div
                v-for="rule in admissionRules"
                :key="rule.kind"
                data-admission-rule
                class="grid min-h-16 grid-cols-[minmax(0,1fr)_auto] items-center gap-3 px-1 py-3"
              >
                <div class="flex min-w-0 items-center gap-3">
                  <div class="flex h-9 w-9 flex-none items-center justify-center rounded-md border border-border bg-muted/30 text-muted-foreground">
                    <component
                      :is="ADMISSION_RULE_META[rule.kind].icon"
                      class="h-4 w-4"
                    />
                  </div>
                  <div class="min-w-0 flex-1">
                    <div class="flex flex-wrap items-center gap-2">
                      <p class="text-sm font-medium text-foreground">
                        {{ kt(ADMISSION_RULE_META[rule.kind].labelKey) }}
                      </p>
                      <Badge
                        v-if="rule.status === 'unlimited'"
                        variant="secondary"
                        class="text-[10px]"
                      >
                        {{ keyedT('lite.text09c4fc25') }}
                      </Badge>
                      <Badge
                        v-else-if="!rule.available"
                        variant="outline"
                        class="text-[10px] text-muted-foreground"
                      >
                        {{ keyedT('lite.text4dddd920') }}
                      </Badge>
                    </div>
                    <p
                      v-if="getAdmissionRuleMeta(rule)"
                      class="mt-0.5 truncate text-xs text-muted-foreground"
                    >
                      {{ getAdmissionRuleMeta(rule) }}
                    </p>
                    <div
                      v-if="getAdmissionRuleProgress(rule) !== null"
                      class="mt-2 h-1 w-full max-w-56 overflow-hidden rounded-full bg-muted"
                    >
                      <div
                        class="h-full rounded-full bg-primary transition-[width]"
                        :style="{ width: `${getAdmissionRuleProgress(rule)}%` }"
                      />
                    </div>
                  </div>
                </div>
                <p class="whitespace-nowrap text-right text-sm font-semibold text-foreground sm:text-base">
                  {{ formatAdmissionRuleValue(rule) }}
                </p>
              </div>
            </template>
            <div
              v-else
              class="flex min-h-16 items-center px-1 py-3 text-sm text-muted-foreground"
            >
              {{ keyedT('lite.text9127f77a') }}
            </div>
          </div>
        </div>

        <!-- 管理员：系统健康摘要 -->
        <div
          v-if="isAdmin"
          class="mt-6"
          :aria-busy="loading"
        >
          <div class="mb-3 flex items-center justify-between gap-2">
            <h3 class="text-sm font-medium text-foreground">
              {{ t('请求概况', 'Request overview') }}
            </h3>
            <Badge
              variant="outline"
              class="shrink-0 text-[10px]"
            >
              {{ t('实时', 'Live') }}
            </Badge>
          </div>
          <div class="grid grid-cols-2 gap-2 sm:grid-cols-3 sm:gap-3 xl:grid-cols-6">
            <Card
              v-for="(metric, index) in performanceCards"
              :key="metric.key"
              :data-request-metric="metric.key"
              :title="metric.tooltip"
              :tabindex="metric.tooltip ? 0 : undefined"
              class="relative min-w-0 p-3 sm:p-4"
              :class="statCardBorders[index % statCardBorders.length]"
            >
              <p class="text-xs font-semibold break-words text-muted-foreground">
                {{ metric.label }}
              </p>
              <Skeleton
                v-if="loading"
                class="mt-2 h-7 w-16"
              />
              <MetricValue
                v-else
                :value="metric.value"
                class="mt-2 font-semibold tabular-nums"
              />
            </Card>
          </div>
        </div>

        <!-- 普通用户：月度统计 -->
        <div
          v-else-if="!isAdmin && (hasCacheData || (userMonthlyCost !== null && userMonthlyCost > 0))"
          class="mt-6"
        >
          <div class="mb-3 flex items-center justify-between">
            <h3 class="text-sm font-medium text-foreground">
              {{ kt('ui.monthlyStatistics') }}
            </h3>
            <Badge
              variant="outline"
              class="uppercase tracking-[0.3em] text-[10px]"
            >
              Monthly
            </Badge>
          </div>
          <div class="grid grid-cols-2 gap-2 sm:gap-3 xl:grid-cols-4">
            <Card
              v-for="item in monthlyStatCards"
              :key="item.key"
              class="relative p-3 sm:p-4"
              :class="item.borderClass"
            >
              <component
                :is="item.icon"
                class="absolute top-3 right-3 h-3.5 w-3.5 sm:h-4 sm:w-4 text-muted-foreground"
              />
              <div class="pr-6">
                <p class="text-xs font-semibold tracking-normal break-words text-muted-foreground">
                  {{ item.label }}
                </p>
                <p class="mt-1.5 sm:mt-2 text-lg sm:text-xl font-semibold text-foreground">
                  {{ item.value }}
                </p>
              </div>
            </Card>
          </div>
        </div>
      </div>
      <div class="min-w-0 min-[1440px]:relative">
        <DashboardAnnouncements class="min-[1440px]:absolute min-[1440px]:inset-0" />
      </div>
    </div>

    <DashboardActivity
      v-if="isAdmin"
      :data="activityHeatmap"
      :consecutive-active-days="dashboardSnapshot?.consecutive_active_days ?? null"
      :active-days="dashboardSnapshot?.active_days ?? null"
      :scope-hint="activityScope"
      :loading="loading"
      :error="false"
      :timeline-data="isDemo ? demoTimeline : undefined"
    />

    <!-- 趋势图表筛选 -->
    <div class="flex flex-wrap items-center justify-between gap-3">
      <h3 class="text-xs font-semibold uppercase tracking-wider text-muted-foreground">
        {{ kt('ui.statisticsPeriod') }}
      </h3>
      <TimeRangePicker
        v-model="dailyTimeRange"
        :allow-hourly="!isAdmin"
        :show-granularity="!isAdmin"
      />
    </div>

    <div
      v-if="dailyError"
      role="alert"
      class="flex items-center justify-between gap-3 rounded-lg border border-border p-4 text-sm text-muted-foreground"
    >
      <span>{{ dailyError }}</span>
      <Button
        variant="outline"
        size="sm"
        @click="loadDailyStats"
      >
        {{ t('重试', 'Retry') }}
      </Button>
    </div>

    <!-- 趋势图表区域 -->
    <div
      v-if="!dailyError"
      class="grid grid-cols-1 gap-6 lg:grid-cols-2"
    >
      <Card
        v-for="chart in chartCards"
        :key="chart.key"
        class="p-5"
      >
        <h4 class="mb-3 text-xs font-semibold text-foreground uppercase tracking-wider">
          {{ chart.title }}
        </h4>
        <div
          v-if="loadingDaily"
          class="flex items-center justify-center h-[280px]"
        >
          <Skeleton class="h-full w-full" />
        </div>
        <div
          v-else
          style="height: 280px"
        >
          <component
            :is="chart.component"
            v-if="chart.hasData"
            :data="chart.data"
            :options="chart.options"
          />
          <div
            v-else
            class="flex h-full items-center justify-center text-xs text-muted-foreground"
          >
            {{ chart.emptyLabel }}
          </div>
        </div>
      </Card>
    </div>

    <p
      v-if="dailyCostsPartial && !loadingDaily"
      class="mt-3 text-xs text-amber-700 dark:text-amber-400"
    >
      {{ t('统计为已知数据小计，分布占比按已知金额计算', 'Statistics are known subtotals; distribution shares use known amounts') }}
    </p>

    <!-- 每日统计 -->
    <ResponsiveTableLayout
      v-if="!dailyError"
      :title="kt('ui.dailyStatistics')"
      :loading="loadingDaily"
      :empty="displayDailyStats.length === 0"
      breakpoint="sm"
      card-class="mt-6"
      header-class="sm:hidden px-4 py-3 border-b border-border/60"
      mobile-class="divide-y divide-border/60"
    >
      <template #loading>
        <div class="flex items-center justify-center gap-2 py-8">
          <Skeleton class="h-5 w-5 rounded-full" />
          <span class="text-muted-foreground text-xs">{{ kt('common.loading') }}</span>
        </div>
      </template>

      <template #empty>
        <div class="py-8 text-center text-muted-foreground text-xs">
          {{ kt('stats.empty.title') }}
        </div>
      </template>

      <template #mobile>
        <div
          v-for="stat in reversedDailyStats"
          :key="stat.date"
          class="p-4 space-y-2"
        >
          <div class="flex items-center justify-between">
            <span class="font-medium text-sm">{{ formatDailyDate(stat.date) }}</span>
            <Badge
              variant="success"
              class="text-[10px]"
            >
              {{ formatDailyCost(stat.cost) }}
              <span v-if="stat.billableAmount">{{ amountStatus(stat.billableAmount, t) }}</span>
            </Badge>
          </div>
          <div class="grid grid-cols-2 gap-2 text-xs">
            <div class="flex justify-between">
              <span class="text-muted-foreground">{{ kt('ui.request') }}</span>
              <span>{{ stat.requests.toLocaleString() }}</span>
            </div>
            <div class="flex justify-between">
              <span class="text-muted-foreground">Tokens</span>
              <span>{{ compactTokens(stat.tokens) }}</span>
            </div>
            <div class="flex justify-between">
              <span class="text-muted-foreground">{{ kt('ui.response') }}</span>
              <span>{{ formatResponseTime(stat.avg_response_time) }}</span>
            </div>
            <div class="flex justify-between">
              <span class="text-muted-foreground">{{ kt('ui.model') }}</span>
              <span>{{ stat.unique_models }}</span>
            </div>
          </div>
        </div>
      </template>

      <template #desktop>
        <Table>
          <TableHeader>
            <TableRow>
              <TableHead class="text-left">
                {{ kt('ui.date') }}
              </TableHead>
              <TableHead class="text-center">
                {{ kt('ui.requestCount') }}
              </TableHead>
              <TableHead class="text-center">
                Tokens
              </TableHead>
              <TableHead class="text-center">
                {{ kt('ui.cost7fe8603') }}
              </TableHead>
              <TableHead class="text-center">
                {{ kt('ui.averageResponse') }}
              </TableHead>
              <TableHead class="text-center">
                {{ kt('ui.modelsUsed') }}
              </TableHead>
              <TableHead
                v-if="isAdmin"
                class="text-center"
              >
                {{ kt('ui.providersUsed') }}
              </TableHead>
            </TableRow>
          </TableHeader>
          <TableBody>
            <TableRow
              v-for="stat in reversedDailyStats"
              :key="stat.date"
              :data-daily-date="stat.date"
            >
              <TableCell class="font-medium text-xs">
                {{ formatDailyDate(stat.date) }}
              </TableCell>
              <TableCell class="text-center text-xs">
                {{ stat.requests.toLocaleString() }}
              </TableCell>
              <TableCell class="text-center">
                <Badge
                  variant="secondary"
                  class="text-[10px]"
                >
                  {{ compactTokens(stat.tokens) }}
                </Badge>
              </TableCell>
              <TableCell class="text-center">
                <Badge
                  variant="success"
                  class="text-[10px]"
                >
                  {{ formatDailyCost(stat.cost) }}
                  <span v-if="stat.billableAmount">{{ amountStatus(stat.billableAmount, t) }}</span>
                </Badge>
              </TableCell>
              <TableCell class="text-center">
                <Badge
                  variant="outline"
                  class="text-[10px]"
                >
                  {{ formatResponseTime(stat.avg_response_time) }}
                </Badge>
              </TableCell>
              <TableCell class="text-center text-xs">
                {{ stat.unique_models }}
              </TableCell>
              <TableCell
                v-if="isAdmin"
                class="text-center text-xs"
              >
                {{ stat.unique_providers ?? '—' }}
              </TableCell>
            </TableRow>
          </TableBody>
        </Table>
      </template>

      <template #footer>
        <div
          v-if="displayDailyStats.length > 0 && !loadingDaily"
          class="border-t border-border bg-muted/30 backdrop-blur-sm px-4 py-3 text-xs"
          data-daily-total
        >
          <div class="grid grid-cols-2 gap-4 sm:grid-cols-4">
            <div
              v-for="item in dailyTotalItems"
              :key="item.key"
              class="text-center"
            >
              <div class="text-muted-foreground text-[10px]">
                {{ item.label }}
              </div>
              <div
                class="font-semibold"
                :class="item.valueClass"
              >
                {{ item.value }}
                <span v-if="item.suffix">{{ item.suffix }}</span>
              </div>
            </div>
          </div>
        </div>
      </template>
    </ResponsiveTableLayout>
  </div>
</template>

<script setup lang="ts">
import { ref, onMounted, computed, onBeforeUnmount, watch, markRaw, inject, type Component } from 'vue'
import { routeLocationKey } from 'vue-router'
import { useI18n, getI18nLocale, translate as keyedT, type MessageKey } from '@/i18n'
import { formatRelativeTime, formatTokens, formatCurrency } from '@/utils/format'
import { parseDateLike } from '@/utils/date'
import type { IntervalTimelineResponse } from '@/api/cache'
import { useAuthStore } from '@/stores/auth'
import { dashboardApi, type DashboardStat, type DashboardStatsResponse, type DailyStat, type ProviderSummary } from '@/api/dashboard'
import { overviewApi, type OverviewAmount, type OverviewDashboardCharts, type OverviewDashboardSummary, type OverviewRange } from '@/api/overview'
import { amountStatus, amountValue } from '@/features/overview/dashboard/amount'
import { chartDate, dashboardChartRange, modelDatasets, providerSlices } from '@/features/overview/dashboard/charts'
import { zonedInput } from '@/features/overview/query'
import { count, percent, timestamp } from '@/features/overview/format'
import DashboardActivity from '@/features/overview/dashboard/DashboardActivity.vue'
import DashboardAnnouncements from '@/features/overview/dashboard/DashboardAnnouncements.vue'
import MetricValue from '@/features/overview/components/MetricValue.vue'
import type { ActivityHeatmap } from '@/types/activity'
import { useOverviewI18n } from '@/features/overview/i18n'
import { getDateRangeFromPeriod } from '@/features/usage/composables/useDateRange'
import type { DateRangeParams } from '@/features/usage/types'
import { admissionApi, type AccountAdmissionRule, type AccountAdmissionRuleKind } from '@/api/admission'
import { Card, Badge, Button, Skeleton, Table, TableHeader, TableBody, TableRow, TableHead, TableCell } from '@/components/ui'
import { TimeRangePicker } from '@/components/common'
import ResponsiveTableLayout from '@/components/common/ResponsiveTableLayout.vue'
import BarChart from '@/components/charts/BarChart.vue'
import DoughnutChart from '@/components/charts/DoughnutChart.vue'
import LineChart from '@/components/charts/LineChart.vue'
import { Users, Activity, TrendingUp, DollarSign, Key, Hash, Zap, Database, Gauge, Layers3, CalendarClock } from 'lucide-vue-next'
import type { ChartData, ChartOptions, ChartDataset, TooltipItem } from 'chart.js'

const { t: kt, locale } = useI18n()
const authStore = useAuthStore()
const { t } = useOverviewI18n()

type DashboardStatCard = Omit<DashboardStat, 'icon'> & {
  icon: Component
  isEmpty?: boolean
  userChange?: { added: number; removed: number }
  valueHint?: string
  totalHint?: string
}

const CHART_COLORS = [
  'rgba(59, 130, 246, 0.8)',
  'rgba(239, 68, 68, 0.8)',
  'rgba(16, 185, 129, 0.8)',
  'rgba(245, 158, 11, 0.8)',
  'rgba(139, 92, 246, 0.8)',
  'rgba(6, 182, 212, 0.8)',
  'rgba(132, 204, 22, 0.8)',
  'rgba(249, 115, 22, 0.8)',
]

const ADMISSION_RULE_META: Record<AccountAdmissionRuleKind, { labelKey: MessageKey; icon: Component }> = {
  request_count: { labelKey: 'ui.admissionRuleRequestsPerMinute', icon: Gauge },
  concurrent_requests: { labelKey: 'ui.admissionRuleConcurrentRequests', icon: Layers3 },
  usage_cost_usd: { labelKey: 'ui.admissionRuleDailySpendLimit', icon: CalendarClock },
}

const statCardBorders = [
  'border-book-cloth/30 dark:border-book-cloth/25',
  'border-kraft/30 dark:border-kraft/25',
  'border-manilla/40 dark:border-manilla/30',
  'border-book-cloth/25 dark:border-kraft/25',
]
const statCardGlows = ['bg-book-cloth/30', 'bg-kraft/30', 'bg-manilla/35', 'bg-kraft/30']
const iconMap: Record<string, Component> = { Users, Activity, TrendingUp, DollarSign, Key, Hash, Zap, Database }

const isAdmin = computed(() => authStore.canAccessAdmin)
const route = inject(routeLocationKey, undefined)
const isDemo = computed(() => import.meta.env.DEV && isAdmin.value && route?.query.demo === '1')
const demoTimeline = ref<IntervalTimelineResponse | null>(null)
const dashboardModeLabel = computed(() => {
  if (isDemo.value) return t('演示数据', 'DEMO DATA')
  if (authStore.isAdmin) return 'ADMIN MODE'
  if (authStore.isAuditAdmin) return 'AUDIT MODE'
  return 'PERSONAL MODE'
})

const personalStats = ref<DashboardStatCard[]>([])
const dashboardSnapshot = ref<OverviewDashboardSummary | null>(null)
const stats = computed(() =>
  isAdmin.value ? (dashboardSnapshot.value ? adminStatCards(dashboardSnapshot.value) : []) : personalStats.value
)

const emptyStatPlaceholders = computed<DashboardStatCard[]>(() =>
  isAdmin.value
    ? [
        { name: '今日请求', value: '', icon: Activity, isEmpty: true },
        { name: '今日 Token', value: '', icon: Hash, isEmpty: true },
        { name: '今日缓存', value: '', icon: Database, isEmpty: true },
        { name: '今日消费', value: '', icon: DollarSign, isEmpty: true },
        { name: '今日活跃用户', value: '', icon: Users, isEmpty: true },
      ]
    : [
        { name: '今日请求', value: '', icon: Activity, isEmpty: true },
        { name: '今日 Tokens', value: '', icon: Hash, isEmpty: true },
        { name: 'API Keys', value: '', icon: Key, isEmpty: true },
        { name: '今日费用', value: '', icon: DollarSign, isEmpty: true },
      ]
)
const displayedStatCards = computed(() => (stats.value.length > 0 ? stats.value : emptyStatPlaceholders.value))
const statSkeletonCount = computed(() => emptyStatPlaceholders.value.length)

const statsSince = computed(() => timestamp(dashboardSnapshot.value?.stats_since, dashboardSnapshot.value?.timezone))
const statisticsScope = computed(() =>
  `${t('统计自', 'Statistics since')} ${statsSince.value} · ${t('更新于', 'Updated at')} ${timestamp(dashboardSnapshot.value?.generated_at, dashboardSnapshot.value?.timezone)}`
)
const activityScope = computed(() => [
  statisticsScope.value,
  t('展示近365天', 'Last 365 days shown'),
  dashboardSnapshot.value?.activity_timezone ?? dashboardSnapshot.value?.timezone,
].filter(Boolean).join(' · '))

const activityHeatmap = computed<ActivityHeatmap | null>(() => {
  const snapshot = dashboardSnapshot.value
  if (!snapshot) return null
  const dateParts = new Intl.DateTimeFormat('en', {
    timeZone: snapshot.activity_timezone ?? snapshot.timezone,
    year: 'numeric',
    month: '2-digit',
    day: '2-digit',
  }).formatToParts(new Date(snapshot.generated_at))
  const datePart = (type: Intl.DateTimeFormatPartTypes) => Number(dateParts.find(part => part.type === type)?.value)
  const today = Date.UTC(datePart('year'), datePart('month') - 1, datePart('day'))
  const requestsByDate = new Map(snapshot.activity_days.map(day => [day.date, day.requests]))
  const days = Array.from({ length: 365 }, (_, index) => {
    const date = new Date(today - (364 - index) * 86_400_000).toISOString().slice(0, 10)
    return { date, requests: requestsByDate.get(date) ?? 0 }
  })
  return {
    start_date: days[0].date,
    end_date: days[364].date,
    total_days: 365,
    max_requests: days.reduce((max, day) => Math.max(max, day.requests), 0),
    days,
  }
})

const metricCount = (value: number | null | undefined) => (value == null || !Number.isFinite(value) ? '—' : count(value))
const compactTokens = (value: number | null | undefined) => (value == null ? '—' : formatTokens(value))
function cacheHitRate(metrics: { cache_read_tokens: number | null; cache_input_tokens: number | null } | undefined): string {
  const read = metrics?.cache_read_tokens
  const input = metrics?.cache_input_tokens
  return read != null && input != null && Number.isFinite(read) && Number.isFinite(input) && input > 0
    ? percent(read / input)
    : '—'
}

const performanceCards = computed(() => {
  const today = dashboardSnapshot.value?.today
  const concurrency = dashboardSnapshot.value?.concurrency
  const duration = (value: number | null | undefined) => {
    if (value == null || !Number.isFinite(value)) return '—'
    return value < 1000 ? `${count(value)}ms` : `${count(value / 1000)}s`
  }
  const concurrencyAvailable = concurrency && concurrency.coverage !== 'unavailable'
  const concurrencyNote = concurrency?.coverage === 'complete'
    ? t('当前节点 · 今日观测', 'Current node · Observed today')
    : concurrency?.coverage === 'partial'
      ? t('当前节点 · 部分时段', 'Current node · Partial observation')
      : t('当前节点 · 暂无观测', 'Current node · No observation')
  const concurrencyTooltip = `${concurrencyNote} · ${t('有效观测时间', 'Observed interval')}: ${timestamp(concurrency?.observed_from, dashboardSnapshot.value?.timezone)} — ${timestamp(concurrency?.observed_through, dashboardSnapshot.value?.timezone)}`
  return [
    { key: 'first-byte', label: t('平均首字', 'Avg first byte'), value: duration(today?.avg_first_byte_ms) },
    { key: 'response', label: t('平均响应', 'Avg response'), value: duration(today?.avg_response_ms) },
    { key: 'concurrency-avg', label: t('平均并发', 'Average concurrency'), value: metricCount(concurrencyAvailable ? concurrency.avg : null), tooltip: concurrencyTooltip },
    { key: 'concurrency-peak', label: t('峰值并发', 'Peak concurrency'), value: metricCount(concurrencyAvailable ? concurrency.peak : null), tooltip: concurrencyTooltip },
    { key: 'stream', label: t('流式请求', 'Streaming requests'), value: metricCount(today?.stream_requests) },
    { key: 'standard', label: t('标准请求', 'Standard requests'), value: metricCount(today?.standard_requests) },
  ]
})

const cacheStats = ref<{
  cache_creation_tokens: number
  cache_read_tokens: number
  cache_creation_cost?: number
  cache_read_cost?: number
  cache_hit_rate?: number
  total_cache_tokens: number
} | null>(null)
const userMonthlyCost = ref<number | null>(null)
const admissionRules = ref<AccountAdmissionRule[]>([])
const loadingAdmissionStatus = ref(false)
const hasCacheData = computed(() => Boolean(cacheStats.value && cacheStats.value.total_cache_tokens > 0))

const monthlyStatCards = computed(() => {
  const items: Array<{ key: string; icon: Component; borderClass: string; label: string; value: string }> = []
  if (cacheStats.value) {
    items.push(
      { key: 'hit', icon: Database, borderClass: 'border-book-cloth/30', label: kt('ui.cacheHitRate'), value: `${cacheStats.value.cache_hit_rate || 0}%` },
      { key: 'read', icon: Hash, borderClass: 'border-kraft/30', label: kt('ui.cacheRead1ded655'), value: formatTokens(cacheStats.value.cache_read_tokens) },
      { key: 'create', icon: Database, borderClass: 'border-book-cloth/25', label: kt('ui.cacheCreation'), value: formatTokens(cacheStats.value.cache_creation_tokens) }
    )
  }
  if (userMonthlyCost.value !== null) {
    items.push({ key: 'cost', icon: DollarSign, borderClass: 'border-manilla/40', label: kt('ui.costThisMonth'), value: formatCurrency(userMonthlyCost.value) })
  }
  return items
})

const formatAdmissionAmount = (rule: AccountAdmissionRule, value: number) =>
  rule.kind === 'usage_cost_usd' ? formatCurrency(value) : Math.max(0, Math.floor(value)).toLocaleString()

function formatAdmissionRuleValue(rule: AccountAdmissionRule): string {
  const limit = rule.limit > 0 ? formatAdmissionAmount(rule, rule.limit) : keyedT('lite.text09c4fc25')
  if (rule.used === null) return rule.limit > 0 ? `-- / ${limit}` : limit
  return `${formatAdmissionAmount(rule, rule.used)} / ${limit}`
}

function formatAdmissionResetAt(rule: AccountAdmissionRule): string {
  if (!rule.reset_at) return ''
  const resetAt = new Date(rule.reset_at)
  if (Number.isNaN(resetAt.getTime())) return ''
  const options: Intl.DateTimeFormatOptions = rule.kind === 'usage_cost_usd'
    ? { month: '2-digit', day: '2-digit', hour: '2-digit', minute: '2-digit', hour12: false, timeZone: rule.timezone }
    : { hour: '2-digit', minute: '2-digit', second: '2-digit', hour12: false }
  return new Intl.DateTimeFormat(locale.value || 'zh-CN', options).format(resetAt)
}

function getAdmissionRuleMeta(rule: AccountAdmissionRule): string {
  if (!rule.available || rule.kind === 'concurrent_requests') return ''
  const resetAt = formatAdmissionResetAt(rule)
  if (!resetAt) return rule.timezone || ''
  return rule.kind === 'usage_cost_usd' && rule.timezone
    ? kt('ui.admissionTimezoneResetsAt', { timezone: rule.timezone, time: resetAt })
    : kt('ui.admissionResetsAt', { time: resetAt })
}

function getAdmissionRuleProgress(rule: AccountAdmissionRule): number | null {
  if (!rule.available || rule.used === null || rule.limit <= 0) return null
  return Math.min(100, Math.max(0, (rule.used / rule.limit) * 100))
}

const dailyStats = ref<DailyStat[]>([])
const providerSummary = ref<ProviderSummary[]>([])
const adminDailyCharts = ref<OverviewDashboardCharts | null>(null)
const adminDailyRange = ref<OverviewRange | null>(null)

type DisplayDailyStat = Omit<DailyStat, 'tokens' | 'cost' | 'avg_response_time' | 'model_breakdown' | 'unique_providers'> & {
  tokens: number | null
  cost: number | null
  avg_response_time: number | null
  unique_providers?: number | null
  billableAmount?: OverviewAmount
}

const displayDailyStats = computed<DisplayDailyStat[]>(() => {
  if (!isAdmin.value || (import.meta.env.DEV && isDemo.value)) return dailyStats.value
  const charts = adminDailyCharts.value
  if (!charts) return []
  return charts.series.map(day => ({
    date: day.bucket_start,
    requests: day.request_count,
    tokens: day.total_tokens,
    cost: amountValue(day.billable_amount),
    billableAmount: day.billable_amount,
    avg_response_time: day.latency_ms.avg === null ? null : day.latency_ms.avg / 1000,
    unique_models: new Set(charts.models.filter(m => Date.parse(m.bucket_start) === Date.parse(day.bucket_start) && m.id !== null).map(m => m.id)).size,
    unique_providers: day.unique_providers,
  }))
})
const reversedDailyStats = computed(() => displayDailyStats.value.slice().reverse())

const dailyTimeRange = ref<DateRangeParams>({ ...getDateRangeFromPeriod('last7days'), granularity: 'day' })
const loadingDaily = ref(false)
const dailyError = ref('')
const loading = ref(false)
const dashboardError = ref('')
let dashboardRequestId = 0
let dashboardController: AbortController | null = null
let dashboardTimezone: string | null = null
let dailyStatsRequestId = 0
let dailyStatsController: AbortController | null = null
let dailyStatsDebounceTimer: ReturnType<typeof setTimeout> | null = null

const totalStats = computed(() => {
  if (isAdmin.value && adminDailyCharts.value) {
    const summary = adminDailyCharts.value.summary
    return {
      requests: summary.request_count,
      tokens: summary.total_tokens,
      cost: amountValue(summary.billable_amount),
      avgResponseTime: summary.latency_ms.avg === null ? null : summary.latency_ms.avg / 1000,
    }
  }
  const totals = dailyStats.value.reduce(
    (acc, stat) => {
      acc.requests += stat.requests
      acc.tokens += stat.tokens
      acc.cost += stat.cost
      acc.totalResponseTime += stat.avg_response_time * stat.requests
      return acc
    },
    { requests: 0, tokens: 0, cost: 0, totalResponseTime: 0 }
  )
  return {
    requests: totals.requests,
    tokens: totals.tokens,
    cost: totals.cost,
    avgResponseTime: totals.requests > 0 ? totals.totalResponseTime / totals.requests : 0,
  }
})

const dailyTotalItems = computed(() => [
  { key: 'requests', label: kt('ui.totalRequests'), value: totalStats.value.requests.toLocaleString(), valueClass: 'text-foreground', suffix: '' },
  { key: 'tokens', label: kt('ui.totalTokens6a53a4d'), value: compactTokens(totalStats.value.tokens), valueClass: 'text-book-cloth dark:text-kraft', suffix: '' },
  {
    key: 'cost',
    label: kt('ui.totalCost'),
    value: formatDailyCost(totalStats.value.cost),
    valueClass: 'text-amber-600 dark:text-amber-400',
    suffix: adminDailyCharts.value ? amountStatus(adminDailyCharts.value.summary.billable_amount, t) : '',
  },
  { key: 'response', label: kt('ui.averageResponse'), value: formatResponseTime(totalStats.value.avgResponseTime), valueClass: 'text-book-cloth dark:text-kraft', suffix: '' },
])

const dailyModelCostChartData = computed<ChartData<'bar'>>(() => {
  if (isAdmin.value && adminDailyCharts.value && adminDailyRange.value) {
    const timezone = adminDailyRange.value.timezone
    return {
      labels: adminDailyCharts.value.series.map(day => chartDate(day.bucket_start, timezone)),
      datasets: modelDatasets(adminDailyCharts.value, t('未知模型', 'Unknown model'), t('其他模型', 'Other models')),
    }
  }
  if (dailyStats.value.length === 0) return { labels: [], datasets: [] }

  const modelTotalCost = new Map<string, number>()
  for (const day of dailyStats.value) {
    for (const mb of day.model_breakdown ?? []) {
      modelTotalCost.set(mb.model, (modelTotalCost.get(mb.model) || 0) + mb.cost)
    }
  }
  const modelList = Array.from(modelTotalCost.keys()).sort((a, b) => (modelTotalCost.get(b) || 0) - (modelTotalCost.get(a) || 0))
  const datasets: ChartDataset<'bar', number[]>[] = modelList.map((model, index) => ({
    label: model.replace('claude-', '').replace('gpt-', ''),
    data: dailyStats.value.map(day => day.model_breakdown?.find(mb => mb.model === model)?.cost ?? 0),
    backgroundColor: CHART_COLORS[index % CHART_COLORS.length],
    borderRadius: 2,
    stack: 'stack0',
    barPercentage: 0.6,
    categoryPercentage: 0.7,
  }))
  return { labels: dailyStats.value.map(stat => formatDateForChart(stat.date)), datasets }
})

const hasDailyModelCost = computed(() =>
  dailyModelCostChartData.value.datasets.some(ds => ds.data.some(v => typeof v === 'number' && v !== 0))
)
const dailyCostsPartial = computed(() => {
  const data = adminDailyCharts.value
  if (!data) return false
  const amounts = [data.summary, ...data.series, ...data.models, ...data.providers].map(row => row.billable_amount)
  return amounts.some(a => amountValue(a) !== null)
    && amounts.some(a => amountValue(a) === null || a.status === 'known_subtotal' || a.status === 'estimated_subtotal')
})
const dailyCostEmptyLabel = computed(() => {
  const data = adminDailyCharts.value
  if (!data) return t('暂无数据', 'No data')
  const amount = amountValue(data.summary.billable_amount)
  if (amount === null || dailyCostsPartial.value) return t('费用尚未确认', 'Cost not yet known')
  if (amount > 0) return t('暂无费用明细', 'No cost breakdown available')
  return data.summary.request_count === 0 ? t('暂无数据', 'No data') : t('此周期暂无计费费用', 'No billable cost in this period')
})

const dailyModelCostChartOptions = computed<ChartOptions<'bar'>>(() => ({
  responsive: true,
  maintainAspectRatio: false,
  interaction: { mode: 'index', intersect: false },
  scales: {
    x: { stacked: true, ticks: { font: { size: 10 } } },
    y: {
      stacked: true,
      title: { display: true, text: getI18nLocale() === 'en-US' ? 'Cost ($)' : '费用 ($)', color: 'rgb(107, 114, 128)', font: { size: 10 } },
      ticks: { font: { size: 10 } },
    },
  },
  plugins: {
    legend: { display: true, position: 'bottom', labels: { font: { size: 10 }, boxWidth: 12, padding: 8 } },
    tooltip: {
      callbacks: {
        label: (context: TooltipItem<'bar'>) => {
          const value = typeof context.raw === 'number' ? context.raw : 0
          return value === 0 ? '' : `${context.dataset.label}: $${value.toFixed(4)}`
        },
        footer: (items: TooltipItem<'bar'>[]) => {
          const total = items.reduce((sum, item) => sum + (typeof item.raw === 'number' ? item.raw : 0), 0)
          return `${getI18nLocale() === 'en-US' ? 'Total' : '总计'}: $${total.toFixed(4)}`
        },
      },
    },
  },
}))

const providerCostChartData = computed<ChartData<'doughnut'>>(() => {
  const entries = isAdmin.value && adminDailyCharts.value
    ? providerSlices(adminDailyCharts.value.providers, t('未知提供商', 'Unknown provider'), t('其他提供商', 'Other providers'))
    : providerSummary.value.map(p => ({ label: p.provider, value: p.cost }))
  if (entries.length === 0) return { labels: [], datasets: [] }
  return {
    labels: entries.map(item => item.label),
    datasets: [{
      data: entries.map(item => item.value),
      backgroundColor: entries.map((_, i) => CHART_COLORS[i % CHART_COLORS.length]),
      borderWidth: 2,
      borderColor: 'rgba(255, 255, 255, 0.1)',
    }],
  }
})

const providerCostChartOptions = computed<ChartOptions<'doughnut'>>(() => ({
  responsive: true,
  maintainAspectRatio: false,
  cutout: '60%',
  plugins: {
    legend: { position: 'right', labels: { font: { size: 10 }, boxWidth: 12, padding: 8 } },
    tooltip: {
      callbacks: {
        label: (context) => {
          const value = context.raw as number
          const total = (context.dataset.data as number[]).reduce((a, b) => a + b, 0)
          return `${context.label}: $${value.toFixed(4)} (${total > 0 ? ((value / total) * 100).toFixed(1) : '0'}%)`
        },
      },
    },
  },
}))

const dailyUsageTrendChartData = computed<ChartData<'line'>>(() => {
  if (isAdmin.value || dailyStats.value.length === 0) return { labels: [], datasets: [] }
  return {
    labels: dailyStats.value.map(stat => formatDateForChart(stat.date)),
    datasets: [
      {
        label: getI18nLocale() === 'en-US' ? 'Requests' : '请求数',
        data: dailyStats.value.map(stat => stat.requests),
        borderColor: 'rgba(59, 130, 246, 0.8)',
        backgroundColor: 'rgba(59, 130, 246, 0.1)',
        fill: true,
        tension: 0.3,
        yAxisID: 'y',
      },
      {
        label: 'Tokens (K)',
        data: dailyStats.value.map(stat => stat.tokens / 1000),
        borderColor: 'rgba(16, 185, 129, 0.8)',
        backgroundColor: 'rgba(16, 185, 129, 0.1)',
        fill: true,
        tension: 0.3,
        yAxisID: 'y1',
      },
    ],
  }
})

const dailyUsageTrendChartOptions = computed<ChartOptions<'line'>>(() => {
  if (isAdmin.value) return {} as ChartOptions<'line'>
  return {
    responsive: true,
    maintainAspectRatio: false,
    interaction: { mode: 'index', intersect: false },
    scales: {
      x: { ticks: { font: { size: 10 } } },
      y: {
        type: 'linear',
        display: true,
        position: 'left',
        title: { display: true, text: getI18nLocale() === 'en-US' ? 'Requests' : '请求数', color: 'rgb(107, 114, 128)', font: { size: 10 } },
        ticks: { font: { size: 10 } },
      },
      y1: {
        type: 'linear',
        display: true,
        position: 'right',
        title: { display: true, text: 'Tokens (K)', color: 'rgb(107, 114, 128)', font: { size: 10 } },
        ticks: { font: { size: 10 } },
        grid: { drawOnChartArea: false },
      },
    },
    plugins: {
      legend: { display: true, position: 'bottom', labels: { font: { size: 10 }, boxWidth: 12, padding: 8 } },
      tooltip: {
        callbacks: {
          label: (context) => {
            const value = context.raw as number
            return context.dataset.label === 'Tokens (K)' ? `${context.dataset.label}: ${value.toFixed(1)}K` : `${context.dataset.label}: ${value}`
          },
        },
      },
    },
  }
})

const chartCards = computed<Array<{
  key: string
  title: string
  component: Component
  hasData: boolean
  data: unknown
  options: unknown
  emptyLabel: string
}>>(() => {
  if (isAdmin.value) {
    return [
      {
        key: 'admin-model-cost',
        title: kt('ui.dailyModelCosts'),
        component: markRaw(BarChart),
        hasData: Boolean(dailyModelCostChartData.value.labels?.length && hasDailyModelCost.value),
        data: dailyModelCostChartData.value,
        options: dailyModelCostChartOptions.value,
        emptyLabel: dailyCostEmptyLabel.value,
      },
      {
        key: 'admin-provider-cost',
        title: kt('ui.providerCostDistribution2224786'),
        component: markRaw(DoughnutChart),
        hasData: Boolean(providerCostChartData.value.labels?.length),
        data: providerCostChartData.value,
        options: providerCostChartOptions.value,
        emptyLabel: dailyCostEmptyLabel.value,
      },
    ]
  }
  return [
    {
      key: 'user-usage-trend',
      title: kt('ui.dailyUsageTrends'),
      component: markRaw(LineChart),
      hasData: Boolean(dailyUsageTrendChartData.value.labels?.length),
      data: dailyUsageTrendChartData.value,
      options: dailyUsageTrendChartOptions.value,
      emptyLabel: kt('stats.empty.title'),
    },
    {
      key: 'user-model-cost',
      title: kt('ui.dailyModelCosts'),
      component: markRaw(BarChart),
      hasData: Boolean(dailyModelCostChartData.value.labels?.length),
      data: dailyModelCostChartData.value,
      options: dailyModelCostChartOptions.value,
      emptyLabel: kt('stats.empty.title'),
    },
  ]
})

onMounted(async () => {
  await Promise.all([
    loadDashboardData(),
    loadDailyStats(),
    ...(!isAdmin.value ? [loadAdmissionStatus()] : []),
  ])
})

onBeforeUnmount(() => {
  if (dailyStatsDebounceTimer) {
    clearTimeout(dailyStatsDebounceTimer)
    dailyStatsDebounceTimer = null
  }
  dailyStatsRequestId += 1
  dailyStatsController?.abort()
  dailyStatsController = null
  dashboardRequestId += 1
  dashboardController?.abort()
  dashboardController = null
})

async function loadDashboardData() {
  if (isAdmin.value) return loadAdminDashboard()
  const requestId = ++dashboardRequestId
  loading.value = true
  dashboardError.value = ''
  try {
    const statsData = await dashboardApi.getStats({
      timezone: dailyTimeRange.value.timezone,
      tz_offset_minutes: dailyTimeRange.value.tz_offset_minutes,
    })
    if (requestId !== dashboardRequestId) return
    personalStats.value = statsData.stats.map(stat => ({ ...stat, icon: markRaw(iconMap[stat.icon] || Activity) }))
    applyDashboardDetails(statsData)
  } catch {
    if (requestId !== dashboardRequestId) return
    dashboardError.value = getI18nLocale() === 'en-US' ? 'Dashboard statistics could not be loaded.' : '仪表盘统计加载失败，请重试。'
  } finally {
    if (requestId === dashboardRequestId) loading.value = false
  }
}

async function loadAdmissionStatus() {
  loadingAdmissionStatus.value = true
  try {
    admissionRules.value = (await admissionApi.getAccountStatus()).rules
  } catch {
    admissionRules.value = []
  } finally {
    loadingAdmissionStatus.value = false
  }
}

async function loadDailyStats() {
  dailyStatsController?.abort()
  const controller = new AbortController()
  dailyStatsController = controller
  const requestId = ++dailyStatsRequestId
  loadingDaily.value = true
  dailyError.value = ''
  try {
    if (isAdmin.value && !(import.meta.env.DEV && isDemo.value)) {
      const range = dashboardChartRange(dailyTimeRange.value)
      const response = await overviewApi.dashboardCharts(range, controller.signal)
      if (requestId !== dailyStatsRequestId || controller.signal.aborted) return
      adminDailyCharts.value = response.data
      adminDailyRange.value = range
      dailyStats.value = []
      providerSummary.value = []
    } else {
      const response = import.meta.env.DEV && isDemo.value
        ? (await import('@/features/overview/dashboard/demo')).createDashboardDailyDemo(dailyTimeRange.value)
        : await dashboardApi.getDailyStats(dailyTimeRange.value)
      if (requestId !== dailyStatsRequestId || controller.signal.aborted) return
      adminDailyCharts.value = null
      adminDailyRange.value = null
      dailyStats.value = response.daily_stats
      providerSummary.value = response.provider_summary || []
    }
  } catch {
    if (requestId !== dailyStatsRequestId || controller.signal.aborted) return
    if (isAdmin.value) dailyError.value = t('统计加载失败，请重试', 'Statistics could not be loaded. Please retry.')
    dailyStats.value = []
    providerSummary.value = []
    adminDailyCharts.value = null
    adminDailyRange.value = null
  } finally {
    if (requestId === dailyStatsRequestId) {
      loadingDaily.value = false
      dailyStatsController = null
    }
  }
}

function scheduleDailyStatsLoad() {
  dailyStatsController?.abort()
  dailyStatsRequestId += 1
  loadingDaily.value = true
  if (dailyStatsDebounceTimer) clearTimeout(dailyStatsDebounceTimer)
  dailyStatsDebounceTimer = setTimeout(() => {
    dailyStatsDebounceTimer = null
    void loadDailyStats()
  }, 120)
}

watch(() => JSON.stringify([
  dailyTimeRange.value.from, dailyTimeRange.value.to,
  dailyTimeRange.value.start_date, dailyTimeRange.value.end_date,
  dailyTimeRange.value.preset, dailyTimeRange.value.granularity,
  dailyTimeRange.value.timezone, dailyTimeRange.value.tz_offset_minutes,
]), scheduleDailyStatsLoad)

watch(isDemo, () => {
  dashboardController?.abort()
  dashboardController = null
  dashboardSnapshot.value = null
  demoTimeline.value = null
  dailyStatsRequestId += 1
  dailyStatsController?.abort()
  dailyStats.value = []
  providerSummary.value = []
  adminDailyCharts.value = null
  adminDailyRange.value = null
  dailyError.value = ''
  void loadDashboardData()
  void loadDailyStats()
})

watch(() => dailyTimeRange.value.timezone, () => {
  if (isAdmin.value) void loadDashboardData()
})

function formatRelativeDate(dateString: string, fallbackOptions: Intl.DateTimeFormatOptions): string {
  const date = parseDateLike(dateString)
  const today = new Date()
  const yesterday = new Date(today)
  yesterday.setDate(yesterday.getDate() - 1)
  if (date.toDateString() === today.toDateString()) return formatRelativeTime(0, 'day')
  if (date.toDateString() === yesterday.toDateString()) return formatRelativeTime(-1, 'day')
  return date.toLocaleDateString(getI18nLocale(), fallbackOptions)
}

const formatDateForChart = (dateString: string) => formatRelativeDate(dateString, { month: 'numeric', day: 'numeric' })
const formatDailyCost = (cost: number | null) => (cost === null ? '—' : `$${cost.toFixed(4)}`)

function formatDailyDate(value: string): string {
  if (isAdmin.value && adminDailyRange.value) {
    const timezone = adminDailyRange.value.timezone
    const date = zonedInput(value, timezone).slice(0, 10)
    const today = zonedInput(new Date(), timezone).slice(0, 10)
    const yesterday = new Date(Date.parse(`${today}T00:00:00Z`) - 86_400_000).toISOString().slice(0, 10)
    if (date === today) return formatRelativeTime(0, 'day')
    if (date === yesterday) return formatRelativeTime(-1, 'day')
    return parseDateLike(date).toLocaleDateString(getI18nLocale(), { month: '2-digit', day: '2-digit', weekday: 'short' })
  }
  return formatRelativeDate(value, { month: '2-digit', day: '2-digit', weekday: 'short' })
}

function formatResponseTime(seconds: number | null): string {
  if (seconds === null) return '—'
  if (seconds === 0) return '-'
  return seconds < 1 ? `${(seconds * 1000).toFixed(0)}ms` : `${seconds.toFixed(2)}s`
}

function adminStatCards(snapshot: OverviewDashboardSummary): DashboardStatCard[] {
  const { today, total, users } = snapshot
  const cost = (value: typeof today.billable_amount) => {
    const amount = amountValue(value)
    return amount === null ? '—' : formatCurrency(amount)
  }
  const costHint = (value: typeof today.billable_amount) => {
    if (value.status === 'known_subtotal' || value.status === 'estimated_subtotal') {
      return t('部分请求价格未知，当前为已知金额小计。', 'Some request prices are unknown; this is the subtotal of known amounts.')
    }
    if (value.status === 'estimated') return t('估算金额', 'Estimated amount')
    return amountValue(value) === null ? t('金额未知', 'Amount unknown') : undefined
  }
  return [
    { name: t('今日请求', "Today's requests"), value: metricCount(today.request_count), subValue: `${t('总请求', 'Total requests')} ${metricCount(total.request_count)}`, icon: markRaw(Activity) },
    { name: t('今日 Token', "Today's tokens"), value: `${compactTokens(today.input_tokens)} / ${compactTokens(today.output_tokens)}`, subValue: `${t('总 Token', 'Total tokens')} ${compactTokens(total.total_tokens)}`, icon: markRaw(Hash) },
    { name: t('今日缓存', "Today's cache"), value: cacheHitRate(today), valueHint: t('缓存读取 Token / 输入上下文 Token', 'Cache read tokens / input context tokens'), subValue: `${t('总缓存', 'Total cache')} ${cacheHitRate(total)}`, totalHint: `${statisticsScope.value} · ${t('累计缓存读取 Token / 累计输入上下文 Token', 'Total cache read tokens / total input context tokens')}`, icon: markRaw(Database) },
    { name: t('今日消费', "Today's spending"), value: cost(today.billable_amount), valueHint: costHint(today.billable_amount), subValue: `${t('总消费', 'Total spending')} ${cost(total.billable_amount)}`, totalHint: [statisticsScope.value, costHint(total.billable_amount)].filter(Boolean).join(' · '), icon: markRaw(DollarSign) },
    { name: t('今日活跃用户', 'Active users today'), value: metricCount(today.active_users), subValue: `${t('总用户', 'Total users')} ${metricCount(users.total)}`, userChange: { added: users.created_today, removed: users.deleted_today }, icon: markRaw(Users) },
  ]
}

async function loadAdminDashboard() {
  const timezone = selectedDashboardTimezone()
  if (dashboardController && dashboardTimezone === timezone) return
  dashboardController?.abort()
  if (dashboardTimezone !== timezone) dashboardSnapshot.value = null
  dashboardTimezone = timezone
  const requestId = ++dashboardRequestId
  const controller = new AbortController()
  dashboardController = controller
  loading.value = true
  dashboardError.value = ''
  try {
    let snapshot: OverviewDashboardSummary
    if (import.meta.env.DEV && isDemo.value) {
      const demo = await import('@/features/overview/dashboard/demo')
      snapshot = demo.createDashboardDemo(timezone)
      if (requestId !== dashboardRequestId || controller.signal.aborted) return
      demoTimeline.value = demo.createDashboardTimelineDemo()
    } else {
      snapshot = await overviewApi.dashboardSummary(timezone, controller.signal)
    }
    if (requestId !== dashboardRequestId || controller.signal.aborted) return
    dashboardSnapshot.value = snapshot
  } catch {
    if (requestId !== dashboardRequestId || controller.signal.aborted) return
    dashboardError.value = t('仪表盘统计加载失败，请重试。', 'Dashboard statistics could not be loaded. Please retry.')
  } finally {
    if (requestId === dashboardRequestId) {
      loading.value = false
      dashboardController = null
    }
  }
}

function applyDashboardDetails(statsData: DashboardStatsResponse) {
  if (statsData.cache_stats) cacheStats.value = statsData.cache_stats
  if (statsData.monthly_cost !== undefined) userMonthlyCost.value = statsData.monthly_cost
}

function selectedDashboardTimezone(): string {
  return dailyTimeRange.value.timezone || Intl.DateTimeFormat().resolvedOptions().timeZone || 'UTC'
}
</script>
