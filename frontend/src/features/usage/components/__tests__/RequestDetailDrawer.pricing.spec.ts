import { afterEach, describe, expect, it, vi } from 'vitest'
import { nextTick, ref } from 'vue'
import type { RequestDetail } from '@/api/dashboard'
import { buildRequestDetail, openRequestDetailDrawer } from './RequestDetailDrawer.fixtures'

const apiMocks = vi.hoisted(() => ({ getRequestDetail: vi.fn() }))

vi.mock('@/api/dashboard', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/api/dashboard')>()
  return { ...actual, dashboardApi: { ...actual.dashboardApi, getRequestDetail: apiMocks.getRequestDetail } }
})

afterEach(() => {
  apiMocks.getRequestDetail.mockReset()
})

const CYBER_ERROR = 'This content was flagged for possible cybersecurity risk. https://chatgpt.com/cyber'
const text = () => document.body.textContent ?? ''
const query = (selector: string) => document.body.querySelector(selector)
const badge = (key: string) => query(`[data-request-detail-model-badge="${key}"]`)
const tierFacts = (cell: 'dt' | 'dd') => [...document.body.querySelectorAll(`[data-testid="service-tier-facts"] ${cell}`)]
  .map(node => node.textContent?.trim())

function embeddingDetail(overrides: Partial<RequestDetail> = {}): RequestDetail {
  return buildRequestDetail({
    id: 'usage-embedding-1',
    request_id: 'req-embedding-1',
    model: 'embedding-model',
    request_type: 'embedding',
    tokens: { input: 100, output: 0, total: 100 },
    cost: { input: 0.00001, output: 0, total: 0.00001 },
    settlement: {
      settlement_snapshot: {
        pricing_snapshot: {
          pricing_source: 'global_default',
          tiered_pricing: { tiers: [{ up_to: null, input_price_per_1m: 0.1 }] },
        },
      },
    },
    ...overrides,
  })
}

async function open(detail: RequestDetail, summary?: Parameters<typeof openRequestDetailDrawer>[1]) {
  apiMocks.getRequestDetail.mockResolvedValue(detail)
  return openRequestDetailDrawer(detail.id, summary)
}

