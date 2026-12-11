<template>
  <TableCard
    :title="t('nav.usageRecords')"
    class="relative"
  >
    <template #actions>
      <TimeRangePicker
        v-model="timeRangeModel"
        :show-granularity="false"
        class="hidden shrink-0 md:flex"
      />
      <div class="hidden md:block h-4 w-px bg-border" />

      <div class="order-1 flex w-full items-center gap-2 md:order-none md:w-auto">
        <div class="relative min-w-0 flex-1 md:w-48 md:flex-none">
          <Search class="absolute left-2.5 top-1/2 -translate-y-1/2 h-3.5 w-3.5 text-muted-foreground z-10 pointer-events-none" />
          <Input
            id="usage-records-search"
            v-model="localSearch"
            :placeholder="isAdmin ? t('ui.searchUsersKeys') : t('ui.searchKeysModels')"
            class="h-8 w-full text-xs border-border/60 pl-8"
          />
        </div>
      </div>

      <div class="order-3 grid w-full grid-cols-2 gap-2 md:hidden">
        <TimeRangePicker
          v-model="timeRangeModel"
          :show-granularity="false"
          class="min-w-0"
          preset-trigger-class="!w-full"
        />
        <ServerUserSelector
          v-if="isAdmin"
          class="min-w-0"
          :model-value="filters.user_id"
          :initial-users="availableUsers"
          dropdown
          @update:model-value="emit('filter', 'user_id', $event)"
        />
        <Select
          v-for="key in mobileFilterKeys"
          :key="key"
          :model-value="filters[key]"
          @update:model-value="emit('filter', key, $event)"
        >
          <SelectTrigger class="h-8 w-full min-w-0 text-xs border-border/60">
            <SelectValue :placeholder="filterMenus[key].placeholder" />
          </SelectTrigger>
          <SelectContent>
            <SelectItem
              v-for="option in filterMenus[key].options"
              :key="option.value"
              :value="option.value"
            >
              {{ option.label }}
            </SelectItem>
          </SelectContent>
        </Select>
      </div>

      <div class="hidden md:block h-4 w-px bg-border" />
      <MultiSelect
        v-model="visibleColumnIds"
        class="hidden md:block"
        :options="roleColumns.map(column => ({ value: column.id, label: column.label() }))"
        :placeholder="t('ui.visibleColumns')"
        trigger-class="w-40 h-8 text-xs border-border/60"
        dropdown-min-width="14rem"
        :searchable="false"
      />
      <div class="hidden md:block h-4 w-px bg-border" />

      <!-- Absolutely placed in the card header on mobile, inline after the column picker on desktop. -->
      <Button
        variant="ghost"
        size="icon"
        data-usage-hide-unknown-toggle
        class="absolute right-12 top-2.5 h-8 w-8 shrink-0 md:static"
        :class="{ 'text-primary': hideUnknownRecords }"
        :title="hideUnknownRecords ? t('ui.showUnknownRequests') : t('ui.hideUnknownRequests')"
        :aria-label="t('ui.hideRequestsWithUnknownModelsOrProviders')"
        :aria-pressed="hideUnknownRecords"
        @click="emit('update:hideUnknownRecords', !hideUnknownRecords)"
      >
        <EyeOff class="w-3.5 h-3.5" />
      </Button>
      <Button
        variant="ghost"
        size="icon"
        class="absolute right-4 top-2.5 h-8 w-8 shrink-0 md:static"
        :class="{ 'text-primary': autoRefresh }"
        :title="autoRefresh ? t('ui.disableAutomaticRefresh') : t('ui.enableAutomaticRefresh')"
        @click="emit('update:autoRefresh', !autoRefresh)"
      >
        <RefreshCcw
          class="w-3.5 h-3.5"
          :class="{ 'animate-spin': autoRefresh }"
        />
      </Button>
    </template>

    <!-- Mobile cards -->
    <div class="md:hidden">
      <div
        v-if="records.length === 0"
        class="text-center py-12 text-muted-foreground"
      >
        {{ t('ui.noRequestRecords') }}
      </div>
      <div
        v-for="record in records"
        :key="record.id"
        class="border-b border-border/40 px-3 py-2.5"
        :class="{ 'cursor-pointer active:bg-muted/30 transition-colors': isAdmin }"
        @click="isAdmin && emit('showDetail', record.id)"
      >
        <div class="flex items-start justify-between gap-2">
          <div class="flex min-w-0 flex-1 flex-wrap items-center gap-1.5">
            <UsageModelDisplay
              :record="record"
              model-class="text-[15px] font-semibold leading-5"
              stack-full-width
            />
            <ShieldCheck
              v-if="record.chat_pii_redaction"
              v-bind="piiMarker"
              class="h-3.5 w-3.5 text-emerald-600 dark:text-emerald-400 flex-shrink-0"
            />
            <UsageRecordStatusBadge
              :record="record"
              compact
            />
          </div>
          <UsageCostDisplay
            :record="record"
            :show-actual-cost="showActualCost"
            compact
            class="shrink-0"
          />
        </div>

        <div class="mt-1.5 flex min-w-0 items-center gap-1.5 text-[10px] leading-3.5 text-muted-foreground">
          <span class="shrink-0 tabular-nums text-foreground whitespace-nowrap">{{ formatRecordTimestamp(record.created_at).time }}</span>
          <span class="shrink-0 tabular-nums whitespace-nowrap">{{ formatRecordTimestamp(record.created_at).shortDate }}</span>
          <template v-if="record.api_format">
            <span class="text-muted-foreground/40">·</span>
            <span class="min-w-0 truncate">{{ formatApiFormat(record.api_format) }}</span>
          </template>
        </div>

        <template v-if="isAdmin">
          <div
            class="mt-1 min-w-0 truncate text-[10px] leading-3.5 text-muted-foreground"
            :title="`${getRecordUserName(record)} / ${record.api_key?.name || '-'}`"
          >
            {{ getRecordUserName(record) }} / {{ record.api_key?.name || '-' }}
          </div>
          <UsageProviderDisplay
            :record="record"
            class="mt-1 text-[10px] leading-3.5"
          />
        </template>

        <div class="mt-1.5 flex min-w-0 flex-wrap items-center gap-x-1.5 gap-y-1 text-[10px] leading-3.5 text-muted-foreground">
          <span
            class="min-w-0 truncate whitespace-nowrap tabular-nums text-foreground"
            :title="getRecordPerformanceTitle(record)"
          >
            <span class="text-muted-foreground">{{ t('ui.durationSpeed') }}</span>
            <template v-if="isUsageRecordActive(record)">
              <span class="ml-1">{{ formatRecordDurationSeconds(record.first_byte_time_ms) }}</span>
              <span class="text-muted-foreground"> / </span>
              <ElapsedTimeText
                class="text-primary"
                v-bind="elapsedProps(record)"
              />
              <span class="text-muted-foreground"> / </span>
              <span>{{ formatOutputRate(getDisplayOutputRate(record)) }}</span>
            </template>
            <span
              v-else
              class="ml-1"
            >{{ formatRecordLatencyPair(record) ?? '-' }} / {{ formatOutputRate(getDisplayOutputRate(record)) }}</span>
          </span>
          <span class="text-muted-foreground/40">·</span>
          <span
            class="min-w-0 truncate whitespace-nowrap tabular-nums text-foreground"
            :title="hasCacheTokens(record) ? cacheTokensTitle(record) : undefined"
          >
            <span class="text-muted-foreground">Tokens</span>
            <span
              v-if="record.usage_available === false"
              v-bind="unavailableTokens"
              class="ml-1 text-muted-foreground"
            >{{ t('ui.unavailable460b357') }}</span>
            <template v-else>
              <span class="ml-1">{{ formatTokens(getEffectiveInputTokens(record)) }} / {{ formatTokens(record.output_tokens || 0) }}</span>
              <template v-if="hasCacheTokens(record)">
                <span class="text-muted-foreground"> | </span>
                <span>{{ optionalTokens(getCacheReadTokens(record)) }} / {{ optionalTokens(getCacheCreationTokens(record)) }}</span>
              </template>
              <template v-if="hasAudioTokens(record)">
                <span class="text-muted-foreground"> {{ t('ui.audio') }} </span>
                <span>{{ optionalTokens(record.input_audio_tokens) }} / {{ optionalTokens(record.output_audio_tokens) }}</span>
              </template>
            </template>
          </span>
        </div>
      </div>
    </div>

    <!-- Desktop table -->
    <Table
      class="hidden md:table table-fixed w-full"
      :class="desktopTableMinWidthClass"
    >
      <colgroup>
        <col
          v-for="column in visibleColumns"
          :key="column.id"
          :class="isAdmin ? column.width[0] : column.width[1]"
        >
      </colgroup>
      <TableHeader>
        <TableRow class="border-b border-border/60 hover:bg-transparent">
          <template
            v-for="column in visibleColumns"
            :key="column.id"
          >
            <SortableTableHead
              v-if="column.filter"
              :class="`h-12 font-semibold ${alignClass(column)}`"
              :column-key="column.id"
              :sortable="false"
              :align="column.align === 'center' ? 'center' : 'left'"
              :filter-active="filters[column.filter] !== ALL"
              :filter-title="filterMenus[column.filter].title"
              :filter-content-class="`${filterMenus[column.filter].width} ${FILTER_MENU_CLASS}`"
            >
              {{ column.header() }}
              <template #filter="{ close }">
                <ServerUserSelector
                  v-if="column.filter === 'user_id'"
                  :model-value="filters.user_id"
                  :initial-users="availableUsers"
                  @update:model-value="emit('filter', 'user_id', $event); close()"
                />
                <TableFilterMenu
                  v-else
                  :model-value="filters[column.filter]"
                  :options="filterMenus[column.filter].options"
                  @update:model-value="emit('filter', column.filter, $event)"
                  @select="close"
                />
              </template>
            </SortableTableHead>
            <TableHead
              v-else
              :class="`h-12 font-semibold ${alignClass(column)}`"
            >
              <div
                v-if="column.id === 'performance'"
                class="flex flex-col items-end text-[11px] leading-3"
              >
                <span class="whitespace-nowrap">{{ t('ui.endToEnd') }}</span>
                <span class="whitespace-nowrap">{{ t('ui.firstTokenTotalTime') }}</span>
                <span class="text-muted-foreground font-normal">{{ t('ui.outputSpeed') }}</span>
              </div>
              <template v-else>
                {{ column.header() }}
              </template>
            </TableHead>
          </template>
        </TableRow>
      </TableHeader>
      <TableBody>
        <TableRow v-if="records.length === 0">
          <TableCell
            :colspan="visibleColumns.length"
            class="text-center py-12 text-muted-foreground"
          >
            {{ t('ui.noRequestRecords') }}
          </TableCell>
        </TableRow>
        <TableRow
          v-for="record in records"
          :key="record.id"
          class="border-b border-border/40 hover:bg-muted/30 transition-colors h-[72px]"
          :class="{ 'cursor-pointer': isAdmin }"
          @mousedown="handleRowMouseDown($event, record.id)"
          @click="handleRowClick($event, record.id)"
        >
          <TableCell
            v-for="column in visibleColumns"
            :key="column.id"
            :class="`py-4 ${column.cellClass ?? ''} ${alignClass(column)}`"
            :title="column.title?.(record)"
          >
            <div
              v-if="column.id === 'time'"
              class="flex flex-col gap-0.5 leading-tight"
            >
              <span class="text-xs text-foreground tabular-nums whitespace-nowrap">{{ formatRecordTimestamp(record.created_at).time }}</span>
              <span class="text-[11px] text-muted-foreground tabular-nums whitespace-nowrap">{{ formatRecordTimestamp(record.created_at).date }}</span>
            </div>
            <div
              v-else-if="column.id === 'user' || column.id === 'key'"
              class="flex flex-col text-xs gap-0.5"
            >
              <span class="truncate">{{ column.title?.(record) }}</span>
              <span
                v-if="column.id === 'user' ? record.api_key?.name : record.api_key?.display"
                class="text-muted-foreground truncate"
                :title="column.id === 'user' ? record.api_key?.name ?? undefined : undefined"
              >{{ column.id === 'user' ? record.api_key?.name : record.api_key?.display }}</span>
            </div>
            <div
              v-else-if="column.id === 'model'"
              class="flex min-w-0 items-start gap-1"
            >
              <UsageModelDisplay
                :record="record"
                class="text-xs"
              />
              <ShieldCheck
                v-if="record.chat_pii_redaction"
                v-bind="piiMarker"
                class="mt-0.5 h-3.5 w-3.5 shrink-0 text-emerald-600 dark:text-emerald-400"
              />
            </div>
            <UsageProviderDisplay
              v-else-if="column.id === 'provider'"
              :record="record"
              class="text-xs"
            />
            <template v-else-if="column.id === 'api_format'">
              <div
                v-if="shouldShowFormatConversion(record)"
                class="flex flex-col text-xs gap-0.5"
              >
                <div class="flex items-center gap-1 whitespace-nowrap">
                  <span>{{ formatApiFormat(record.api_format!) }}</span>
                  <ArrowRight class="w-3 h-3 text-muted-foreground flex-shrink-0" />
                </div>
                <span class="text-muted-foreground whitespace-nowrap">{{ formatApiFormat(record.endpoint_api_format!) }}</span>
              </div>
              <span
                v-else
                class="text-xs whitespace-nowrap"
                :class="{ 'text-muted-foreground': !record.api_format }"
              >{{ record.api_format ? formatApiFormat(record.api_format) : '-' }}</span>
            </template>
            <UsageRecordStatusBadge
              v-else-if="column.id === 'status'"
              :record="record"
            />
            <template v-else-if="column.id === 'tokens'">
              <div
                v-if="record.usage_available === false"
                v-bind="unavailableTokens"
                class="text-right text-xs text-muted-foreground"
              >
                {{ t('ui.unavailable460b357') }}
              </div>
              <template v-else>
                <div
                  v-for="(pair, index) in tokenPairs(record)"
                  :key="index"
                  class="grid w-full min-w-0 grid-cols-[minmax(0,1fr)_auto_minmax(0,1fr)] gap-x-1 text-xs leading-tight tabular-nums"
                  :class="{ 'mt-0.5 text-muted-foreground': index > 0 }"
                >
                  <span
                    class="justify-self-end whitespace-nowrap text-right"
                    :class="pair.leftClass"
                  >{{ pair.left }}</span>
                  <span class="justify-self-center text-muted-foreground">/</span>
                  <span
                    class="justify-self-start whitespace-nowrap text-left"
                    :class="pair.rightClass"
                  >{{ pair.right }}</span>
                </div>
                <div
                  v-if="hasAudioTokens(record)"
                  class="mt-0.5 text-right text-[10px] leading-tight tabular-nums text-muted-foreground"
                >
                  {{ t('ui.audio296c632') }} {{ optionalTokens(record.input_audio_tokens) }} / {{ optionalTokens(record.output_audio_tokens) }}
                </div>
              </template>
            </template>
            <UsageCostDisplay
              v-else-if="column.id === 'cost'"
              :record="record"
              :show-actual-cost="showActualCost"
            />
            <template v-else-if="column.id === 'performance'">
              <span
                v-if="isUsageRecordActive(record)"
                class="text-xs tabular-nums whitespace-nowrap"
              >
                <span>{{ formatRecordDurationSeconds(record.first_byte_time_ms) }}</span>
                <span class="text-muted-foreground"> / </span>
                <ElapsedTimeText
                  class="text-primary"
                  v-bind="elapsedProps(record)"
                />
              </span>
              <div
                v-else-if="formatRecordLatencyPair(record)"
                class="flex flex-col items-end text-xs gap-0.5"
                :title="getRecordPerformanceTitle(record)"
              >
                <span class="tabular-nums whitespace-nowrap">{{ formatRecordLatencyPair(record) }}</span>
                <span class="text-muted-foreground tabular-nums whitespace-nowrap">{{ formatOutputRate(getDisplayOutputRate(record)) }}</span>
              </div>
              <span
                v-else
                class="text-muted-foreground"
              >-</span>
            </template>
            <Badge
              v-else-if="column.id === 'client_family'"
              variant="outline"
              class="w-fit max-w-full border-border/60 text-muted-foreground"
            >
              <span class="truncate">{{ formatClientFamily(record.client_family) }}</span>
            </Badge>
            <template v-else>
              {{ column.id === 'user_agent' ? formatUserAgent(record.user_agent) : record.client_ip || '-' }}
            </template>
          </TableCell>
        </TableRow>
      </TableBody>
    </Table>

    <template #pagination>
      <Pagination
        v-if="totalRecords > 0"
        :current="currentPage"
        :total="totalRecords"
        :page-size="pageSize"
        :page-size-options="[10, 20, 50, 100]"
        cache-key="usage-records-page-size"
        @update:current="emit('update:currentPage', $event)"
        @update:page-size="emit('update:pageSize', $event)"
      />
    </template>
  </TableCard>
