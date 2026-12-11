import type { RequestStatus, UsageRecord } from '../types'
import { isCyberPolicyError } from './cyberError'
import { isUsageProviderVisible } from './providerStats'
import { hasUsageFailureSignal, normalizeRequestStatus } from './status'
import { mergeUsageBillingSnapshot } from './usageBilling'

/** Any server snapshot of a record (list row, active poll, detail) — fields may be absent or null. */
export type UsageRecordSnapshot = { id: string } & { [K in keyof UsageRecord]?: UsageRecord[K] | null }

export type UsageRecordResponseTiming = Pick<UsageRecord, 'response_time_ms' | 'response_time_updated_at'>

type Lifecycle = Pick<UsageRecord, 'status' | 'status_code' | 'error_message' | 'updated_at'>

const STATUS_RANK: Record<string, number> = { pending: 0, streaming: 1, completed: 2, failed: 2, cancelled: 2 }
const rank = (status: string | null | undefined) => (status ? STATUS_RANK[status] ?? -1 : -1)
const isTerminal = (status: string | null | undefined) => rank(status) === 2
const isPositive = (value: unknown): value is number => typeof value === 'number' && Number.isFinite(value) && value > 0
const isDuration = (value: unknown): value is number => typeof value === 'number' && Number.isFinite(value) && value >= 0
const text = (value: unknown) => (typeof value === 'string' && value.trim() ? value : null)

// List/active snapshots may report zeros for metrics the detail drawer already resolved.
const SPARSE_METRICS = [
  'input_tokens', 'effective_input_tokens', 'output_tokens', 'reasoning_tokens', 'total_tokens',
  'cache_creation_input_tokens', 'cache_creation_ephemeral_5m_input_tokens', 'cache_creation_ephemeral_1h_input_tokens',
  'cache_read_input_tokens', 'actual_cost', 'input_audio_tokens', 'output_audio_tokens',
] as const
// Facts about the final provider request: an accepted snapshot without them clears an earlier candidate's value.
const FINAL_CANDIDATE_FACTS = ['target_model', 'reasoning_effort', 'service_tier', 'actual_service_tier', 'response_model'] as const
// Client-request identity: a sparse snapshot never erases a known value.
const STICKY_TEXT = ['api_format', 'endpoint_api_format', 'websocket_transport', 'api_key_name', 'request_type', 'requested_reasoning_effort'] as const
const TRUE_WINS = ['is_websocket', 'has_fallback', 'has_retry', 'chat_pii_redaction'] as const
const FALSE_WINS = ['usage_available', 'usage_pricing_available'] as const
// Detail drawer fields copied as-is when present; text facts there are authoritative, including null.
const DETAIL_VALUES = new Set<string>([
  ...SPARSE_METRICS, ...FALSE_WINS, 'cost', 'is_stream', 'upstream_is_stream', 'client_requested_stream',
  'client_is_stream', 'api_format', 'endpoint_api_format', 'has_format_conversion', 'websocket_transport',
])
const DETAIL_TEXT_FACTS = new Set<string>([...FINAL_CANDIDATE_FACTS, 'requested_reasoning_effort'])

export function parseUsageTimestampMs(value: string | null | undefined): number | null {
  if (!value) return null
  const timestampMs = new Date(/(?:Z|[+-]\d{2}:\d{2})$/i.test(value) ? value : `${value}Z`).getTime()
  return Number.isFinite(timestampMs) ? timestampMs : null
}

/** Positive when `next` is newer, negative when older, null when either side is unknown. */
function snapshotAge(existing: string | null | undefined, next: string | null | undefined): number | null {
  const existingMs = parseUsageTimestampMs(existing)
  const nextMs = parseUsageTimestampMs(next)
  return existingMs == null || nextMs == null ? null : nextMs - existingMs
}

/**
 * Duration and its anchor form one clock: active elapsed time is projected as
 * `response_time_ms + (now - response_time_updated_at)`. Keep the pair atomic and, while
 * active, retain whichever snapshot started earlier (projects the larger elapsed value).
 */
export function mergeUsageRecordResponseTiming(
  existing: UsageRecordResponseTiming,
  next: UsageRecordResponseTiming,
  options: { preferNext?: boolean } = {},
): UsageRecordResponseTiming {
  const pair = (timing: UsageRecordResponseTiming) => ({
    response_time_ms: timing.response_time_ms,
    response_time_updated_at: timing.response_time_updated_at,
  })
  if (!isDuration(next.response_time_ms)) return pair(existing)
  if (options.preferNext || !isDuration(existing.response_time_ms)) return pair(next)
  const existingAt = parseUsageTimestampMs(existing.response_time_updated_at)
  const nextAt = parseUsageTimestampMs(next.response_time_updated_at)
  if (existingAt != null && nextAt != null) {
    return nextAt - next.response_time_ms <= existingAt - existing.response_time_ms ? pair(next) : pair(existing)
  }
  // An anchored snapshot is safer than an unanchored duration for a live clock.
  if (existingAt != null) return pair(existing)
  if (nextAt != null) return pair(next)
  return next.response_time_ms >= existing.response_time_ms ? pair(next) : pair(existing)
}

