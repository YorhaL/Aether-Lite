import type { Component } from 'vue'
import { Ban, RefreshCcw, Shuffle } from 'lucide-vue-next'
import { translate } from '@/i18n'
import { formatApiFormat } from '@/api/endpoints/types/api-format'
import { getGenerationTimeMs, getDisplayOutputRate, formatOutputRateValue } from '../performance'
import type { UsageRecord } from '../types'
import { formatServiceTierFact } from './service-tier'
import { formatCandidateSkipReason } from './skipReason'
import { isCyberPolicyError } from './cyberError'
import { parseUsageTimestampMs } from './recordSync'

// Pure presentation helpers shared by the desktop rows and mobile cards of the usage list.

const pad = (value: number) => String(value).padStart(2, '0')

export function formatRecordTimestamp(value: string) {
  const date = new Date(parseUsageTimestampMs(value) ?? Number.NaN)
  const monthDay = `${pad(date.getMonth() + 1)}-${pad(date.getDate())}`
  return {
    date: `${date.getFullYear()}-${monthDay}`,
    shortDate: monthDay,
    time: `${pad(date.getHours())}:${pad(date.getMinutes())}:${pad(date.getSeconds())}`,
  }
}

export function getRecordUserName(record: UsageRecord): string {
  return record.username || record.user_email || (record.user_id ? `User ${record.user_id}` : translate('ui.deletedUser'))
}

export function formatRecordDurationSeconds(ms: number | null | undefined): string {
  return ms == null || !Number.isFinite(ms) ? '-' : `${(ms / 1000).toFixed(2)}s`
}

/** End-to-end first byte / total, falling back to the successful candidate's timing. */
export function formatRecordLatencyPair(record: UsageRecord): string | null {
  const firstByte = record.end_to_end_first_byte_time_ms ?? record.first_byte_time_ms
  const total = record.end_to_end_time_ms ?? record.response_time_ms
  if (firstByte == null && total == null) return null
  return `${formatRecordDurationSeconds(firstByte)} / ${formatRecordDurationSeconds(total)}`
}

export function getRecordPerformanceTitle(record: UsageRecord): string {
  // Output speed is scoped to the successful candidate, not the end-to-end request.
  const rate = formatOutputRateValue(getDisplayOutputRate(record))
  return [
    `端到端首字: ${formatRecordDurationSeconds(record.end_to_end_first_byte_time_ms ?? record.first_byte_time_ms)}`,
    `端到端总耗时: ${formatRecordDurationSeconds(record.end_to_end_time_ms ?? record.response_time_ms)}`,
    `成功候选首字: ${formatRecordDurationSeconds(record.first_byte_time_ms)}`,
    `成功候选耗时: ${formatRecordDurationSeconds(record.response_time_ms)}`,
    `生成耗时: ${formatRecordDurationSeconds(getGenerationTimeMs(record))}`,
    `输出速度: ${rate === '-' ? rate : `${rate} tokens/s`}`,
  ].join('\n')
}

export function formatUserAgent(value: string | null | undefined): string {
  const userAgent = value?.trim()
  if (!userAgent) return '-'
  return userAgent.length > 48 ? `${userAgent.slice(0, 45)}...` : userAgent
}

/** Cross-format conversion, or a same-family format difference worth showing. */
export function shouldShowFormatConversion(record: UsageRecord): boolean {
  if (!record.api_format || !record.endpoint_api_format) return false
  return !!record.has_format_conversion
    || record.api_format.trim().toLowerCase() !== record.endpoint_api_format.trim().toLowerCase()
}

export function getApiFormatTooltip(record: UsageRecord): string {
  if (!record.api_format) return ''
  if (!shouldShowFormatConversion(record)) return formatApiFormat(record.api_format)
  return [
    `用户请求格式: ${formatApiFormat(record.api_format)}`,
    `端点原生格式: ${formatApiFormat(record.endpoint_api_format ?? record.api_format)}`,
    record.has_format_conversion ? '格式转换' : '格式兼容（无需转换）',
  ].join('\n')
}

export function getModelTooltip(record: UsageRecord): string {
  const model = record.model.trim()
  const requested = record.requested_reasoning_effort?.trim()
  const actual = record.reasoning_effort?.trim()
  const reasoning = requested && actual && requested.toLowerCase() !== actual.toLowerCase()
    ? `${requested} -> ${actual}`
    : actual || requested
  const tier = formatServiceTierFact(record.service_tier)
  const mapping = record.target_model?.trim()
  const response = record.response_model?.trim()
  return [
    model,
    mapping && mapping !== model ? `映射模型: ${mapping}` : null,
    response && response !== model ? `响应模型: ${response}` : null,
    reasoning ? `Reasoning: ${reasoning}` : null,
    tier ? `上游请求档位：${tier}\n计费档位：${tier}` : null,
    isCyberPolicyError(record.error_message) ? 'Cyber Policy: blocked' : null,
  ].filter(Boolean).join('\n')
}

export interface AttemptMarker {
  key: 'fallback' | 'skipped-candidate' | 'retry'
  icon: Component
  class: string
  title: string
  ariaLabel: string
}

/**
 * Failover beats "skipped candidate": a skipped candidate was excluded during scheduling and
 * never sent, which explains a provider change without any upstream error.
 */
export function getAttemptMarkers(record: UsageRecord): AttemptMarker[] {
  const reasons = [...new Set((record.skipped_candidate_reasons ?? []).map(formatCandidateSkipReason).filter(Boolean))]
  const skippedTitle = '本次有候选在调度阶段被跳过，请求未发往该候选（因此不会有上游报错）'
  const markers: Array<AttemptMarker | false | undefined> = [
    record.has_fallback && {
      key: 'fallback', icon: Shuffle, class: 'text-amber-600 dark:text-amber-400',
      title: translate('ui.thisRequestFailedOverToAnotherProvider'), ariaLabel: translate('ui.providerFailover'),
    },
    record.has_skipped_candidate && !record.has_fallback && {
      key: 'skipped-candidate', icon: Ban, class: 'text-slate-500 dark:text-slate-400',
      title: reasons.length ? `${skippedTitle}\n跳过原因：${reasons.join('；')}` : skippedTitle,
      ariaLabel: reasons.length ? `有候选被调度跳过：${reasons.join('；')}` : '有候选被调度跳过',
    },
    record.has_retry && {
      key: 'retry', icon: RefreshCcw, class: 'text-blue-600 dark:text-blue-400',
      title: translate('ui.thisRequestWasRetried'), ariaLabel: translate('ui.retried'),
    },
  ]
  return markers.filter((marker): marker is AttemptMarker => !!marker)
}