</template>

<script setup lang="ts">
import { computed, ref, toRef } from 'vue'
import { syncRef, useLocalStorage, useVModel, watchDebounced } from '@vueuse/core'
import { ArrowRight, EyeOff, RefreshCcw, Search, ShieldCheck } from 'lucide-vue-next'
import { useI18n, type MessageKey } from '@/i18n'
import {
  TableCard, Badge, Button, Input, Select, SelectTrigger, SelectValue, SelectContent, SelectItem,
  Table, TableHeader, TableBody, TableRow, TableHead, TableCell, Pagination, SortableTableHead, TableFilterMenu,
} from '@/components/ui'
import { MultiSelect, TimeRangePicker } from '@/components/common'
import { formatTokens } from '@/utils/format'
import { useRowClick } from '@/composables/useRowClick'
import { API_FORMAT_ORDER, formatApiFormat } from '@/api/endpoints/types/api-format'
import { formatOutputRate, getDisplayOutputRate } from '../performance'
import { getCacheCreationTokens, getCacheReadTokens, getEffectiveInputTokens } from '../token-normalization'
import { formatClientFamily } from '../utils/clientFamily'
import { isUsageRecordActive, resolveDisplayRequestStatus } from '../utils/status'
import { ALL, type UsageRecordFilters } from '../utils/recordFilterPolicy'
import {
  formatRecordDurationSeconds,
  formatRecordLatencyPair,
  formatRecordTimestamp,
  formatUserAgent,
  getApiFormatTooltip,
  getModelTooltip,
  getRecordPerformanceTitle,
  getRecordUserName,
  shouldShowFormatConversion,
} from '../utils/usageRecordDisplay'
import type { DateRangeParams, UsageRecord } from '../types'
import ElapsedTimeText from './ElapsedTimeText.vue'
import ServerUserSelector, { type UserOption } from './ServerUserSelector.vue'
import UsageModelDisplay from './UsageModelDisplay.vue'
import UsageCostDisplay from './UsageCostDisplay.vue'
import UsageProviderDisplay from './UsageProviderDisplay.vue'
import UsageRecordStatusBadge from './UsageRecordStatusBadge.vue'

