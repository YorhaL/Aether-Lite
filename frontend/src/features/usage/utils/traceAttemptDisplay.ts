import { getI18nLocale, translate, type MessageKey } from '@/i18n'
import type { CandidateProxy, CandidateRecord, ImageProgress, RequestTrace } from '@/api/requestTrace'
import { formatApiFormat } from '@/api/endpoints/types/api-format'
import {
  buildFailureDiagnosticBundle,
  diagnosticObject,
  normalizeFailurePath,
  text,
  unwrapDiagnosticMessage,
  visibleFailureRecords,
} from './failureDiagnostic'

/** 时间线上连续同一提供商的候选合并为一组。 */
export interface TraceNodeGroup {
  key: string
  providerName: string
  attempts: CandidateRecord[]
  status: string
  hasConversion: boolean
}

export { text }
export const isRenderable = (value: unknown): boolean =>
  value != null && (typeof value === 'string' ? value.trim() !== '' : typeof value !== 'object' || Object.keys(value).length > 0)

// —— 状态 ——
const STATUS_TONE: Record<string, string> = {
  available: 'available', unused: 'available', pending: 'pending', streaming: 'pending',
  stream_interrupted: 'failed', success: 'success', failed: 'failed', cancelled: 'cancelled', skipped: 'skipped',
}
const STATUS_LABEL: Record<string, MessageKey> = {
  available: 'ui.availableNotAttempted', unused: 'ui.unusedfa73ed8', pending: 'ui.inProgress',
  streaming: 'ui.transferring', stream_interrupted: 'ui.streamInterrupted', success: 'ui.success',
  failed: 'ui.failed28384d7', cancelled: 'ui.canceled', skipped: 'ui.skip',
}
export const getStatusColorClass = (status: string) => `status-${STATUS_TONE[status] ?? 'available'}`
export const getStatusLabel = (status: string) => STATUS_LABEL[status] ? translate(STATUS_LABEL[status]) : status

/** 展示状态：终态优先（2xx 以外的“成功”视为失败），其次进行中，最后按 HTTP 状态码兜底。 */
export function getDisplayStatus(attempt: CandidateRecord): string {
  const code = attempt.status_code
  const hasCode = typeof code === 'number'
  if (attempt.status === 'success') return hasCode && (code < 200 || code >= 300) ? 'failed' : 'success'
  if (['failed', 'cancelled', 'skipped', 'stream_interrupted'].includes(attempt.status)) return attempt.status
  if (!attempt.finished_at && (attempt.status === 'pending' || attempt.status === 'streaming' || attempt.started_at)) return 'pending'
  if (hasCode && code >= 200) return code < 300 ? 'success' : 'failed'
  return attempt.status
}

// —— 展示格式 ——
const PROVIDER_AUTH_LABELS: Record<string, string> = {
  codex: 'Codex', kiro: 'Kiro', antigravity: 'Antigravity', claude_code: 'Claude Code', gemini_cli: 'Gemini CLI',
}
const AUTH_LABELS: Record<string, string> = { ...PROVIDER_AUTH_LABELS, oauth: 'OAuth', service_account: 'Service Account' }
export const formatAuthType = (authType: string) => AUTH_LABELS[authType] ?? authType
export const isOAuthType = (authType = '') => authType !== '' && !['api_key', 'service_account'].includes(authType)

export const getProviderDisplayName = (attempt: CandidateRecord): string =>
  text(attempt.provider_name)
  || PROVIDER_AUTH_LABELS[text(attempt.key_auth_type).toLowerCase()]
  || translate('chart.unknown')

export const formatLatency = (ms?: number | null): string => {
  if (ms == null) return '-'
  const value = Math.max(0, Math.round(ms))
  return value >= 1000 ? `${(value / 1000).toFixed(2)}s` : `${value}ms`
}

export const formatTime = (value: string | number) => {
  const date = new Date(value)
  const time = date.toLocaleTimeString(getI18nLocale(), { hour12: false, hour: '2-digit', minute: '2-digit', second: '2-digit' })
  return `${time}.${String(date.getMilliseconds()).padStart(3, '0')}`
}

const TERMINAL_STATUSES = ['success', 'failed', 'cancelled', 'stream_interrupted']

/** 尝试的起止时间；结束时间缺失或不晚于开始时间时，用延迟补齐终态尝试的结束点。 */
export function resolveAttemptTimeRange(attempt: CandidateRecord) {
  if (!attempt.started_at) return null
  const start = Date.parse(attempt.started_at)
  let end = attempt.finished_at ? Date.parse(attempt.finished_at) : NaN
  const latency = attempt.latency_ms ?? 0
  if (latency > 0 && !(end > start) && (attempt.finished_at || TERMINAL_STATUSES.includes(attempt.status))) end = start + latency
  return Number.isFinite(end) ? { start, end, duration: formatLatency(end - start) } : { start }
}

