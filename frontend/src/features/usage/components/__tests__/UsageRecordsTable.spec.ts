import { afterEach, describe, expect, it, vi } from 'vitest'
import { defineComponent, h, nextTick } from 'vue'
import { mountComponent } from '@/tests/helpers/mount'
import UsageRecordsTable from '../UsageRecordsTable.vue'
import type { UsageRecord } from '../../types'

vi.mock('@/components/ui', async () => {
  const { createUiStubs, passthroughStub } = await import('@/tests/helpers/uiStubs')
  return createUiStubs({
    Select: passthroughStub('div', 'SelectStub'),
    SelectTrigger: passthroughStub('div', 'SelectTriggerStub'),
    SelectValue: passthroughStub('span', 'SelectValueStub'),
    SelectContent: passthroughStub('div', 'SelectContentStub'),
    SelectItem: passthroughStub('div', 'SelectItemStub'),
  })
})
vi.mock('@/components/common', async () => {
  const { passthroughStub } = await import('@/tests/helpers/uiStubs')
  return { MultiSelect: passthroughStub('div', 'MultiSelectStub'), TimeRangePicker: passthroughStub('div', 'TimeRangePickerStub') }
})
vi.mock('lucide-vue-next', async () => (await import('@/tests/helpers/uiStubs')).createIconStubs([
  'ArrowRight', 'RefreshCcw', 'EyeOff', 'Search', 'Shuffle', 'Ban', 'ShieldCheck', 'ChevronDown', 'Check',
]))
vi.mock('../ElapsedTimeText.vue', () => ({ default: defineComponent({ setup: () => () => h('span', 'elapsed') }) }))
vi.mock('../ServerUserSelector.vue', () => ({ default: defineComponent({ setup: () => () => h('div', 'user selector') }) }))

const CYBER = 'This content was flagged for possible cybersecurity risk. https://chatgpt.com/cyber'

function record(overrides: Partial<UsageRecord> = {}): UsageRecord {
  return {
    id: 'usage-1',
    model: 'gpt-5',
    input_tokens: 100,
    output_tokens: 50,
    total_tokens: 150,
    cost: 0.01,
    response_time_ms: 1000,
    first_byte_time_ms: 500,
    is_stream: true,
    upstream_is_stream: true,
    status: 'completed',
    created_at: '2026-05-06T12:00:00Z',
    ...overrides,
  }
}

function mountTable(overrides: Partial<UsageRecord> = {}, props: Record<string, unknown> = {}) {
  return mountComponent(UsageRecordsTable, {
    props: {
      records: [record(overrides)],
      isAdmin: true,
      showActualCost: false,
      timeRange: { preset: 'today', tz_offset_minutes: 0 },
      filters: { search: '', user_id: '__all__', model: '__all__', provider: '__all__', api_format: '__all__', status: '__all__', client_family: '__all__' },
      availableUsers: [],
      availableModels: [],
      availableProviders: [],
      availableClientFamilies: [],
      currentPage: 1,
      pageSize: 20,
      totalRecords: 1,
      autoRefresh: false,
      hideUnknownRecords: false,
      ...props,
    },
  }).root
}

const texts = (root: HTMLElement, selector: string) => [...root.querySelectorAll<HTMLElement>(selector)].map(element => element.textContent?.trim())
const titles = (root: HTMLElement) => [...root.querySelectorAll<HTMLElement>('[title]')].map(element => element.title)
const performanceCell = (root: HTMLElement) => root.querySelector<HTMLElement>('tbody td:last-child')!
const performanceTitle = (lines: string[]) => ['端到端首字', '端到端总耗时', '成功候选首字', '成功候选耗时', '生成耗时', '输出速度']
  .map((label, index) => `${label}: ${lines[index]}`).join('\n')

afterEach(() => {
  vi.useRealTimers()
})