type ColumnId =
  | 'time' | 'user' | 'key' | 'model' | 'provider' | 'api_format' | 'status'
  | 'tokens' | 'cost' | 'performance' | 'client_family' | 'client_ip' | 'user_agent'
type FilterKey = Exclude<keyof UsageRecordFilters, 'search'>

interface Column {
  id: ColumnId
  /** Name in the column picker. */
  label: () => string
  /** Desktop header text. */
  header: () => string
  /** [admin, user] widths. */
  width: [string, string]
  role?: 'admin' | 'user'
  filter?: FilterKey
  align?: 'center' | 'right'
  cellClass?: string
  title?: (record: UsageRecord) => string
}

const props = defineProps<{
  records: UsageRecord[]
  isAdmin: boolean
  showActualCost: boolean
  timeRange: DateRangeParams
  filters: UsageRecordFilters
  availableUsers: UserOption[]
  availableModels: string[]
  availableProviders: string[]
  availableClientFamilies: string[]
  currentPage: number
  pageSize: number
  totalRecords: number
  autoRefresh: boolean
  hideUnknownRecords: boolean
}>()

const emit = defineEmits<{
  'update:timeRange': [value: DateRangeParams]
  filter: [key: keyof UsageRecordFilters, value: string]
  'update:currentPage': [value: number]
  'update:pageSize': [value: number]
  'update:autoRefresh': [value: boolean]
  'update:hideUnknownRecords': [value: boolean]
  showDetail: [id: string]
  prefetchDetail: [id: string]
}>()