export const imageProgressOf = (attempt: CandidateRecord): ImageProgress | null => {
  const progress = attempt.image_progress ?? attempt.extra_data?.image_progress
  return progress && typeof progress === 'object' && Object.values(progress).some(value => value != null && value !== '')
    ? progress
    : null
}

export const formatProgressFrameTime = (value?: number | null): string => {
  if (typeof value !== 'number' || value <= 0) return '-'
  const age = Date.now() - value
  return age >= 0 && age < 60_000 ? `${Math.round(age / 1000)}s 前 (${formatTime(value)})` : formatTime(value)
}

/** 代理 timing 分阶段展示（后端持久化时只保留 TTFB 与等待响应头相关字段）。 */
export function proxyTimingBreakdown(proxy: CandidateProxy): string {
  const t = proxy.timing
  if (!t) return ''
  const wait = t.response_wait_ms
    ?? (t.connection_acquire_ms != null && t.ttfb_ms != null ? t.ttfb_ms - t.connection_acquire_ms : null)
  return [
    t.ttfb_ms ? `TTFB ${formatLatency(t.ttfb_ms)}` : '',
    wait && wait > 0
      ? `等待响应头 ${formatLatency(wait)}`
      : t.upstream_processing_ms ? `等待响应头(旧版估算) ${formatLatency(t.upstream_processing_ms)}` : '',
  ].filter(Boolean).join(' / ')
}

/** 依次从 candidate extra_data、trace、请求元数据中取第一个可用的请求路径。 */
export function resolveRequestPath(...sources: unknown[]): string {
  for (const source of sources) {
    const object = diagnosticObject(source)
    const full = text(object.request_path_and_query)
    if (full) return full
    const path = text(object.request_path)
    if (!path) continue
    const query = text(object.request_query_string).replace(/^\?/, '')
    return query && !path.includes('?') ? `${path}?${query}` : path
  }
  return ''
}

/** 上游真实响应：只保留有内容的字段，空 body_state(none) 视为没有响应。 */
export function normalizeUpstreamResponse(value: unknown): Record<string, unknown> | null {
  const raw = diagnosticObject(value)
  const bodyState = text(raw.body_state).toLowerCase() === 'none' ? '' : text(raw.body_state)
  const entries = Object.entries({
    status_code: typeof raw.status_code === 'number' ? raw.status_code : undefined,
    headers: isRenderable(raw.headers) ? raw.headers : undefined,
    body: isRenderable(raw.body) ? raw.body : undefined,
    body_ref: text(raw.body_ref) || undefined,
    body_state: bodyState || undefined,
  }).filter(([, entry]) => entry !== undefined)
  return entries.length ? Object.fromEntries(entries) : null
}

export const keyDisplayOf = (attempt: CandidateRecord) => attempt.key_account_label || attempt.key_name || attempt.key_id || ''

export function keyFormatsOf(attempt: CandidateRecord): string[] {
  let value = attempt.key_api_formats
  if (typeof value === 'string' && value.trim()) {
    const raw = value.trim()
    try { value = JSON.parse(raw) } catch { return [raw] }
  }
  return Array.isArray(value) ? value.map(text).filter(Boolean) : []
}