describe('UsageRecordsTable costs and providers (desktop and mobile)', () => {
  it.each([
    [{ routing_group_name: '生产策略', routing_group_id: 'group-1', provider_key_name: '供应商 Key' }, '生产策略', '上游 A · 供应商 Key'],
    [{ routing_group_name: ' ', routing_group_id: 'group-history' }, 'group-history', '上游 A · -'],
    [{}, '未记录分组', '上游 A · -'],
  ])('shows the routing group then the provider Key, never the user API Key', (group, expectedGroup, expectedKey) => {
    const root = mountTable({ ...group, provider: '上游 A', api_key: { id: 'user-key', name: '用户 API Key', display: 'sk-user' } })
    expect(texts(root, '[data-usage-provider="routing-group"]')).toEqual([expectedGroup, expectedGroup])
    expect(texts(root, '[data-usage-provider="provider-key"]')).toEqual([expectedKey, expectedKey])
  })

  it.each([
    [0, '$0.00'], [1, '$10.00'], [0.5, '$5.00'], [2, '$20.00'], [undefined, '$3.00'],
  ])('shows the customer charge for multiplier %s, including legacy charges', (multiplier, expected) => {
    const root = mountTable({ cost: 10, actual_cost: 3, rate_multiplier: 0.3, billing_multiplier: multiplier }, { isAdmin: false })
    expect(texts(root, '[data-usage-cost="routing-group"]')).toEqual([expected, expected])
    expect(root.querySelector('[data-usage-cost="routing-group"]')?.getAttribute('title')).toBe('实际扣费')
    expect(texts(root, '[data-usage-cost="base"]')).toEqual(['$10.00', '$10.00'])
    expect(root.querySelector('[data-usage-cost="provider-key"]')).toBeNull()
    expect(root.querySelector('[data-usage-provider]')).toBeNull()
  })

  it.each([
    [19.99, ['$19.99', '$19.99']],
    [null, []],
  ])('keeps the admin provider Key cost independent of the captured charge %s', (billingCost, expectedCharge) => {
    const root = mountTable({ cost: 10, actual_cost: 3, rate_multiplier: 0.3, billing_multiplier: 2, billing_cost: billingCost }, { showActualCost: true })
    expect(texts(root, '[data-usage-cost="routing-group"]')).toEqual(expectedCharge)
    expect(texts(root, '[data-usage-cost="provider-key"]')).toEqual(['$3.00', '$3.00'])
    expect(root.querySelector<HTMLElement>('[data-usage-cost="provider-key"]')?.title).toContain('提供商 Key 成本')
  })

  it.each([
    ['usage_available', '[data-usage-unavailable="cost"]'],
    ['usage_pricing_available', '[data-usage-unpriced="cost"]'],
  ] as const)('hides all numeric costs when %s is false', (field, placeholder) => {
    const root = mountTable({ [field]: false, actual_cost: 3, rate_multiplier: 0.3, billing_cost: 0.02 }, { showActualCost: true })
    expect(root.querySelector('[data-usage-cost]')).toBeNull()
    expect(root.querySelectorAll(placeholder)).toHaveLength(2)
  })
})

describe('UsageRecordsTable latency and status', () => {
  it('shows end-to-end latency with output TPS in both roles', () => {
    for (const isAdmin of [true, false]) {
      const root = mountTable({}, { isAdmin })
      expect(performanceCell(root).textContent).toContain('0.50s / 1.00s')
      expect(texts(root, '.text-muted-foreground')).toContain('100 tps')
      expect(titles(root)).toContain(performanceTitle(['0.50s', '1.00s', '0.50s', '1.00s', '0.50s', '100 tokens/s']))
    }
  })

  it.each([
    ['scopes TPS to the successful candidate', { response_time_ms: 626, first_byte_time_ms: 100, end_to_end_time_ms: 10_626, end_to_end_first_byte_time_ms: 10_120 }, '95.1 tps', ['10.12s', '10.63s', '0.10s', '0.63s', '0.53s', '95.1 tokens/s']],
    ['falls back without candidate timing', { response_time_ms: null, first_byte_time_ms: null, end_to_end_time_ms: 10_626, end_to_end_first_byte_time_ms: 10_120 }, '-', ['10.12s', '10.63s', '-', '-', '-', '-']],
    ['shows a placeholder without a rate', { output_tokens: 0 }, '-', ['0.50s', '1.00s', '0.50s', '1.00s', '0.50s', '-']],
  ])('%s', (_, overrides, rate, titleLines) => {
    const root = mountTable(overrides)
    expect(performanceCell(root).textContent).toContain(titleLines.slice(0, 2).join(' / '))
    expect(texts(performanceCell(root), '.text-muted-foreground')).toContain(rate)
    expect(titles(root)).toContain(performanceTitle(titleLines))
  })

  it.each([
    ['streaming', 500, '0.50s / elapsed'],
    ['pending', null, '- / elapsed'],
  ] as const)('shows first byte and a live total while %s', (status, firstByte, expected) => {
    const root = mountTable({ status, response_time_ms: null, first_byte_time_ms: firstByte })
    expect(performanceCell(root).textContent?.replace(/\s+/g, ' ')).toContain(expected)
    expect(performanceCell(root).textContent).not.toContain('tps')
  })

  it.each([
    ['failed image progress', { image_progress: { phase: 'failed' } }],
    ['an HTTP error code', { status_code: 524, error_message: 'error code: 524' }],
  ])('shows failed instead of waiting for an active row with %s', (_, overrides) => {
    const root = mountTable({ status: 'pending', response_time_ms: null, first_byte_time_ms: null, ...overrides })
    expect(root.textContent).toContain('失败')
    expect(root.textContent).not.toContain('等待中')
  })
})