const { t } = useI18n()

const FILTER_MENU_CLASS = 'p-1 rounded-2xl border-border bg-card text-foreground shadow-2xl backdrop-blur-xl'

const label = (key: MessageKey, headerKey = key) => ({ label: () => t(key), header: () => t(headerKey) })
const literal = (text: string) => ({ label: () => text, header: () => text })
const COLUMNS: Column[] = [
  { id: 'time', ...label('ui.time'), width: ['w-[8%]', 'w-[9%]'], cellClass: 'align-top' },
  { id: 'user', ...label('auth.role.user'), width: ['w-[12%]', 'w-[12%]'], role: 'admin', filter: 'user_id', cellClass: 'truncate', title: getRecordUserName },
  { id: 'key', ...label('ui.key'), width: ['w-[17%]', 'w-[17%]'], role: 'user', title: record => record.api_key?.name || '-' },
  { id: 'model', ...label('ui.model'), width: ['w-[14%]', 'w-[22%]'], filter: 'model', cellClass: 'font-medium', title: getModelTooltip },
  { id: 'provider', ...label('nav.providers'), width: ['w-[16%]', 'w-[16%]'], role: 'admin', filter: 'provider' },
  { id: 'api_format', ...label('ui.apiFormat55eba68'), width: ['w-[15%]', 'w-[14%]'], filter: 'api_format', title: getApiFormatTooltip },
  { id: 'status', ...label('ui.typeStatus', 'ui.typeba40014'), width: ['w-[10%]', 'w-[10%]'], filter: 'status', align: 'center' },
  { id: 'tokens', ...literal('Tokens'), width: ['w-[10%]', 'w-[11%]'], align: 'center' },
  { id: 'cost', ...label('ui.cost7fe8603'), width: ['w-[6%]', 'w-[7%]'], align: 'right' },
  { id: 'performance', ...label('ui.durationSpeedf3ebf76'), width: ['w-[9%]', 'w-[10%]'], align: 'right' },
  { id: 'client_family', ...label('ui.clientType', 'ui.client'), width: ['w-[12%]', 'w-[12%]'], filter: 'client_family', cellClass: 'text-xs', title: record => formatClientFamily(record.client_family) },
  { id: 'client_ip', ...label('ui.ipAddress'), width: ['w-[10%]', 'w-[10%]'], cellClass: 'text-xs truncate', title: record => record.client_ip || '-' },
  { id: 'user_agent', ...literal('User-Agent'), width: ['w-[13%]', 'w-[13%]'], cellClass: 'text-xs truncate', title: record => record.user_agent || '-' },
]
const alignClass = (column: Column) => (column.align ? `text-${column.align}` : '')
const DEFAULT_COLUMNS: Record<'admin' | 'user', ColumnId[]> = {
  admin: ['time', 'user', 'model', 'provider', 'api_format', 'status', 'tokens', 'cost', 'performance'],
  user: ['time', 'key', 'model', 'api_format', 'status', 'tokens', 'cost', 'performance'],
}
const storedColumns = {
  admin: useLocalStorage<ColumnId[]>('usage-records-visible-columns-admin', DEFAULT_COLUMNS.admin),
  user: useLocalStorage<ColumnId[]>('usage-records-visible-columns-user', DEFAULT_COLUMNS.user),
}

