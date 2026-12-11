import { beforeEach, describe, expect, it, vi } from 'vitest'
import { ref } from 'vue'

const api = vi.hoisted(() => ({
  getAllUsageRecords: vi.fn(),
  getAllUsageRecordTotal: vi.fn(),
  getUsageByModel: vi.fn(),
  getUsageByProvider: vi.fn(),
  getUsageByApiFormat: vi.fn(),
  getUsage: vi.fn(),
}))

vi.mock('@/api/usage', () => ({ usageApi: api }))
vi.mock('@/api/me', () => ({ meApi: { getUsage: api.getUsage } }))
vi.mock('@/utils/logger', () => ({ log: { error: vi.fn(), warn: vi.fn() } }))

import { useUsageData } from '../useUsageData'
import type { UsageRecord } from '../../types'
import { resolveUsageBilling } from '../../utils/usageBilling'

const CYBER = 'This content was flagged for possible cybersecurity risk. https://chatgpt.com/cyber'
const range = { preset: 'today', tz_offset_minutes: 0 }

function record(overrides: Partial<UsageRecord> = {}): UsageRecord {
  return {
    id: 'usage-1',
    model: 'gpt-5',
    input_tokens: 10,
    output_tokens: 5,
    total_tokens: 15,
    cost: 0.01,
    is_stream: false,
    created_at: '2026-05-01T00:00:00Z',
    status: 'completed',
    ...overrides,
  }
}

const page = (overrides: Partial<UsageRecord>, extra = {}) => ({ records: [record(overrides)], total: 1, limit: 20, offset: 0, ...extra })

/** Admin usage data whose list returns each given snapshot in turn. */
function adminList() {
  const data = useUsageData({ isAdminPage: ref(true) })
  const load = async (overrides: Partial<UsageRecord>, extra = {}, pageNumber = 1) => {
    api.getAllUsageRecords.mockResolvedValueOnce(page(overrides, extra))
    await data.loadRecords({ page: pageNumber, pageSize: 20 }, undefined, range)
    return data.currentRecords.value[0]
  }
  return { ...data, load }
}

const flush = async () => {
  await Promise.resolve()
  await Promise.resolve()
}

beforeEach(() => {
  vi.clearAllMocks()
  api.getAllUsageRecordTotal.mockResolvedValue(1)
  api.getUsageByModel.mockResolvedValue([])
  api.getUsageByProvider.mockResolvedValue([])
  api.getUsageByApiFormat.mockResolvedValue([])
})