describe('UsageRecordsTable model facts', () => {
  it.each([
    [{ requested_reasoning_effort: 'high', reasoning_effort: 'high' }, 'reasoning', 'high'],
    [{ requested_reasoning_effort: 'xhigh', reasoning_effort: 'high' }, 'reasoning', 'xhigh -> high'],
    [{ requested_reasoning_effort: null, reasoning_effort: 'none' }, 'reasoning', 'none'],
    [{ status: 'pending' as const, requested_reasoning_effort: 'max', reasoning_effort: null }, 'reasoning', 'max'],
    [{ status: 'pending' as const, request_type: 'compact' }, 'compact', '会话压缩'],
  ])('shows the model badge for %o', (overrides, key, expected) => {
    const badge = mountTable(overrides).querySelector<HTMLElement>(`[data-usage-model-badge="${key}"]`)
    expect(badge?.textContent?.trim()).toBe(expected)
    expect(badge?.title).toBe(key === 'reasoning' ? `Reasoning: ${expected}` : expected)
  })

  it('shows mapping and response models as labelled facts next to inline badges', () => {
    const root = mountTable({
      target_model: 'gpt-5.1',
      response_model: 'gpt-5.2',
      requested_reasoning_effort: 'xhigh',
      reasoning_effort: 'max',
      service_tier: 'priority',
      actual_service_tier: 'default',
      status: 'failed',
      status_code: 400,
      error_message: CYBER,
    })
    const modelRow = root.querySelector('[data-usage-model-layout="inline"]')?.firstElementChild
    expect(modelRow?.querySelector('[data-usage-model-mapping]')?.textContent).toContain('映射模型gpt-5.1')
    expect(modelRow?.querySelector('[data-usage-model-response]')?.textContent).toContain('响应模型gpt-5.2')
    expect(modelRow?.querySelector('[data-usage-model-badge="reasoning"]')?.className).toContain('border-primary/30 bg-primary/5 text-primary')
    const fast = modelRow?.querySelector<HTMLElement>('[data-usage-model-badge="fast"]')
    expect(fast?.getAttribute('variant')).toBe('outline-transparent')
    expect(fast?.classList.contains('text-blue-500')).toBe(true)
    const cyber = modelRow?.querySelector<HTMLElement>('[data-usage-model-badge="cyber"]')
    expect(cyber?.textContent?.trim()).toBe('Cyber')
    expect(cyber?.title).toBe('上游 Cyber Policy 拒绝')
    expect(cyber?.classList.contains('text-rose-500')).toBe(true)
  })

  it.each([
    ['without a mapping arrow or model_version', { response_model: 'gpt-5.1', model_version: 'legacy-version' }, true],
    ['hidden when it matches the request model', { response_model: 'gpt-5' }, false],
  ])('shows a response model %s', (_, overrides, shown) => {
    const root = mountTable({ target_model: null, ...overrides })
    expect(root.querySelector('[data-usage-model-mapping]')).toBeNull()
    expect(!!root.querySelector('[data-usage-model-response]')).toBe(shown)
    expect(root.textContent).not.toContain('legacy-version')
    expect(root.textContent).not.toContain('->')
  })

  it('stacks three model badges even without a model mapping', () => {
    const stacked = mountTable({ reasoning_effort: 'xhigh', service_tier: 'priority', status: 'failed', error_message: CYBER })
      .querySelector('[data-usage-model-layout="stacked"]')
    for (const text of ['gpt-5', 'xhigh', 'Fast', 'Cyber']) expect(stacked?.textContent).toContain(text)
  })

  it.each(['priority', 'fast', ' Priority ', 'FAST', 'ultrafast', 'flex', ' UltraFast '])(
    'shows the final provider request tier %s regardless of the response tier',
    (tier) => {
      const label = ['priority', 'fast'].includes(tier.trim().toLowerCase()) ? 'Fast' : tier.trim()
      for (const status of ['pending', 'streaming', 'completed'] as const) {
        const badge = mountTable({ service_tier: tier, actual_service_tier: 'default', status })
          .querySelector<HTMLElement>(`[data-usage-model-badge="${label === 'Fast' ? 'fast' : 'service-tier'}"]`)
        expect(badge?.textContent?.trim()).toBe(label)
        expect(badge?.title).toBe(`上游请求档位：${label}\n计费档位：${label}`)
        expect(badge?.getAttribute('aria-label')).toBe(`上游请求档位：${label}，计费档位：${label}`)
      }
    },
  )

  it.each([
    ...['auto', 'default', 'standard', ' DEFAULT ', '', null].map(tier => [tier, 'ultrafast']),
    ['default', 'priority'],
    [null, 'priority'],
  ])('shows no tier badge for request tier %s (response %s)', (tier, responseTier) => {
    const root = mountTable({ service_tier: tier, actual_service_tier: responseTier })
    expect(root.querySelector('[data-usage-model-badge="service-tier"], [data-usage-model-badge="fast"]')).toBeNull()
  })
})

