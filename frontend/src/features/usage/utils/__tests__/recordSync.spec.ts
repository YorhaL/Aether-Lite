import { describe, expect, it } from 'vitest'

import type { UsageRecord } from '../../types'
import {
  applyUsageRecordDetailState,
  mergeUsageRecordErrorMessage,
  mergeUsageRecordFirstByteTimeMs,
  mergeUsageRecordLifecycleSnapshot,
  mergeUsageRecordResponseTiming,
  mergeUsageRecordSnapshot,
} from '../recordSync'

const CYBER = 'This content was flagged for possible cybersecurity risk. Join the Trusted Access for Cyber program: https://chatgpt.com/cyber'
const anchored = { response_time_ms: 5500, response_time_updated_at: '2026-07-17T12:00:06Z' }

function record(overrides: Partial<UsageRecord> = {}): UsageRecord {
  return {
    id: 'usage-1', model: 'gpt-5.4', input_tokens: 10, output_tokens: 5, total_tokens: 15, cost: 0.001,
    is_stream: true, created_at: '2026-04-23T00:00:00Z', ...overrides,
  }
}

describe('record snapshot merging', () => {
  it('never lets a stale update clear or reduce a resolved first-byte time', () => {
    expect([[500, null], [500, 320], [500, 640], [undefined, 320], [undefined, 0], [0, null], [null, -1], [-1, null]]
      .map(([existing, next]) => mergeUsageRecordFirstByteTimeMs(existing, next)))
      .toEqual([500, 500, 640, 320, 0, 0, null, undefined])
  })

  it.each([
    ['keeps the earlier-started live clock', { response_time_ms: 5000, response_time_updated_at: '2026-07-17T12:00:07Z' }, {}, anchored],
    ['accepts an advanced live clock', { response_time_ms: 7000, response_time_updated_at: '2026-07-17T12:00:07Z' }, {}, null],
    ['ignores an unanchored estimate', { response_time_ms: 6000, response_time_updated_at: null }, {}, anchored],
    ['lets a terminal snapshot win', { response_time_ms: 5200, response_time_updated_at: null }, { preferNext: true }, null],
  ])('response timing %s', (_, next, options, expected) => {
    expect(mergeUsageRecordResponseTiming(anchored, next, options)).toEqual(expected ?? next)
  })

  it.each([
    ['keeps Cyber over a generic trace error', CYBER, 'execution runtime stream ended with a terminal error', {}, CYBER],
    ['keeps an error the trace omits', CYBER, '   ', {}, CYBER],
    ['accepts Cyber discovered by trace', 'Request failed', CYBER, {}, CYBER],
    ['accepts a more specific ordinary error', 'Request failed', 'rate limit exceeded', {}, 'rate limit exceeded'],
    ['lets an authoritative snapshot replace Cyber', CYBER, 'rate limit exceeded', { authoritative: true }, 'rate limit exceeded'],
    ['lets an authoritative snapshot clear Cyber', CYBER, null, { authoritative: true }, undefined],
  ])('error message %s', (_, existing, next, options, expected) => {
    expect(mergeUsageRecordErrorMessage(existing, next, options)).toBe(expected)
  })

  it('treats an accepted active snapshot as authoritative for errors and final-provider facts', () => {
    const active = record({ status: 'streaming', error_message: CYBER, target_model: 'old', service_tier: 'priority', requested_reasoning_effort: 'high' })
    const merged = mergeUsageRecordSnapshot(active, { id: 'usage-1', status: 'completed', error_message: null })
    expect(merged).toMatchObject({ status: 'completed', error_message: undefined, target_model: null, service_tier: null, requested_reasoning_effort: 'high' })
  })

  it('treats status, code and error as one lifecycle snapshot', () => {
    const completed = { status: 'completed' as const, status_code: 200, error_message: undefined, updated_at: '2026-07-17T00:00:02Z' }
    const failed = { status: 'failed' as const, status_code: 400, error_message: CYBER, updated_at: '2026-07-17T00:00:01Z' }
    expect(mergeUsageRecordLifecycleSnapshot(completed, failed)).toEqual({ ...completed, accepted: false })
    expect(mergeUsageRecordLifecycleSnapshot(failed, { ...completed, error_message: null })).toEqual({ ...completed, accepted: true })
  })
})

describe('applyUsageRecordDetailState', () => {
  it('applies camelCase drawer state, promoting an active failure signal to failed', () => {
    const row = record({ status: 'streaming', target_model: 'old-target', is_websocket: false })
    applyUsageRecordDetailState(row, {
      id: 'usage-1',
      status: 'streaming',
      statusCode: 502,
      errorMessage: 'bad gateway',
      inputTokens: 900,
      cacheCreationEphemeral5mInputTokens: 7,
      isWebSocket: true,
      targetModel: null,
      responseTimeMs: 4000,
      chatPiiRedaction: true,
    })
    expect(row).toMatchObject({
      status: 'failed', status_code: 502, error_message: 'bad gateway', input_tokens: 900,
      cache_creation_ephemeral_5m_input_tokens: 7, is_websocket: true, target_model: null,
      response_time_ms: 4000, chat_pii_redaction: true,
    })
  })

  it('ignores everything but the PII marker from a stale detail snapshot', () => {
    const row = record({ status: 'completed', updated_at: '2026-07-17T00:00:02Z' })
    applyUsageRecordDetailState(row, { id: 'usage-1', status: 'failed', updatedAt: '2026-07-17T00:00:01Z', inputTokens: 1, chatPiiRedaction: true })
    expect(row).toMatchObject({ status: 'completed', input_tokens: 10, chat_pii_redaction: true })
    applyUsageRecordDetailState(row, { id: 'usage-1', chatPiiRedaction: false })
    expect(row.chat_pii_redaction).toBe(true)
  })
})