const role = computed(() => (props.isAdmin ? 'admin' : 'user'))
const roleColumns = computed(() => COLUMNS.filter(column => !column.role || column.role === role.value))
const visibleColumnIds = computed<ColumnId[]>({
  get: () => {
    const stored = storedColumns[role.value].value
    const ids = roleColumns.value.filter(column => stored.includes(column.id)).map(column => column.id)
    return ids.length ? ids : DEFAULT_COLUMNS[role.value]
  },
  set: (ids) => {
    storedColumns[role.value].value = ids.length ? ids : DEFAULT_COLUMNS[role.value]
  },
})
const visibleColumns = computed(() => roleColumns.value.filter(column => visibleColumnIds.value.includes(column.id)))
const desktopTableMinWidthClass = computed(() => {
  const metadataColumns = visibleColumnIds.value.filter(id => ['client_family', 'client_ip', 'user_agent'].includes(id)).length
  if (metadataColumns >= 3) return 'min-w-[1520px]'
  if (metadataColumns > 0) return 'min-w-[1320px]'
  return props.isAdmin ? 'min-w-[1120px]' : 'min-w-[960px]'
})

const choices = (entries: Array<[string, string]>) => entries.map(([value, label]) => ({ value, label }))
const menu = (title: MessageKey, width: string, placeholder: string, allLabel: string, options: Array<[string, string]>) => ({
  title: t(title), width, placeholder, options: choices([[ALL, allLabel], ...options]),
})
const filterMenus = computed(() => ({
  user_id: menu('ui.filterUser', 'w-64', '', '', []),
  model: menu('ui.filterModels', 'w-64', t('ui.model'), t('ui.allModels'), props.availableModels.map(model => [model, model.replace('claude-', '')])),
  provider: menu('ui.filterProvider', 'w-48', t('nav.providers'), t('ui.allProviders'), props.availableProviders.map(provider => [provider, provider])),
  // The shared enum keeps the record filter in step with the system format list.
  api_format: menu('ui.filterApiFormat', 'w-72', t('ui.format'), t('ui.allFormats'), API_FORMAT_ORDER.map(format => [format, formatApiFormat(format)])),
  status: menu('ui.filterType', 'w-44', t('ui.status6320b4a'), t('ui.allTypes'), [
    ['stream', t('ui.httpStreaming')], ['standard', t('ui.httpStandard')], ['websocket', 'WebSocket (WS)'],
    ['active', t('ui.activee85e590')], ['failed', t('ui.failed28384d7')], ['cancelled', t('ui.canceled')],
    ['has_retry', t('ui.retried')], ['has_fallback', t('ui.failedOver')],
    // Unlike a failover, the candidate was excluded during scheduling and never sent.
    ['has_skipped_candidate', '有候选被调度跳过'],
  ]),
  client_family: menu('ui.filterClients', 'w-44', '', t('ui.allClients'), props.availableClientFamilies.map(family => [family, formatClientFamily(family)])),
}))
const mobileFilterKeys = computed<FilterKey[]>(() => (props.isAdmin
  ? ['model', 'provider', 'api_format', 'status']
  : ['model', 'api_format', 'status']))