describe('UsageRecordsTable markers and controls', () => {
  it.each([
    [{ has_fallback: true, has_retry: true }, ['fallback', 'retry']],
    [{ has_skipped_candidate: true, skipped_candidate_reasons: ['key_rpm_exhausted'] }, ['skipped-candidate']],
    // A real failover is more informative than the grey skipped-candidate marker.
    [{ has_fallback: true, has_skipped_candidate: true }, ['fallback']],
    [{ has_skipped_candidate: false, chat_pii_redaction: false }, []],
  ])('shows attempt markers for %o', (overrides, expected) => {
    const root = mountTable(overrides)
    expect([...root.querySelectorAll('table [data-usage-attempt-marker]')].map(marker => marker.getAttribute('data-usage-attempt-marker'))).toEqual(expected)
    // A skipped candidate was never sent upstream, so there is no upstream error to look for.
    const skippedTitle = root.querySelector('[data-usage-attempt-marker="skipped-candidate"]')?.getAttribute('title')
    if (skippedTitle) for (const text of ['调度阶段被跳过', '不会有上游报错', '密钥本分钟请求数已达上限']) expect(skippedTitle).toContain(text)
  })

  it.each([true, false])('shows the PII redaction marker in both layouts (admin: %s)', (isAdmin) => {
    const markers = [...mountTable({ chat_pii_redaction: true }, { isAdmin }).querySelectorAll('[data-usage-attempt-marker="pii-redaction"]')]
    expect(markers).toHaveLength(2)
    expect(markers.every(marker => marker.getAttribute('aria-label') === '触发敏感信息保护')).toBe(true)
    expect(markers[0].getAttribute('title')).toContain('上游')
  })

  it('offers embedding API formats in the filter and emits the hide-unknown toggle', () => {
    const onHide = vi.fn()
    const root = mountTable({}, { 'onUpdate:hideUnknownRecords': onHide })
    expect(root.textContent).toContain('OpenAI Embedding')
    expect(root.textContent).toContain('Gemini Embedding')
    root.querySelector<HTMLElement>('[data-usage-hide-unknown-toggle]')!.click()
    expect(onHide).toHaveBeenCalledWith(true)
  })

  it('debounces search updates', async () => {
    vi.useFakeTimers()
    const onFilter = vi.fn()
    const input = mountTable({}, { onFilter }).querySelector<HTMLInputElement>('#usage-records-search')!
    for (const value of ['a', 'ab', 'abc']) {
      input.value = value
      input.dispatchEvent(new Event('input'))
    }
    await nextTick()
    await vi.advanceTimersByTimeAsync(299)
    expect(onFilter).not.toHaveBeenCalled()
    await vi.advanceTimersByTimeAsync(1)
    expect(onFilter).toHaveBeenCalledExactlyOnceWith('search', 'abc')
  })
})