describe('RequestDetailDrawer settlement pricing', () => {
  it('shows end-to-end latency while keeping output TPS scoped to candidate timing', async () => {
    await open(embeddingDetail({
      tokens: { input: 100, output: 50, total: 150 },
      input_tokens: 100,
      output_tokens: 50,
      total_tokens: 150,
      is_stream: true,
      upstream_is_stream: true,
      response_time_ms: 626,
      first_byte_time_ms: 100,
      end_to_end_time_ms: 10_626,
      end_to_end_first_byte_time_ms: 10_120,
    }))
    await vi.waitFor(() => {
      expect(text()).toContain('10.12s / 10.63s')
      expect(text()).toContain('95.1tps')
    })
    expect(text()).not.toContain('98.8tps')
  })

  it('renders an input-only embedding tier without treating the missing output price as zero', async () => {
    await open(embeddingDetail())
    await vi.waitFor(() => {
      expect(text()).toContain('输入 $0.1/M')
      expect(text()).toContain('输出 -')
    })
    expect(text()).not.toContain('输出 $0/M')
  })

  it('shows Fast pricing as the base token cost multiplied by the Fast tier', async () => {
    await open(embeddingDetail({
      id: 'usage-fast-tier-1',
      service_tier: 'fast',
      tokens: { input: 1116, output: 3028, total: 4144 },
      input_tokens: 1116,
      output_tokens: 3028,
      cache_read_input_tokens: 205568,
      input_cost: 0.01395,
      output_cost: 0.2271,
      cache_creation_cost: 0,
      cache_read_cost: 0.25696,
      cost: { input: 0.01395, output: 0.2271, total: 0.49801 },
      settlement: {
        settlement_snapshot: {
          pricing_snapshot: {
            billing_processing_tier: 'fast',
            processing_tier_price_multiplier: 2.5,
            tiered_pricing: {
              tiers: [{
                up_to: null,
                input_price_per_1m: 12.5,
                output_price_per_1m: 75,
                cache_creation_price_per_1m: 15.625,
                cache_read_price_per_1m: 1.25,
                cache_ttl_pricing: [
                  { ttl_minutes: 5, cache_creation_price_per_1m: 15.625 },
                  { ttl_minutes: 60, cache_creation_price_per_1m: 31.25 },
                ],
              }],
            },
          },
        },
        billing_snapshot: { resolved_dimensions: { cache_ttl_minutes: 30 } },
      },
    }))
    await vi.waitFor(() => {
      for (const fragment of ['$0.199204 × 2.5 (Fast 层级)', '输入 $5/M', '输出 $30/M', '缓存创建 $6.25/M', '缓存读取 $0.5/M']) {
        expect(text()).toContain(fragment)
      }
    })
    expect(text()).not.toContain('缓存创建(30min)')
    expect(query('[data-testid="service-tier-facts"]')).toBeNull()
  })

  it('shows the compact request badge in the model header', async () => {
    await open(embeddingDetail({ request_type: 'compact' }))
    await vi.waitFor(() => expect(badge('compact')?.textContent?.trim()).toBe('会话压缩'))
  })

  it.each([
    { tier: 'priority', label: 'Fast', badgeKey: 'fast' },
    { tier: 'ultrafast', label: 'ultrafast', badgeKey: 'service-tier' },
    { tier: 'future-tier', label: 'future-tier', badgeKey: 'service-tier' },
  ])('shows mapping, response model, reasoning, $tier, and Cyber together in the model header', async ({ tier, label, badgeKey }) => {
    await open(embeddingDetail({
      model: 'gpt-5',
      target_model: 'gpt-5.1',
      response_model: 'gpt-5.2',
      requested_reasoning_effort: 'xhigh',
      reasoning_effort: 'max',
      service_tier: tier,
      // A response-side tier must not be used for the Fast badge or billing.
      actual_service_tier: 'default',
      status: 'failed',
      status_code: 400,
      error_message: CYBER_ERROR,
      response_body: { error: { type: 'invalid_request', message: 'This content was flagged for possible cybersecurity risk.', code: 400 } },
    }))
    await vi.waitFor(() => {
      const modelRow = query('[data-request-detail-model-layout="inline"]')?.firstElementChild
      expect(modelRow?.classList.contains('flex-wrap')).toBe(true)
      expect(modelRow?.textContent).toContain('gpt-5')
      expect(modelRow?.querySelector('[data-usage-model-mapping]')?.textContent).toContain('gpt-5.1')
      expect(modelRow?.querySelector('[data-usage-model-response]')?.textContent).toContain('gpt-5.2')
      expect(modelRow?.querySelector('[data-request-detail-model-badge="reasoning"]')?.textContent).toContain('xhigh -> max')
      expect(modelRow?.querySelector(`[data-request-detail-model-badge="${badgeKey}"]`)?.textContent?.trim()).toBe(label)
      expect(modelRow?.querySelector('[data-request-detail-model-badge="cyber"]')?.textContent).toContain('Cyber')
      expect(query('[data-request-detail-model-badges-row]')).toBeNull()
      expect(tierFacts('dt')).toEqual(['上游请求层级', '计费层级'])
      expect(tierFacts('dd')).toEqual([label, label])
    })
  })

  it('keeps summary facts stable while sparse lightweight detail loads', async () => {
    let resolveDetail!: (value: RequestDetail) => void
    apiMocks.getRequestDetail.mockReturnValue(new Promise<RequestDetail>((resolve) => { resolveDetail = resolve }))
    await openRequestDetailDrawer('usage-cyber-summary', {
      id: 'usage-cyber-summary',
      model: 'gpt-5',
      target_model: 'gpt-5.1',
      requested_reasoning_effort: 'xhigh',
      reasoning_effort: 'max',
      service_tier: 'priority',
      error_message: CYBER_ERROR,
    })
    expect(badge('cyber')?.textContent).toContain('Cyber')
    expect(badge('fast')?.textContent).toContain('Fast')

    resolveDetail(embeddingDetail({
      id: 'usage-cyber-summary',
      request_id: 'usage-cyber-summary',
      model: 'gpt-5',
      // Lightweight detail can legitimately omit these final-provider facts.
      target_model: null,
      requested_reasoning_effort: null,
      reasoning_effort: null,
      service_tier: null,
      status: 'failed',
      status_code: 400,
      error_message: 'execution runtime stream returned non-success status 400',
    }))
    await vi.waitFor(() => {
      expect(badge('cyber')?.textContent).toContain('Cyber')
      expect(query('[data-usage-model-mapping]')?.textContent).toContain('gpt-5.1')
      expect(badge('reasoning')?.textContent).toContain('xhigh -> max')
      expect(badge('fast')?.textContent).toContain('Fast')
      expect(tierFacts('dd')).toEqual(['Fast', 'Fast'])
    })
    expect(apiMocks.getRequestDetail).toHaveBeenCalledTimes(1)
  })

  it('clears a stale summary Cyber badge when newer detail completed successfully', async () => {
    await open(embeddingDetail({ id: 'usage-cyber-recovered', model: 'gpt-5', updated_at: '2026-07-17T00:00:02Z' }), {
      id: 'usage-cyber-recovered',
      model: 'gpt-5',
      status: 'failed',
      status_code: 400,
      error_message: CYBER_ERROR,
      updated_at: '2026-07-17T00:00:01Z',
    })
    await vi.waitFor(() => {
      expect(apiMocks.getRequestDetail).toHaveBeenCalledTimes(1)
      expect(badge('cyber')).toBeNull()
    })
  })

  it('uses populated detail fallbacks without overriding a populated summary tier', async () => {
    await open(embeddingDetail({
      id: 'usage-standard-summary',
      model: 'gpt-5',
      target_model: 'gpt-5.1',
      requested_reasoning_effort: 'xhigh',
      reasoning_effort: 'max',
      // The non-empty summary tier remains authoritative over this stale fact.
      service_tier: 'priority',
    }), {
      id: 'usage-standard-summary',
      model: 'gpt-5',
      target_model: null,
      model_version: null,
      requested_reasoning_effort: 'xhigh',
      reasoning_effort: null,
      service_tier: 'default',
    })
    await vi.waitFor(() => {
      expect(query('[data-usage-model-mapping]')?.textContent?.trim()).toBe('映射模型gpt-5.1')
      expect(badge('reasoning')?.textContent?.trim()).toBe('xhigh -> max')
      expect(badge('fast')).toBeNull()
      expect(tierFacts('dd')).toEqual(['default', 'default'])
    })
  })

  it('does not use legacy model_version as a response-model fallback', async () => {
    await open(embeddingDetail({ id: 'usage-version-summary', model: 'gpt-5', target_model: null, model_version: 'gpt-5.1-2026-07-17' } as Partial<RequestDetail>), {
      id: 'usage-version-summary',
      model: 'gpt-5',
      target_model: null,
      model_version: null,
    })
    await vi.waitFor(() => expect(query('[data-request-detail-model-display]')?.textContent).toContain('gpt-5'))
    expect(query('[data-usage-model-response]')).toBeNull()
    expect(query('[data-usage-model-mapping]')).toBeNull()
  })

  it('shows the Gemini thinkingConfig reasoning effort in the model header', async () => {
    await open(embeddingDetail({ model: 'gemini-3.8-flash', request_type: 'chat', requested_reasoning_effort: 'xhigh', reasoning_effort: 'high' }))
    await vi.waitFor(() => {
      expect(query('[data-request-detail-model-display]')?.textContent).toContain('gemini-3.8-flash')
      expect(badge('reasoning')?.textContent?.trim()).toBe('xhigh -> high')
    })
  })

  it('lets a newer final-provider summary clear facts cached from an earlier candidate', async () => {
    const facts = { model: 'gpt-5', target_model: 'gpt-5.1', requested_reasoning_effort: 'xhigh', reasoning_effort: 'max', service_tier: 'priority', status: 'streaming', updated_at: '2026-07-17T00:00:01Z' }
    const summaryRecord = ref<Record<string, unknown>>({ id: 'usage-final-candidate', ...facts })
    await open(embeddingDetail({ id: 'usage-final-candidate', ...facts }), summaryRecord)
    await vi.waitFor(() => expect(badge('fast')).not.toBeNull())

    summaryRecord.value = { ...summaryRecord.value, target_model: null, reasoning_effort: null, service_tier: null, updated_at: '2026-07-17T00:00:02Z' }
    await nextTick()

    expect(query('[data-usage-model-mapping]')).toBeNull()
    expect(badge('reasoning')?.textContent?.trim()).toBe('xhigh')
    expect(badge('fast')).toBeNull()
    expect(tierFacts('dd')).not.toContain('Fast')
  })
})
