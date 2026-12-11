import { describe, expect, it } from 'vitest'

import {
  formatUsageStreamLabel,
  isUsageRecordFailed,
  normalizeRequestStatus,
  resolveDisplayRequestStatus,
  resolveTimelineFinalStatus,
} from '../status'

describe('usage status helpers', () => {
  it.each([
    ['completed beats stale failure fields', { status: 'completed', status_code: 429, error_message: 'rate limited' }, false, 'completed'],
    ['failed beats a 2xx transport code', { status: 'failed', status_code: 200 }, true, 'failed'],
    ['missing status falls back to failure signals', { status_code: 429, error_message: 'rate limited' }, true, 'failed'],
    ['an active row with an error has failed', { status: 'pending', status_code: 503, error_message: 'upstream failed' }, true, 'failed'],
    ['failed image progress fails an active row', { status: 'streaming', image_progress: { phase: 'failed' } }, true, 'failed'],
    ['streaming waits for the first byte', { status: 'streaming' }, false, 'pending'],
    ['streaming with a 0ms first byte', { status: 'streaming', first_byte_time_ms: 0 }, false, 'streaming'],
  ])('%s', (_, record, failed, display) => {
    expect(isUsageRecordFailed(record)).toBe(failed)
    expect(resolveDisplayRequestStatus(record)).toBe(display)
  })

  it('normalizes status strings and labels stream conversions', () => {
    expect(normalizeRequestStatus(' Completed ')).toBe('completed')
    expect(normalizeRequestStatus('error')).toBeUndefined()
    expect(formatUsageStreamLabel({ is_stream: true, upstream_is_stream: true })).toBe('流式')
    expect(formatUsageStreamLabel({ is_stream: false, upstream_is_stream: false })).toBe('标准')
    expect(formatUsageStreamLabel({ is_stream: true, api_format: 'openai_chat' })).toBe('标准->流式')
  })

  it.each([
    [{ traceFinalStatus: 'success', requestStatus: 'failed', statusCode: 200 }, 'failed'],
    [{ traceFinalStatus: 'failed', statusCode: 200 }, 'failed'],
    [{ traceFinalStatus: 'success', requestStatus: 'completed', statusCode: 302 }, 'failed'],
    [{ requestStatus: 'failed' }, 'failed'],
    [{ hasPendingCandidates: true, requestStatus: 'failed' }, 'failed'],
    [{ requestStatus: 'streaming', statusCode: 200 }, 'streaming'],
    [{ requestStatus: 'streaming', statusCode: 503, traceFinalStatus: 'failed' }, 'streaming'],
    [{ requestStatus: 'pending', statusCode: 200, traceFinalStatus: 'success' }, 'pending'],
    [{ hasPendingCandidates: true, statusCode: 200 }, 'pending'],
    [{ statusCode: 200 }, 'success'],
    [{ statusCode: 302 }, 'failed'],
    [{ traceFinalStatus: 'streaming' }, 'streaming'],
    [{}, 'pending'],
  ])('resolves the timeline status for %o as %s', (params, expected) => {
    expect(resolveTimelineFinalStatus(params)).toBe(expected)
  })
})
