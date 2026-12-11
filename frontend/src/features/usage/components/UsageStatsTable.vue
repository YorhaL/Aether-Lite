<template>
  <Card class="overflow-hidden flex flex-col">
    <div class="px-3 py-2 border-b flex-shrink-0">
      <h3 class="text-sm font-medium">
        {{ t(config.title) }}
      </h3>
    </div>
    <div class="overflow-auto max-h-[320px]">
      <Table class="text-sm">
        <TableHeader>
          <TableRow>
            <TableHead
              v-for="(header, index) in headers"
              :key="index"
              :class="`h-8 px-2 ${index > 0 ? 'text-right' : ''}`"
            >
              <div
                v-if="header.sub"
                class="flex flex-col text-xs gap-0.5 whitespace-nowrap"
              >
                <span>{{ header.label }}</span>
                <span class="text-muted-foreground font-normal">{{ header.sub }}</span>
              </div>
              <template v-else>
                {{ header.label }}
              </template>
            </TableHead>
          </TableRow>
        </TableHeader>
        <TableBody>
          <TableRow v-if="rows.length === 0">
            <TableCell
              :colspan="headers.length"
              class="text-center py-6 text-muted-foreground px-2"
            >
              {{ t(config.empty) }}
            </TableCell>
          </TableRow>
          <TableRow
            v-for="row in rows"
            :key="row.key"
          >
            <TableCell
              v-for="(cell, index) in row.cells"
              :key="index"
              :class="`py-2 px-2 ${index > 0 ? 'text-right' : 'font-medium'} ${cell.muted ? 'text-muted-foreground' : ''}`"
            >
              <div
                v-if="cell.sub !== undefined"
                class="flex flex-col items-end text-xs gap-0.5 whitespace-nowrap"
              >
                <span :class="cell.class">{{ cell.text }}</span>
                <span
                  v-if="cell.sub !== null"
                  class="text-muted-foreground"
                  :class="cell.subClass"
                >{{ cell.sub }}</span>
              </div>
              <span
                v-else
                :class="cell.class"
              >{{ cell.text }}</span>
            </TableCell>
          </TableRow>
        </TableBody>
      </Table>
    </div>
  </Card>
</template>

<script setup lang="ts">
import { computed } from 'vue'
import { useI18n, type MessageKey } from '@/i18n'
import { Card, Table, TableHeader, TableBody, TableRow, TableHead, TableCell } from '@/components/ui'
import { formatTokens, formatCurrency, formatHitRate } from '@/utils/format'
import { formatApiFormat } from '@/api/endpoints/types/api-format'
import type { UsageByApiFormat, UsageByModel, UsageByProvider } from '@/api/usage'
import type { ApiFormatSummary, ModelSummary } from '@/api/me'

/** Any backend aggregation row: admin and user endpoints name counts and costs differently. */
export type UsageStatsItem = Partial<UsageByModel & UsageByProvider & UsageByApiFormat & ModelSummary & ApiFormatSummary>

type StatsKind = 'model' | 'provider' | 'api_format'
type ExtraColumn = 'efficiency' | 'successRate' | 'avgResponseTime'
/** `sub` renders a second muted line (null keeps the layout without one). */
interface Cell { text: string | number, sub?: string | null, class?: string, subClass?: string, muted?: boolean }

const props = defineProps<{
  kind: StatsKind
  items: UsageStatsItem[]
  isAdmin: boolean
}>()

const { t } = useI18n()

const KINDS: Record<StatsKind, { title: MessageKey, name: MessageKey, empty: MessageKey, extra: ExtraColumn[] }> = {
  model: { title: 'ui.byModelAnalysis', name: 'ui.model', empty: 'ui.noModelStatistics', extra: ['efficiency'] },
  provider: { title: 'ui.byProviderAnalysis', name: 'nav.providers', empty: 'ui.noProviderStatistics', extra: ['successRate', 'avgResponseTime'] },
  api_format: { title: 'ui.byApiFormatAnalysis', name: 'ui.apiFormat55eba68', empty: 'ui.noApiFormatStatistics', extra: ['avgResponseTime'] },
}
const EXTRA_HEADERS: Record<ExtraColumn, MessageKey> = {
  efficiency: 'ui.efficiency',
  successRate: 'ui.successRate',
  avgResponseTime: 'ui.averageResponse',
}

const config = computed(() => KINDS[props.kind])
const headers = computed(() => [
  { label: t(config.value.name) },
  { label: t('stats.metric.requests') },
  { label: t('ui.inputOutput'), sub: t('ui.cache') },
  { label: t('ui.cost7fe8603') },
  { label: t('ui.cacheHitRate') },
  ...config.value.extra.map(column => ({ label: t(EXTRA_HEADERS[column]) })),
])

const rows = computed(() => props.items.map((item) => {
  const name = item[props.kind] ?? ''
  const totalCost = item.total_cost ?? item.total_cost_usd ?? 0
  const totalTokens = item.total_tokens ?? 0
  const actualCost = item.actual_cost ?? item.actual_total_cost_usd
  const successRate = item.success_rate ?? 0
  const avgMs = item.avg_response_time_ms ?? 0
  // Model rows show cache reads only; the other breakdowns include cache writes.
  const cacheTokens = (item.cache_read_tokens ?? 0) + (props.kind === 'model' ? 0 : item.cache_creation_tokens ?? 0)
  const extra: Record<ExtraColumn, Cell> = {
    efficiency: { text: totalTokens > 0 ? `$${(totalCost / totalTokens * 1_000_000).toFixed(2)}/M` : '-', muted: true },
    successRate: { text: `${successRate}%`, class: successRate < 90 ? 'text-destructive' : '' },
    avgResponseTime: { text: avgMs > 0 ? `${(avgMs / 1000).toFixed(2)}s` : '-', muted: true },
  }
  const cells: Cell[] = [
    { text: props.kind === 'model' ? name.replace('claude-', '') : props.kind === 'api_format' ? formatApiFormat(name) : name },
    { text: item.request_count ?? item.requests ?? 0 },
    { text: `${formatTokens(item.effective_input_tokens ?? 0)} / ${formatTokens(item.output_tokens ?? 0)}`, sub: formatTokens(cacheTokens) },
    {
      text: formatCurrency(totalCost),
      class: 'text-primary font-medium',
      sub: props.isAdmin && actualCost != null ? formatCurrency(actualCost) : null,
      subClass: 'text-[10px]',
    },
    { text: formatHitRate(item.cache_hit_rate ?? 0) },
    ...config.value.extra.map(column => extra[column]),
  ]
  return { key: props.kind === 'provider' ? item.provider_key ?? item.provider_id ?? name : name, cells }
}))
</script>
