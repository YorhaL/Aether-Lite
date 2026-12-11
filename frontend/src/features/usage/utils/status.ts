import type { RequestStatus, UsageRecord } from '../types'

export type TimelineFinalStatus = 'success' | 'failed' | 'streaming' | 'pending' | 'cancelled'

type StatusLike = string | null | undefined

type FailureSignal = {
  status?: StatusLike
  status_code?: number | null
  error_message?: string | null
  image_progress?: { phase?: string | null } | null
  first_byte_time_ms?: number | null
}

type StreamFields = Pick<
  UsageRecord,
  'is_stream' | 'upstream_is_stream' | 'client_requested_stream' | 'client_is_stream' | 'api_format' | 'endpoint_api_format'
>

const REQUEST_STATUSES: readonly string[] = ['pending', 'streaming', 'completed', 'failed', 'cancelled']
const TIMELINE_STATUSES: readonly string[] = ['success', 'failed', 'streaming', 'pending', 'cancelled']
const FORMAT_ALIASES: Record<string, string> = {
  openai: 'openai:chat',
  claude: 'claude:messages',
  gemini: 'gemini:generate_content',
}
/** Formats whose clients get a non-streamed response unless they explicitly ask otherwise. */
const NON_STREAM_DEFAULT_FORMATS = new Set([
  'openai:chat', 'openai:responses', 'openai:responses:compact', 'openai:search', 'openai:image', 'claude:messages',
])

const isSuccessCode = (code: number | null | undefined) => typeof code === 'number' && code >= 200 && code < 300

export function hasUsageFailureSignal(record: FailureSignal): boolean {
  return (typeof record.status_code === 'number' && record.status_code >= 400)
    || !!record.error_message?.trim()
    || record.image_progress?.phase?.trim().toLowerCase() === 'failed'
}

export function normalizeRequestStatus(status: StatusLike): RequestStatus | undefined {
  const normalized = status?.trim().toLowerCase() ?? ''
  return REQUEST_STATUSES.includes(normalized) ? normalized as RequestStatus : undefined
}

/** Explicit lifecycle wins; active rows with a non-2xx failure signal have already failed. */
export function isUsageRecordFailed(record: FailureSignal): boolean {
  const status = normalizeRequestStatus(record.status)
  if (status === 'failed') return true
  if (status === 'completed' || status === 'cancelled') return false
  return !isSuccessCode(record.status_code) && hasUsageFailureSignal(record)
}

export function resolveDisplayRequestStatus(record: FailureSignal): RequestStatus | undefined {
  const status = normalizeRequestStatus(record.status)
  if (!status) return hasUsageFailureSignal(record) ? 'failed' : undefined
  if ((status === 'pending' || status === 'streaming') && isUsageRecordFailed(record)) return 'failed'
  // Streaming without a first byte is still waiting from the user's point of view.
  return status === 'streaming' && record.first_byte_time_ms == null ? 'pending' : status
}

export function isUsageRecordActive(record: FailureSignal): boolean {
  const status = resolveDisplayRequestStatus(record)
  return status === 'pending' || status === 'streaming'
}

function resolveUsageStreamModes(record: StreamFields) {
  const upstreamStream = record.upstream_is_stream ?? record.is_stream
  const rawFormat = (record.api_format ?? record.endpoint_api_format)?.trim().toLowerCase().replaceAll('_', ':') ?? ''
  const format = FORMAT_ALIASES[rawFormat] ?? rawFormat
  const clientRequestedStream = record.client_requested_stream
    ?? record.client_is_stream
    ?? (NON_STREAM_DEFAULT_FORMATS.has(format) ? false : upstreamStream)
  return { clientRequestedStream, upstreamStream }
}

export function isUsageUpstreamStream(record: StreamFields): boolean {
  return resolveUsageStreamModes(record).upstreamStream
}

export function resolveUsageStreamLabelSegments(record: StreamFields) {
  const { clientRequestedStream, upstreamStream } = resolveUsageStreamModes(record)
  const label = (stream: boolean) => (stream ? '流式' : '标准')
  return { client: label(clientRequestedStream), upstream: label(upstreamStream), hasConversion: clientRequestedStream !== upstreamStream }
}

export function formatUsageStreamLabel(record: StreamFields): string {
  const { client, upstream, hasConversion } = resolveUsageStreamLabelSegments(record)
  return hasConversion ? `${client}->${upstream}` : client
}

function toTimelineStatus(status: StatusLike): TimelineFinalStatus | undefined {
  const requestStatus = normalizeRequestStatus(status)
  return requestStatus === 'completed' ? 'success' : requestStatus
}

/**
 * Request lifecycle beats trace status, which beats pending candidates, which beat the
 * status code. A terminal "success" is still downgraded when the code is not 2xx.
 */
export function resolveTimelineFinalStatus(params: {
  hasPendingCandidates?: boolean
  traceFinalStatus?: string | null
  requestStatus?: StatusLike
  statusCode?: number
}): TimelineFinalStatus {
  const success = typeof params.statusCode === 'number' ? isSuccessCode(params.statusCode) : undefined
  const downgrade = (status: TimelineFinalStatus) => (status === 'success' && success === false ? 'failed' : status)

  const requestStatus = toTimelineStatus(params.requestStatus)
  if (requestStatus) return downgrade(requestStatus)

  const normalizedTrace = params.traceFinalStatus?.trim().toLowerCase() ?? ''
  const traceStatus = TIMELINE_STATUSES.includes(normalizedTrace) ? normalizedTrace as TimelineFinalStatus : undefined
  if (traceStatus === 'success' || traceStatus === 'failed' || traceStatus === 'cancelled') return downgrade(traceStatus)
  if (params.hasPendingCandidates) return 'pending'
  if (success !== undefined) return success ? 'success' : 'failed'
  return traceStatus ?? 'pending'
}