// —— 错误信息 ——
const STREAM_TERMINAL = /(?:unsupported provider stream finish reason|upstream stream ended with finish reason)\s*:/i
export const isStreamTerminalDiagnosticMessage = (message: string) => STREAM_TERMINAL.test(message)
export const isStreamFinishErrorDiagnostic = (message: string) =>
  /(?:unsupported provider stream finish reason|upstream stream ended with finish reason)\s*:\s*error(?:[ \t]*(?:$|\r?\n)|["')])/i.test(message)
const isGenericRuntimeStatus = (message: string) => /execution runtime (stream )?returned non-success status \d+/i.test(message)

export const isConversionDiagnosticMessage = (message: string): boolean => {
  const normalized = message.trim()
  return Boolean(normalized) && !isStreamTerminalDiagnosticMessage(normalized)
    && /conversion|converted|convertible|lossy conversion|unsupported field|unaudited field|invalid enum value|invalid target field|unsupported ai format|failed to (parse|emit) .+ (request|response)|unsupported provider stream (event|finish reason)|转换|无损|字段 .*不支持/i.test(normalized)
}

export const isActionableDiagnosticMessage = (message: string) =>
  /local sync attempt failed before terminal finalization|unsupported provider stream (event|finish reason)/i.test(message)
  || isStreamTerminalDiagnosticMessage(message)
  || isConversionDiagnosticMessage(message)

/** 通用的“执行运行时返回非成功状态”不如具体诊断有用，优先展示可操作的那条。 */
export function chooseAttemptRawErrorMessage(flowMessage: string, fallbackMessage: string, diagnosticMessage: string): string {
  const [flow, fallback, diagnostic] = [flowMessage, fallbackMessage, diagnosticMessage].map(text)
  if (flow && fallback && !isActionableDiagnosticMessage(flow) && isActionableDiagnosticMessage(fallback)) return fallback
  if (diagnostic && isActionableDiagnosticMessage(diagnostic) && [flow, fallback].some(isGenericRuntimeStatus)) return diagnostic
  return flow || fallback || diagnostic
}

const formatPair = (source: string, target: string) => `${formatApiFormat(source.trim())} → ${formatApiFormat(target.trim())}`
const formatField = (field: string) => normalizeFailurePath(field)

const CONVERSION_MESSAGES: Array<[RegExp, (match: RegExpMatchArray) => string]> = [
  [/^lossy conversion blocked from\s+(\S+)\s+to\s+(\S+)\s+at\s+([^:]+):\s*(.+)$/i,
    m => `${formatPair(m[1], m[2])} 在字段 ${formatField(m[3])} 会丢失信息：${m[4].trim()}`],
  [/^unaudited field\s+(.+?)\s+in\s+(.+?)\s+cannot be converted to\s+(\S+):\s*(.+)$/i,
    m => `${formatPair(m[2], m[3])} 的字段 ${formatField(m[1])} 尚未审计，不能安全转换：${m[4].trim()}`],
  [/^unsupported field\s+(.+?)\s+in\s+([^:]+(?::[^:]+)?):\s*(.+)$/i,
    m => `${formatApiFormat(m[2])} 不支持字段 ${formatField(m[1])}：${m[3].trim()}`],
  [/^invalid enum value\s+(.+?)\s+for\s+([\w:-]+)\.(.+)$/i,
    m => `${formatApiFormat(m[2])} 字段 ${formatField(m[3])} 的枚举值 ${m[1].trim()} 无效`],
  [/^invalid target field\s+(.+?)\s+for\s+(.+?):\s*(.+)$/i,
    m => `目标格式 ${formatApiFormat(m[2])} 字段 ${formatField(m[1])} 无效：${m[3].trim()}`],
  [/^unsupported AI format:\s*(.+)$/i, m => `不支持的 API 格式 ${m[1].trim()}`],
  [/^failed to\s+(parse|emit)\s+(.+?)\s+(request|response)$/i,
    m => `无法${/parse/i.test(m[1]) ? '解析' : '生成'} ${formatApiFormat(m[2])} ${/request/i.test(m[3]) ? '请求体' : '响应体'}`],
]

function fieldDetail(message: string): string {
  const assigned = message.match(/field\s+([^;=]+?)\s*=\s*("(?:\\.|[^"\\])*"|[^;]+)/i)
  if (assigned) return `字段 ${formatField(assigned[1])} = ${assigned[2].trim()}`
  const unsupported = message.match(/field\s+([^;]+?)\s+is unsupported/i)
  return unsupported ? `字段 ${formatField(unsupported[1])} 不支持` : ''
}

const LOSSLESS_SUFFIX = '，无法无损转换到客户端请求格式'

/** 把运行时/转换器的英文错误翻译成可读中文；未知错误原样返回。 */
export function formatAttemptErrorMessage(message: string, statusCode?: number): string {
  const normalized = unwrapDiagnosticMessage(message)
  if (!normalized) return ''
  if (isStreamFinishErrorDiagnostic(normalized)) return translate('ui.theUpstreamStreamEndedWithAnErrorFinishReasonError')
  if (/unsupported provider stream event cannot be converted losslessly/i.test(normalized)) {
    const detail = fieldDetail(normalized)
    return `流式格式转换失败：上游返回了当前不支持的 stream event${detail ? `（${detail}）` : ''}${LOSSLESS_SUFFIX}`
  }
  if (/unsupported provider stream finish reason/i.test(normalized)) {
    const terminal = normalized.match(/^unsupported provider stream finish reason\s*:\s*(.+)$/i)
    if (terminal) return `流式终态校验失败：上游返回了当前不支持的 finish reason（${terminal[1].trim()}），已按失败处理`
    const legacy = normalized.match(/unsupported provider stream finish reason\s+(.+?)\s+cannot be converted losslessly/i)
    const detail = fieldDetail(normalized) || (legacy ? `字段 $.finish_reason = ${legacy[1].trim()}` : '')
    return `流式格式转换失败：上游返回了当前不支持的 finish reason${detail ? `（${detail}）` : ''}${LOSSLESS_SUFFIX}`
  }
  for (const [pattern, format] of CONVERSION_MESSAGES) {
    const match = normalized.match(pattern)
    if (match) return `格式转换失败：${format(match)}`
  }
  if (isGenericRuntimeStatus(normalized)) return statusCode != null ? `上游返回非成功状态 ${statusCode}` : '上游返回非成功状态'
  return normalized
}

export const firstVisibleDiagnosticMessage = (extra: unknown): string =>
  visibleFailureRecords(diagnosticObject(extra)).map(record => text(record.message)).find(Boolean) ?? ''

function analysisHint(raw: string): string {
  if (isStreamFinishErrorDiagnostic(raw)) return translate('ui.theUpstreamFinishReasonReportsAStreamingErrorInspectError')
  if (isStreamTerminalDiagnosticMessage(raw)) return translate('ui.theFailureIsInUpstreamStreamTerminalValidationCheckThe')
  if (raw.includes('unsupported provider stream event')) return translate('ui.theFailureIsInUpstreamStreamingEventParsingOrConversion')
  if (raw.includes('finish reason')) return translate('ui.theFailureIsInFinishReasonMappingCheckWhetherAn')
  if (/lossy conversion|无损|丢失信息|request_conversion/.test(raw)) return translate('ui.theFailureIsInRequestOrResponseConversionCheckWhether')
  return translate('ui.startReplayingFromTheBreakpointFieldIfTheBreakpointIsb754dc3')
}

/** 组装单个失败/跳过尝试的诊断包（复制前的本地版本，不含请求体证据）。 */
export function buildAttemptDiagnostic(attempt: CandidateRecord, context: {
  trace: RequestTrace | null
  requestApiFormat?: string | null
  requestPath: string
  summary: string
  statusCode?: number
  upstreamResponse: Record<string, unknown> | null
  rawMessage: string
}): Record<string, unknown> {
  const extra = diagnosticObject(attempt.extra_data)
  const hidden = diagnosticObject(extra.failure_diagnostic).safe_to_show === false
  const visible = (key: string) => hidden || !Object.keys(diagnosticObject(extra[key])).length ? null : diagnosticObject(extra[key])
  const providerFormat = text(extra.provider_api_format)
  const clientFormat = text(extra.client_api_format) || text(context.requestApiFormat)
  const rawForPath = context.rawMessage || attempt.error_message || ''
  return buildFailureDiagnosticBundle({
    summary: context.summary,
    breakpoint: isStreamTerminalDiagnosticMessage(rawForPath) ? '$.finish_reason' : '$',
    analysis_hint: analysisHint(`${context.summary}\n${context.rawMessage}\n${attempt.error_message ?? ''}`.toLowerCase()),
    request: {
      request_id: context.trace?.request_id ?? attempt.request_id,
      path: context.requestPath || null,
      format_conversion: clientFormat || providerFormat
        ? `${clientFormat ? formatApiFormat(clientFormat) : '未知请求格式'} → ${providerFormat ? formatApiFormat(providerFormat) : '未知上游格式'}`
        : null,
      client_api_format: clientFormat || null,
      provider_api_format: providerFormat || null,
      needs_conversion: extra.needs_conversion ?? null,
      conversion_mode: text(extra.conversion_mode) || null,
    },
    node: {
      candidate_id: attempt.id,
      candidate_index: attempt.candidate_index,
      retry_index: attempt.retry_index,
      provider: attempt.provider_name || attempt.provider_id || null,
      key: keyDisplayOf(attempt) || null,
      status: attempt.status,
      status_code: context.statusCode ?? attempt.status_code ?? null,
      skip_reason: attempt.skip_reason ?? null,
      error_type: attempt.error_type ?? null,
      error_message: attempt.error_message ?? null,
    },
    raw: {
      failure_diagnostic: visible('failure_diagnostic'),
      request_conversion_error: visible('request_conversion_error'),
      request_body_build_error: visible('request_body_build_error'),
      error_flow: Object.keys(diagnosticObject(extra.error_flow)).length ? extra.error_flow : null,
      upstream_response: context.upstreamResponse,
    },
  }, attempt, context.trace, context.rawMessage)
}