describe('useUsageData record merging', () => {
  it.each([
    ['rejects a regressing snapshot as a unit', { status: 'failed', status_code: 524, error_message: 'error code: 524', response_time_ms: 125_000 }, { status: 'pending', response_time_ms: null }, { status: 'failed', status_code: 524, error_message: 'error code: 524', response_time_ms: 125_000 }],
    ['rejects an older terminal snapshot as a unit', { status: 'completed', status_code: 200, updated_at: '2026-07-17T00:00:02Z' }, { status: 'failed', status_code: 400, error_message: CYBER, updated_at: '2026-07-17T00:00:01Z' }, { status: 'completed', status_code: 200, error_message: undefined }],
    ['clears a failed candidate Cyber error when the final candidate completes', { status: 'failed', status_code: 400, error_message: CYBER, updated_at: '2026-07-17T00:00:01Z' }, { status: 'completed', status_code: 200, updated_at: '2026-07-17T00:00:02Z' }, { status: 'completed', status_code: 200, error_message: undefined }],
  ] as const)('%s', async (_, first, second, expected) => {
    const { load } = adminList()
    await load(first)
    const merged = await load(second)
    expect(merged).toMatchObject(expected)
    expect(merged.error_message).toBe(expected.error_message)
  })

  it('keeps live response duration and its anchor atomic across stale refreshes', async () => {
    const { load } = adminList()
    await load({ status: 'streaming', response_time_ms: 5500, response_time_updated_at: '2026-07-17T12:00:06Z', first_byte_time_ms: 2000 })
    expect(await load({ status: 'streaming', response_time_ms: 5000, response_time_updated_at: '2026-07-17T12:00:07Z', first_byte_time_ms: 1500 }))
      .toMatchObject({ response_time_ms: 5500, response_time_updated_at: '2026-07-17T12:00:06Z', first_byte_time_ms: 2000 })
    expect(await load({ status: 'completed', response_time_ms: 5200, response_time_updated_at: '2026-07-17T12:00:07Z', first_byte_time_ms: 1800 }))
      .toMatchObject({ status: 'completed', response_time_ms: 5200, response_time_updated_at: '2026-07-17T12:00:07Z', first_byte_time_ms: 2000 })
  })

  it('preserves resolved metrics and client facts but clears stale final-provider facts', async () => {
    const zeros = {
      input_tokens: 0, effective_input_tokens: 0, output_tokens: 0, total_tokens: 0, cache_read_input_tokens: 0,
      cache_creation_input_tokens: 0, cost: 0, actual_cost: 0, response_time_ms: null, first_byte_time_ms: null,
      is_stream: false, upstream_is_stream: false, client_requested_stream: false, client_is_stream: false,
    }
    const { load, currentRecords } = adminList()
    await load(zeros)
    const resolved = {
      input_tokens: 1138, effective_input_tokens: 1138, output_tokens: 244, total_tokens: 81126, cache_read_input_tokens: 79744,
      cache_creation_input_tokens: 17, cost: 0.052882, actual_cost: 0.052882, response_time_ms: 5570, first_byte_time_ms: 1600,
      is_stream: true, upstream_is_stream: true, client_requested_stream: true, client_is_stream: true,
      api_format: 'openai:responses', has_retry: true, request_type: 'compact', requested_reasoning_effort: 'xhigh',
    }
    Object.assign(currentRecords.value[0], resolved, {
      target_model: 'gpt-5.5', reasoning_effort: 'max', service_tier: 'priority', actual_service_tier: 'default',
    })

    expect(await load({ ...zeros, has_retry: false, request_type: null, requested_reasoning_effort: null })).toMatchObject({
      ...resolved, target_model: null, reasoning_effort: null, service_tier: null, actual_service_tier: null,
    })
  })

  it('lets finalized list metrics replace larger detail estimates', async () => {
    const { load } = adminList()
    await load({ input_tokens: 1200, output_tokens: 300, cost: 0.09 })
    expect(await load({ input_tokens: 1100, output_tokens: 250, cost: 0.07 })).toMatchObject({ input_tokens: 1100, output_tokens: 250, cost: 0.07 })
  })

  it('preserves billing snapshots across sparse refreshes but accepts newer zero or unavailable amounts', async () => {
    const { load } = adminList()
    const group = { billing_multiplier: 2, billing_cost: 0.02, routing_group_id: 'group-1', routing_group_name: '历史分组' }
    await load({ updated_at: '2026-05-01T00:00:02Z', ...group })
    expect(await load({ updated_at: '2026-05-01T00:00:03Z' })).toMatchObject(group)
    expect(await load({ updated_at: '2026-05-01T00:00:01Z', billing_multiplier: 0, billing_cost: 0, routing_group_name: '过时分组' })).toMatchObject(group)
    expect(await load({ updated_at: '2026-05-01T00:00:04Z', billing_multiplier: 0, billing_cost: 0 })).toMatchObject({ cost: 0.01, billing_multiplier: 0, billing_cost: 0 })
    expect(await load({ updated_at: '2026-05-01T00:00:05Z', billing_multiplier: null, billing_cost: null })).toMatchObject({ billing_multiplier: 0, billing_cost: null })
    expect(resolveUsageBilling(await load({ updated_at: '2026-05-01T00:00:06Z', cost: 0.02, billing_multiplier: 2 }))).toEqual({ multiplier: 2, cost: null })
  })

  it('recalculates a group cost when the amount is omitted and resets it for a changed group', async () => {
    const { load } = adminList()
    await load({ status: 'pending', cost: 0, routing_group_id: 'g1', billing_multiplier: 2, billing_cost: 0 })
    expect(resolveUsageBilling(await load({ cost: 3, routing_group_id: 'g1', billing_multiplier: 2 }))).toEqual({ cost: 6, multiplier: 2 })
    await load({ cost: 3, routing_group_id: 'g1', billing_multiplier: 2, billing_cost: 5.99999999 })
    // A sparse zero that the base-cost merge rejects must not erase the captured amount.
    expect((await load({ cost: 0, routing_group_id: 'g1' })).billing_cost).toBe(5.99999999)
    const moved = await load({ cost: 3, routing_group_id: 'g2' })
    expect(resolveUsageBilling(moved)).toEqual({ cost: null, multiplier: 1 })
    expect(moved.billing_cost).toBeNull()
  })
})

