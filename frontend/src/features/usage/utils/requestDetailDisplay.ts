import type { RequestDetail } from '@/api/dashboard'
import type { RequestTrace } from '@/api/requestTrace'
import { formatByteSize } from '@/utils/format'
import { getEffectiveInputTokens } from '../token-normalization'

export type RequestStateStatus = 'pending' | 'streaming' | 'completed' | 'failed' | 'cancelled'
export type JsonRecord = Record<string, unknown>

const REQUEST_STATE_STATUSES: readonly string[] = ['pending', 'streaming', 'completed', 'failed', 'cancelled']
const TRACE_STATUS: Partial<Record<string, RequestStateStatus>> = {
  success: 'completed', failed: 'failed', cancelled: 'cancelled', streaming: 'streaming', pending: 'pending',
}

export function asRecord(value: unknown): JsonRecord | null {
  return value && typeof value === 'object' && !Array.isArray(value) ? value as JsonRecord : null
}

export function toNumber(value: unknown): number | null {
  const parsed = typeof value === 'number' ? value : typeof value === 'string' ? Number(value) : NaN
  return Number.isFinite(parsed) ? parsed : null
}

export function getNestedValue(record: JsonRecord | null, ...path: string[]): unknown {
  return path.reduce<unknown>((current, key) => asRecord(current)?.[key] ?? null, record)
}

export function getNestedNumber(record: JsonRecord | null, ...path: string[]): number | null {
  return toNumber(getNestedValue(record, ...path))
}

export function getNestedString(record: JsonRecord | null, ...path: string[]): string | null {
  const value = getNestedValue(record, ...path)
  return typeof value === 'string' && value.trim() ? value.trim() : null
}

export function getCaseInsensitiveString(record: JsonRecord | null, key: string): string | null {
  const entry = Object.entries(record ?? {}).find(([name, value]) => (
    name.toLowerCase() === key.toLowerCase() && typeof value === 'string' && value.trim()
  ))
  return entry ? String(entry[1]).trim() : null
}

/** Non-null and, for objects/arrays, non-empty. */
export function hasContent(data: unknown): boolean {
  if (data === null || data === undefined) return false
  return typeof data !== 'object' || Object.keys(data).length > 0
}

/** Render numeric `*bytes` fields as human-readable sizes, recursively. */
export function formatMetadataDisplayValue(value: unknown, key = ''): unknown {
  if (typeof value === 'number' && Number.isFinite(value) && /bytes$/i.test(key)) return formatByteSize(value)
  if (Array.isArray(value)) return value.map(item => formatMetadataDisplayValue(item))
  if (value && typeof value === 'object') {
    return Object.fromEntries(Object.entries(value).map(([k, v]) => [k, formatMetadataDisplayValue(v, k)]))
  }
  return value
}

export function mapTraceFinalStatusToRequestStatus(
  status?: RequestTrace['final_status'] | null,
): RequestStateStatus | undefined {
  return status ? TRACE_STATUS[status] : undefined
}

/** A pending/streaming (or unknown) status with a failure signal is reported as failed. */
export function resolveRequestStateStatus(
  status: unknown,
  statusCode?: number | null,
  errorMessage?: string | null,
): RequestStateStatus | undefined {
  const normalized = typeof status === 'string' ? status.trim().toLowerCase() : ''
  const known = REQUEST_STATE_STATUSES.includes(normalized) ? normalized as RequestStateStatus : undefined
  const failureSignal = (statusCode ?? 0) >= 400 || Boolean(errorMessage?.trim())
  return failureSignal && (!known || known === 'pending' || known === 'streaming') ? 'failed' : known
}

export function resolveRequestStateStatusFromDetail(
  detail: Pick<RequestDetail, 'status' | 'status_code' | 'error_message'>,
): RequestStateStatus | undefined {
  return resolveRequestStateStatus(detail.status, detail.status_code, detail.error_message)
}

/** First positive of structured/total/legacy cost, else the first numeric one. */
export function detailTotalCost(detail: RequestDetail): number | null {
  const candidates = [asRecord(detail.cost)?.total, detail.total_cost, detail.cost].map(toNumber)
  return candidates.find(value => value != null && value > 0) ?? candidates.find(value => value != null) ?? null
}

export function detailCacheCreation5mTokens(detail: RequestDetail): number | null {
  return toNumber(detail.cache_creation_input_tokens_5m) ?? toNumber(detail.cache_creation_ephemeral_5m_input_tokens)
}

export function detailCacheCreation1hTokens(detail: RequestDetail): number | null {
  return toNumber(detail.cache_creation_input_tokens_1h) ?? toNumber(detail.cache_creation_ephemeral_1h_input_tokens)
}

export function detailEffectiveInputTokens(detail: RequestDetail): number {
  return getEffectiveInputTokens({ ...detail, input_tokens: detail.input_tokens ?? detail.tokens?.input })
}