/** Millisecond timing is floored, so 0 still means the first byte was observed. */
export function mergeUsageRecordFirstByteTimeMs(
  existingValue: number | null | undefined,
  nextValue: number | null | undefined,
): number | null | undefined {
  if (isDuration(existingValue) && isDuration(nextValue)) return Math.max(existingValue, nextValue)
  if (isDuration(existingValue)) return existingValue
  if (isDuration(nextValue)) return nextValue
  return existingValue == null ? existingValue : undefined
}

/**
 * Authoritative (complete list/active) snapshots may replace *and clear* an earlier candidate's
 * error. Otherwise a generic message never downgrades an already resolved Cyber Policy refusal.
 */
export function mergeUsageRecordErrorMessage(
  existingValue: string | null | undefined,
  nextValue: string | null | undefined,
  options: { authoritative?: boolean } = {},
): string | undefined {
  const existing = text(existingValue) ?? undefined
  const next = text(nextValue) ?? undefined
  if (options.authoritative) return next
  if (!next) return existing
  return isCyberPolicyError(existing) && !isCyberPolicyError(next) ? existing : next
}

/**
 * Status, status code and error belong to one snapshot: an older (or regressing) update
 * changes none of them. Only completed/cancelled or a strictly newer terminal snapshot is
 * authoritative for the error; a same-snapshot generic failure keeps a known Cyber refusal.
 */
export function mergeUsageRecordLifecycleSnapshot(
  existing: Lifecycle,
  update: { [K in keyof Lifecycle]?: Lifecycle[K] | null },
): Lifecycle & { accepted: boolean } {
  const age = snapshotAge(existing.updated_at, update.updated_at)
  const stale = age != null && age < 0
  const statusAccepted = !!update.status && !stale && rank(update.status) >= rank(existing.status)
  if (stale || (update.status && !statusAccepted)) return { ...existing, accepted: false }

  const authoritative = statusAccepted && (
    update.status === 'completed' || update.status === 'cancelled' || (isTerminal(update.status) && age != null && age > 0)
  )
  return {
    status: statusAccepted ? update.status ?? undefined : existing.status,
    status_code: 'status_code' in update ? update.status_code ?? undefined : existing.status_code,
    error_message: 'error_message' in update
      ? mergeUsageRecordErrorMessage(existing.error_message, update.error_message, { authoritative })
      : existing.error_message,
    updated_at: update.updated_at ?? existing.updated_at,
    accepted: true,
  }
}

const trueWins = (existing: unknown, next: unknown) => existing === true || next === true
const firstBoolean = (...values: unknown[]) => values.find((value): value is boolean => typeof value === 'boolean')
const mergeStreamFlag = (existing: unknown[], next: unknown[]) => {
  const [previous, current] = [firstBoolean(...existing), firstBoolean(...next)]
  return previous === true || current === true ? true : current ?? previous
}

/**
 * Merge a complete server snapshot (list row or active poll) into a known record. The status
 * only moves forward; when the snapshot is stale or regressing, the lifecycle, timing anchor
 * and final-candidate facts stay as they are, while sparse metrics never fall back to zero.
 */
