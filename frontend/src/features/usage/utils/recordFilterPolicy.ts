import type { FilterStatusValue, UsageRecord } from '../types'
import { isUsageRecordActive, isUsageRecordFailed, isUsageUpstreamStream } from './status'

export const ALL = '__all__'

/** Record-list filters, keyed by their query parameter names. */
export interface UsageRecordFilters {
  search: string
  user_id: string
  model: string
  provider: string
  api_format: string
  status: FilterStatusValue
  client_family: string
}

const isHttpSuccess = (record: UsageRecord) => !record.is_websocket && !isUsageRecordFailed(record)

const STATUS_PREDICATES: Partial<Record<FilterStatusValue, (record: UsageRecord) => boolean>> = {
  websocket: record => record.is_websocket === true,
  stream: record => isUsageUpstreamStream(record) && isHttpSuccess(record),
  standard: record => !isUsageUpstreamStream(record) && isHttpSuccess(record),
  active: isUsageRecordActive,
  failed: isUsageRecordFailed,
  cancelled: record => record.status === 'cancelled',
  has_fallback: record => record.has_fallback === true,
  has_retry: record => record.has_retry === true,
  has_skipped_candidate: record => record.has_skipped_candidate === true,
}

/** The user-side API cannot filter by these flags, so they always stay local. */
export function isUserLocalOnlyRecordStatus(status: FilterStatusValue): boolean {
  return status === 'has_retry' || status === 'has_fallback' || status === 'has_skipped_candidate'
}

export function shouldUseServerUserRecordFilters(filters: Pick<UsageRecordFilters, 'search' | 'api_format' | 'status'>): boolean {
  return !isUserLocalOnlyRecordStatus(filters.status)
    && (!!filters.search.trim() || filters.api_format !== ALL || filters.status !== ALL)
}

export function hasUnknownModelOrProvider(record: UsageRecord): boolean {
  return [record.model, record.provider].some(value => ['unknown', 'unknow'].includes(value?.trim().toLowerCase() ?? ''))
}

/** Every whitespace-separated keyword must appear in the model, provider or key names. */
export function matchesUsageRecordSearch(record: UsageRecord, search: string): boolean {
  const values = [
    record.model, record.target_model, record.provider, record.api_key?.id, record.api_key?.name,
    record.api_key?.display, record.api_key_name, record.provider_key_name,
  ].flatMap(value => (value?.trim() ? [value.toLocaleLowerCase()] : []))
  return search.trim().toLocaleLowerCase().split(/\s+/).filter(Boolean)
    .every(keyword => values.some(value => value.includes(keyword)))
}

/** Local filtering for the user page, which loads its records together with the summary. */
export function matchesUserRecordFilters(record: UsageRecord, filters: UsageRecordFilters): boolean {
  return (!isUserLocalOnlyRecordStatus(filters.status) || matchesUsageRecordSearch(record, filters.search))
    && (filters.model === ALL || record.model === filters.model)
    && (filters.provider === ALL || record.provider === filters.provider)
    && (filters.api_format === ALL || record.api_format?.toUpperCase() === filters.api_format.toUpperCase())
    && (STATUS_PREDICATES[filters.status]?.(record) ?? true)
    && (filters.client_family === ALL || record.client_family === filters.client_family)
}
