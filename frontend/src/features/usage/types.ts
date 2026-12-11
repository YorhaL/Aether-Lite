import type { UsageByProvider } from '@/api/usage'

export type { UsageRecord, RequestStatus } from '@/api/usageRecords'

/** Provider aggregation rows are rendered straight from the backend shape. */
export type ProviderStatsItem = UsageByProvider

export interface DateRangeParams {
  from?: string
  to?: string
  start_date?: string
  end_date?: string
  preset?: string
  granularity?: 'hour' | 'day' | 'week' | 'month'
  timezone?: string
  tz_offset_minutes?: number
}

export type PeriodValue = 'today' | 'yesterday' | 'last7days' | 'last30days' | 'last90days'

export type FilterStatusValue = '__all__' | 'stream' | 'standard' | 'websocket' | 'active' | 'failed' | 'cancelled'
  | 'has_fallback' | 'has_retry' | 'has_skipped_candidate'