export function mergeUsageRecordSnapshot(existing: UsageRecord, next: UsageRecordSnapshot): UsageRecord {
  const age = snapshotAge(existing.updated_at, next.updated_at)
  const accepted = !!next.status && !(age != null && age < 0) && rank(next.status) >= rank(existing.status)
  const pick = <K extends keyof UsageRecord>(key: K) => (accepted ? next[key] ?? existing[key] : existing[key])
  const upstreamIsStream = mergeStreamFlag(
    [existing.upstream_is_stream, existing.is_stream],
    [next.upstream_is_stream, next.is_stream],
  ) ?? false
  const clientRequestedStream = mergeStreamFlag(
    [existing.client_requested_stream, existing.client_is_stream],
    [next.client_requested_stream, next.client_is_stream],
  )
  const cost = isPositive(next.cost) ? next.cost : isPositive(existing.cost) ? existing.cost : existing.cost ?? next.cost ?? 0
  const keepProvider = !isUsageProviderVisible(next.provider) && isUsageProviderVisible(existing.provider)

  return {
    ...existing,
    ...next,
    ...mergeUsageBillingSnapshot(existing, { ...next, cost }, accepted),
    ...Object.fromEntries(SPARSE_METRICS.map((key) => {
      const [previous, current] = [existing[key], next[key]]
      return [key, isPositive(current) ? current : isPositive(previous) ? previous : previous ?? current ?? undefined]
    })),
    ...Object.fromEntries(FINAL_CANDIDATE_FACTS.map(key => [key, accepted ? text(next[key]) : existing[key]])),
    ...Object.fromEntries(STICKY_TEXT.map(key => [key, text(next[key]) ?? existing[key]])),
    ...Object.fromEntries(TRUE_WINS.map(key => [key, trueWins(existing[key], next[key])])),
    ...Object.fromEntries(FALSE_WINS.map(key => [
      key,
      existing[key] === false || next[key] === false ? false : next[key] ?? existing[key],
    ])),
    cost,
    status: accepted ? next.status ?? undefined : existing.status,
    provider: accepted && !keepProvider ? next.provider || existing.provider : existing.provider,
    provider_key_name: accepted ? next.provider_key_name || existing.provider_key_name : existing.provider_key_name,
    rate_multiplier: pick('rate_multiplier') ?? undefined,
    updated_at: pick('updated_at'),
    status_code: accepted ? next.status_code ?? undefined : existing.status_code,
    error_message: accepted ? text(next.error_message) ?? undefined : existing.error_message,
    image_progress: pick('image_progress'),
    ...mergeUsageRecordResponseTiming(existing, next, { preferNext: accepted && isTerminal(next.status) }),
    first_byte_time_ms: mergeUsageRecordFirstByteTimeMs(existing.first_byte_time_ms, next.first_byte_time_ms),
    is_stream: upstreamIsStream,
    upstream_is_stream: upstreamIsStream,
    client_requested_stream: clientRequestedStream,
    client_is_stream: mergeStreamFlag(
      [existing.client_is_stream, existing.client_requested_stream],
      [next.client_is_stream, next.client_requested_stream],
    ) ?? clientRequestedStream,
    has_format_conversion: next.has_format_conversion ?? existing.has_format_conversion,
  } as UsageRecord
}

/** camelCase drawer state -> record field (`isWebSocket` is the one irregular spelling). */
const toRecordField = (key: string) => key
  .replace('WebSocket', 'Websocket')
  .replace(/([A-Z]|\d+[a-z])/g, '_$1')
  .toLowerCase()

/**
 * Apply the sparse request state reported by the detail drawer (camelCase keys) in place.
 * Lifecycle fields go through the snapshot rules above; a rejected snapshot changes nothing else.
 */
export function applyUsageRecordDetailState(record: UsageRecord, state: { id: string } & Record<string, unknown>) {
  const update = Object.fromEntries(
    Object.entries(state).map(([key, value]) => [toRecordField(key), value]),
  ) as UsageRecordSnapshot
  if (update.chat_pii_redaction === true) record.chat_pii_redaction = true

  // An active status with a failure signal is already a failure for the list.
  const reported = normalizeRequestStatus(update.status)
  const status: RequestStatus | undefined = (!reported || reported === 'pending' || reported === 'streaming')
    && hasUsageFailureSignal(update) ? 'failed' : reported
  const { accepted, ...lifecycle } = mergeUsageRecordLifecycleSnapshot(record, { ...update, status })
  Object.assign(record, lifecycle)
  if (!accepted) return

  Object.assign(record, mergeUsageBillingSnapshot(record, update))
  const fields = record as unknown as Record<string, unknown>
  for (const [key, value] of Object.entries(update)) {
    if (DETAIL_TEXT_FACTS.has(key)) fields[key] = text(value)
    else if (DETAIL_VALUES.has(key) && value != null && value !== '') fields[key] = value
  }
  if (update.is_websocket === true) record.is_websocket = true
  if ('response_time_ms' in update) {
    Object.assign(record, mergeUsageRecordResponseTiming(
      record,
      { response_time_ms: update.response_time_ms, response_time_updated_at: null },
      { preferNext: isTerminal(status) },
    ))
  }
  if ('first_byte_time_ms' in update) {
    record.first_byte_time_ms = mergeUsageRecordFirstByteTimeMs(record.first_byte_time_ms, update.first_byte_time_ms)
  }
  if ('image_progress' in update && JSON.stringify(record.image_progress ?? null) !== JSON.stringify(update.image_progress ?? null)) {
    record.image_progress = update.image_progress ?? null
  }
}