describe('useUsageData admin totals', () => {
  it('replaces an estimated total with the exact one and keeps it across later estimated pages', async () => {
    const { load, totalRecords } = adminList()
    api.getAllUsageRecordTotal.mockResolvedValueOnce(8650)
    await load({}, { total: 21, total_is_estimated: true })
    expect(api.getAllUsageRecords).toHaveBeenCalledWith(expect.objectContaining({ include_total: false }))
    await flush()
    expect(api.getAllUsageRecordTotal).toHaveBeenCalledWith(expect.objectContaining({ preset: 'today', tz_offset_minutes: 0 }))
    expect(totalRecords.value).toBe(8650)

    let resolveExact!: (total: number) => void
    api.getAllUsageRecordTotal.mockReturnValueOnce(new Promise<number>((resolve) => { resolveExact = resolve }))
    await load({ id: 'usage-2' }, { total: 41, total_is_estimated: true, offset: 20 }, 2)
    expect(totalRecords.value).toBe(8650)
    resolveExact(8651)
    await flush()
    expect(totalRecords.value).toBe(8651)
  })
})

describe('useUsageData stats', () => {
  it('keeps admin records and loads every breakdown when one of them fails', async () => {
    const { load, loadStats, currentRecords, modelStats, providerStats, apiFormatStats, availableModels, availableProviders } = adminList()
    await load({})
    api.getUsageByModel.mockRejectedValueOnce({ response: { status: 500 } })
    api.getUsageByProvider.mockResolvedValueOnce(['OpenAI', 'Unknown', 'unknow', 'pending'].map(provider => ({ provider, request_count: 1 })))
    api.getUsageByApiFormat.mockResolvedValueOnce([{ api_format: 'openai:chat', request_count: 3 }])

    expect(await loadStats(range)).toBe(true)
    expect([currentRecords.value.length, modelStats.value.length, apiFormatStats.value.length, availableModels.value.length]).toEqual([1, 0, 1, 0])
    expect([providerStats.value.map(item => item.provider), availableProviders.value]).toEqual([['OpenAI'], ['OpenAI']])
  })

  it('forwards user filters to the server and keeps websocket/audio metadata on merge', async () => {
    const { loadRecords, currentRecords } = useUsageData({ isAdminPage: ref(false) })
    const userPage = (overrides: Partial<UsageRecord>) => ({ records: [record({ id: 'ws-1', is_stream: true, ...overrides })], pagination: { total: 1 } })
    api.getUsage.mockResolvedValueOnce(userPage({
      status: 'streaming', is_websocket: true, websocket_transport: 'realtime', usage_available: true,
      usage_pricing_available: false, input_audio_tokens: 120, output_audio_tokens: 45,
    }))
    await loadRecords({ page: 1, pageSize: 20 }, { status: 'websocket', api_format: 'openai:realtime', model: 'ignored' }, range)
    expect(api.getUsage).toHaveBeenCalledWith({ limit: 20, offset: 0, ...range, status: 'websocket', api_format: 'openai:realtime' })

    api.getUsage.mockResolvedValueOnce(userPage({ is_websocket: false, usage_available: false, input_audio_tokens: 0, output_audio_tokens: 80 }))
    await loadRecords({ page: 1, pageSize: 20 }, { status: 'websocket' }, range)
    expect(currentRecords.value[0]).toMatchObject({
      status: 'completed', is_websocket: true, websocket_transport: 'realtime', usage_available: false,
      usage_pricing_available: false, input_audio_tokens: 120, output_audio_tokens: 80,
    })
  })

  it('loads user records and filter options together with the summary', async () => {
    const { loadStats, currentRecords, totalRecords, availableModels, availableProviders, modelStats } = useUsageData({ isAdminPage: ref(false) })
    api.getUsage.mockResolvedValueOnce({
      summary_by_model: [{ model: 'gpt-5', requests: 2 }],
      records: [record({ id: 'a', model: 'b-model', provider: 'pending' }), record({ id: 'b', model: 'a-model', provider: 'OpenAI' })],
    })
    expect(await loadStats(range)).toBe(false)
    expect([modelStats.value.length, currentRecords.value.length, totalRecords.value]).toEqual([1, 2, 2])
    expect(availableModels.value).toEqual(['a-model', 'b-model'])
    expect(availableProviders.value).toEqual(['OpenAI'])
  })
})
