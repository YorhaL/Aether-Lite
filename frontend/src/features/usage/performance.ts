export interface UsagePerformanceTiming {
  output_tokens?: number | null
  response_time_ms?: number | null
  first_byte_time_ms?: number | null
  is_stream?: boolean | null
  upstream_is_stream?: boolean | null
}

const finite = (value: number | null | undefined): value is number => value != null && Number.isFinite(value)

export function getGenerationTimeMs({ response_time_ms: total, first_byte_time_ms: firstByte }: UsagePerformanceTiming): number | null {
  if (!finite(total) || !finite(firstByte) || total <= 0 || firstByte < 0 || firstByte >= total) return null
  return total - firstByte
}

/** Streams are measured after the first byte; standard responses over the whole request. */
export function getOutputRateDurationMs(timing: UsagePerformanceTiming): number | null {
  if (timing.upstream_is_stream ?? timing.is_stream ?? false) return getGenerationTimeMs(timing)
  return finite(timing.response_time_ms) && timing.response_time_ms > 0 ? timing.response_time_ms : null
}

export function calculateOutputRate(timing: UsagePerformanceTiming): number | null {
  const outputTokens = timing.output_tokens ?? 0
  const durationMs = getOutputRateDurationMs(timing)
  if (!Number.isFinite(outputTokens) || outputTokens <= 0 || durationMs == null || durationMs <= 0) return null
  return outputTokens / (durationMs / 1000)
}

/** A very short stream tail (<10% of the request) produces implausible rates. */
export function shouldHideOutputRate(outputRate: number | null, timing: UsagePerformanceTiming): boolean {
  const generationMs = getGenerationTimeMs(timing)
  const totalMs = timing.response_time_ms
  if (!(timing.upstream_is_stream ?? timing.is_stream ?? false) || outputRate == null || totalMs == null || generationMs == null) return false
  if (!Number.isFinite(outputRate) || !Number.isFinite(totalMs) || totalMs <= 0) return true
  return generationMs / totalMs < 0.1 && outputRate > 5000
}

export function getDisplayOutputRate(timing: UsagePerformanceTiming): number | null {
  const outputRate = calculateOutputRate(timing)
  return shouldHideOutputRate(outputRate, timing) ? null : outputRate
}

export function formatDurationMs(ms: number | null | undefined, fractionDigits = 2): string {
  if (!finite(ms)) return '-'
  return ms >= 1000 ? `${(ms / 1000).toFixed(fractionDigits)}s` : `${Math.round(ms)}ms`
}

export function formatOutputRateValue(outputRate: number | null | undefined): string {
  if (!finite(outputRate)) return '-'
  if (outputRate >= 1000) return Math.round(outputRate).toLocaleString()
  if (outputRate >= 100) return `${Math.round(outputRate)}`
  return outputRate.toFixed(outputRate >= 10 ? 1 : 2)
}

export function formatOutputRate(outputRate: number | null | undefined): string {
  const value = formatOutputRateValue(outputRate)
  return value === '-' ? value : `${value} tps`
}