const piiMarker = computed(() => ({
  'data-usage-attempt-marker': 'pii-redaction',
  title: t('ui.thisRequestTriggeredSensitiveInformationProtectionTheContentSentUpstream'),
  'aria-label': t('ui.sensitiveInformationProtectionTriggered'),
}))
const unavailableTokens = computed(() => ({
  'data-usage-unavailable': 'tokens',
  title: t('ui.theUpstreamDidNotProvideVerifiableTokenOrCostUsage'),
}))

const elapsedProps = (record: UsageRecord) => ({
  createdAt: record.created_at,
  responseTimeUpdatedAt: record.response_time_updated_at,
  status: resolveDisplayRequestStatus(record),
  responseTimeMs: record.response_time_ms,
})
const isPositive = (value: number | null | undefined): value is number => typeof value === 'number' && Number.isFinite(value) && value > 0
const optionalTokens = (value: number | null | undefined) => (isPositive(value) ? formatTokens(value) : '-')
const hasCacheTokens = (record: UsageRecord) => isPositive(getCacheReadTokens(record)) || isPositive(getCacheCreationTokens(record))
const hasAudioTokens = (record: UsageRecord) => isPositive(record.input_audio_tokens) || isPositive(record.output_audio_tokens)
const cacheTokensTitle = (record: UsageRecord) => `缓存读取: ${optionalTokens(getCacheReadTokens(record))}\n缓存写入: ${optionalTokens(getCacheCreationTokens(record))}`
/** Input / output on the first line, cache read / write muted on the second. */
const tokenPairs = (record: UsageRecord) => {
  const [read, write] = [getCacheReadTokens(record), getCacheCreationTokens(record)]
  return [
    { left: formatTokens(getEffectiveInputTokens(record)), right: formatTokens(record.output_tokens || 0) },
    {
      left: optionalTokens(read),
      right: optionalTokens(write),
      leftClass: { 'text-foreground/70': isPositive(read) },
      rightClass: { 'text-foreground/70': isPositive(write) },
    },
  ]
}

const timeRangeModel = useVModel(props, 'timeRange', emit)

// Search input is debounced; an external change (e.g. clearing filters) replaces the draft.
const localSearch = ref(props.filters.search)
syncRef(toRef(() => props.filters.search), localSearch, { direction: 'ltr' })
watchDebounced(localSearch, (value) => {
  if (value !== props.filters.search) emit('filter', 'search', value)
}, { debounce: 300 })

const { handleMouseDown, shouldTriggerRowClick } = useRowClick()

function handleRowMouseDown(event: MouseEvent, id: string) {
  handleMouseDown(event)
  if (props.isAdmin && event.button === 0) emit('prefetchDetail', id)
}

function handleRowClick(event: MouseEvent, id: string) {
  if (props.isAdmin && shouldTriggerRowClick(event)) emit('showDetail', id)
}
</script>
