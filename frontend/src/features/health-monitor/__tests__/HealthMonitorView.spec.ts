import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createApp, defineComponent, h, nextTick, type App } from 'vue'
import { createMemoryHistory, createRouter, type Router } from 'vue-router'
import HealthMonitorView from '../HealthMonitorView.vue'
import type {
  AdminHealthObject, HealthMeta, HealthSummaryV2, PublicHealthObject,
} from '@/api/endpoints/health-v2'
import { getI18nLocale, setI18nLocale } from '@/i18n'

const api = vi.hoisted(() => ({
  getAdminHealthSummary: vi.fn(), getAdminHealthObjects: vi.fn(), getAdminHealthObject: vi.fn(),
  getPublicHealthSummaryV2: vi.fn(), getPublicHealthObjects: vi.fn(), getPublicHealthObject: vi.fn(),
  getUserHealthSummary: vi.fn(), getUserHealthObjects: vi.fn(), getUserHealthObject: vi.fn(),
  getHealthPublication: vi.fn(), saveHealthPublication: vi.fn(),
}))
vi.mock('@/api/endpoints/health-v2', () => api)
vi.mock('@/components/ui/dialog/Dialog.vue', () => ({
  default: defineComponent({
    props: { open: Boolean, title: String },
    setup: (props, { slots }) => () => props.open ? h('section', [h('h2', props.title), slots.default?.()]) : null,
  }),
}))

const ratio = { numerator: 100, denominator: 100, value: 1 }
const meta: HealthMeta = {
  schema_version: 2, metric_version: 'service-health-v2', scope: { kind: 'published', object_kind: 'api_format' },
  range: { from: '2026-09-11T00:00:00Z', to: '2026-09-11T06:00:00Z', timezone: 'UTC', time_basis: 'request_started_at' },
  generated_at: '2026-09-11T06:00:00Z', data_through: '2026-09-11T06:00:00Z', freshness: 'current',
  policy: { version: 'service-health-v2', minimum_samples: 5, healthy_threshold: 0.99, degraded_threshold: 0.95 },
}

function object(name = 'Chat API', overrides: Partial<PublicHealthObject> = {}): PublicHealthObject {
  return {
    id: 'chat',
    kind: 'api_format',
    name,
    status: 'healthy',
    window_status: 'healthy',
    status_basis: 'recent',
    metric_basis: 'requests',
    request_count: 100,
    request_success: ratio,
    service_availability: ratio,
    recent_availability: ratio,
    coverage: {
      status: 'complete',
      sample_status: 'sufficient',
      classified_count: 100,
      excluded_count: 0,
      unknown_failure_count: 0,
      exclusion_policy: 'policy',
    },
    average_latency_ms: 450,
    latency_sample_count: 100,
    average_first_byte_ms: 120,
    first_byte_sample_count: 100,
    last_request_at: null,
    timeline: [],
    ...overrides,
  }
}

function adminObject(
  name = 'OpenAI Chat',
  sourceValue = 'openai:chat',
  overrides: Partial<AdminHealthObject> = {},
): AdminHealthObject {
  return {
    ...object(name),
    source_value: sourceValue,
    attempts: { succeeded_count: 100, failed_count: 0, in_progress_count: 0, cancelled_count: 0, success: ratio },
    ...overrides,
  }
}

function summaryData(overrides: Partial<HealthSummaryV2> = {}): HealthSummaryV2 {
  return {
    status: 'healthy',
    object_count: 40,
    active_object_count: 40,
    idle_object_count: 0,
    healthy_count: 40,
    degraded_count: 0,
    unavailable_count: 0,
    unknown_count: 0,
    requests: object(),
    timeline: [],
    ...overrides,
  }
}

function summary(overrides: Partial<HealthSummaryV2> = {}) {
  return { meta, data: summaryData(overrides) }
}
function page(name = 'Chat API', includeSummary = true) {
  return {
    meta,
    data: {
      items: [object(name)],
      total: 40,
      limit: 25,
      offset: 0,
      ...(includeSummary ? { summary: summaryData() } : {}),
    },
  }
}
function adminPage(items: AdminHealthObject[] = [adminObject()], sum: HealthSummaryV2 = summaryData()) {
  return { meta, data: { items, total: items.length, limit: 25, offset: 0, summary: sum } }
}

const mounted: Array<{ app: App; root: HTMLElement }> = []
async function flush() { for (let i = 0; i < 8; i++) { await Promise.resolve(); await nextTick() } }
async function mountView(
  admin = false,
  publicPage = !admin,
  canManagePublication?: boolean,
): Promise<{ root: HTMLElement; router: Router }> {
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [{ path: '/:pathMatch(.*)*', component: defineComponent({ setup: () => () => h('div') }) }],
  })
  await router.push(admin ? '/admin/health-monitor' : publicPage ? '/status' : '/dashboard/endpoint-status')
  await router.isReady()
  const root = document.createElement('div')
  document.body.appendChild(root)
  const app = createApp(HealthMonitorView, {
    isAdmin: admin,
    publicPage,
    ...(canManagePublication === undefined ? {} : { canManagePublication }),
  })
  app.use(router).mount(root)
  mounted.push({ app, root })
  await flush()
  return { root, router }
}
function button(root: HTMLElement, text: string) {
  return Array.from(root.querySelectorAll('button')).find(button => button.textContent?.includes(text))!
}

beforeEach(() => {
  vi.clearAllMocks()
  api.getAdminHealthSummary.mockResolvedValue(summary())
  api.getPublicHealthSummaryV2.mockResolvedValue(summary())
  api.getAdminHealthObjects.mockResolvedValue(adminPage())
  api.getPublicHealthObjects.mockResolvedValue(page())
  api.getUserHealthSummary.mockResolvedValue(summary())
  api.getUserHealthObjects.mockResolvedValue(page())
  api.getAdminHealthObject.mockResolvedValue({ meta, data: adminObject() })
  api.getPublicHealthObject.mockResolvedValue({ meta, data: object() })
  api.getUserHealthObject.mockResolvedValue({ meta, data: object() })
  api.getHealthPublication.mockResolvedValue({ enabled: false, objects: [] })
})
afterEach(() => { for (const { app, root } of mounted.splice(0)) { app.unmount(); root.remove() } })

describe('independent health monitor', () => {
  it('localizes status labels inside timeline tooltips and fallback errors', async () => {
    const previousLocale = getI18nLocale()
    try {
      setI18nLocale('en-US')
      const response = page()
      response.data.items[0].timeline = [{
        from: meta.range.from,
        to: meta.range.to,
        status: 'degraded',
        service_availability: { numerator: 96, denominator: 100, value: 0.96 },
        unknown_failure_count: 0,
      }]
      api.getPublicHealthObjects.mockResolvedValueOnce(response)
      const { root } = await mountView()
      const bar = root.querySelector('[title*="Degraded"]')
      expect(bar?.getAttribute('title')).toContain('96.00%')
      expect(bar?.getAttribute('title')).not.toContain('96/100')
      api.getPublicHealthObjects.mockRejectedValueOnce(new Error('network unavailable'))
      root.querySelector<HTMLButtonElement>('[aria-label="Refresh health data"]')!.click()
      await flush()
      expect(root.textContent).toContain('Health data is temporarily unavailable. Refresh later.')
    } finally {
      setI18nLocale(previousLocale)
    }
  })

  it('uses embedded summary from /objects in a single request and hides platform traffic volumes for normal users', async () => {
    const redactedObject: PublicHealthObject = {
      id: 'chat',
      kind: 'api_format',
      name: 'Chat API',
      status: 'healthy',
      window_status: 'healthy',
      status_basis: 'recent',
      service_availability: { value: 0.998 },
      recent_availability: { value: 1 },
      coverage: { status: 'complete', sample_status: 'sufficient' },
      average_latency_ms: 450,
      average_first_byte_ms: 120,
      timeline: [{
        from: meta.range.from,
        to: meta.range.to,
        status: 'healthy',
        service_availability: { value: 0.998 },
      }],
    }
    const redactedSummary: HealthSummaryV2 = {
      status: 'healthy',
      object_count: 1,
      active_object_count: 1,
      idle_object_count: 0,
      healthy_count: 1,
      degraded_count: 0,
      unavailable_count: 0,
      unknown_count: 0,
      requests: redactedObject,
      timeline: redactedObject.timeline,
    }
    api.getUserHealthObjects.mockResolvedValueOnce({
      meta,
      data: { items: [redactedObject], total: 1, limit: 25, offset: 0, summary: redactedSummary },
    })
    api.getUserHealthObject.mockResolvedValueOnce({ meta, data: redactedObject })

    const { root, router } = await mountView(false, false)
    expect(api.getUserHealthObjects).toHaveBeenCalledOnce()
    // Embedded summary avoids a second duplicate SQL scan!
    expect(api.getUserHealthSummary).not.toHaveBeenCalled()
    expect(api.getPublicHealthSummaryV2).not.toHaveBeenCalled()
    expect(api.getAdminHealthSummary).not.toHaveBeenCalled()
    expect(root.textContent).toContain('Chat API')
    expect(root.textContent).toContain('120 ms')
    expect(root.textContent).toContain('正常可用服务')
    expect(root.textContent).not.toContain('窗口请求量')
    expect(root.textContent).not.toContain('有效样本')

    // Opening detail modal shows reliability & latency cards without internal SLA exclusion jargon.
    const navigated = new Promise<void>(resolve => { const stop = router.afterEach(() => { stop(); resolve() }) })
    button(root, 'Chat API').click()
    await navigated
    await flush()
    expect(root.textContent).toContain('稳定性参考')
    expect(root.textContent).toContain('响应速度参考')
    expect(root.textContent).not.toContain('已排除请求')
    expect(root.textContent).not.toContain('最终请求成功率')
    expect(root.textContent).not.toContain('有效服务样本')
  })

  it('falls back to /summary when a legacy /objects response omits embedded summary', async () => {
    api.getUserHealthObjects.mockResolvedValueOnce(page('Legacy Chat', false))
    const { root } = await mountView(false, false)
    expect(api.getUserHealthObjects).toHaveBeenCalledOnce()
    expect(api.getUserHealthSummary).toHaveBeenCalledOnce()
    expect(root.textContent).toContain('Legacy Chat')
  })

  it('uses only public queries and renders server totals independently of page rows', async () => {
    const { root, router } = await mountView()
    expect(api.getAdminHealthSummary).not.toHaveBeenCalled()
    expect(api.getAdminHealthObjects).not.toHaveBeenCalled()
    expect(root.textContent).toContain('40 个对象')
    expect(root.textContent).toContain('Chat API')
    expect(root.textContent).not.toContain('状态页发布')
    expect(root.textContent).not.toContain('提供商')
    const navigated = new Promise<void>(resolve => { const stop = router.afterEach(() => { stop(); resolve() }) })
    button(root, '模型').click()
    await navigated
    await flush()
    expect(router.currentRoute.value.query.kind).toBe('model')
    expect(api.getPublicHealthObjects).toHaveBeenLastCalledWith(expect.objectContaining({ kind: 'model' }), expect.any(AbortSignal))
  })

  it('hides status page publication editor for read-only audit admins', async () => {
    const { root } = await mountView(true, false, false)
    expect(root.textContent).toContain('提供商')
    expect(root.textContent).not.toContain('状态页发布')
  })

  it('renders grouped detail cards, TTFB, interactive timeline, and live circuit breaker status', async () => {
    const providerItem = adminObject('OpenAI Primary', 'prov-1', {
      id: 'prov1',
      kind: 'provider',
      status: 'unavailable',
      window_status: 'unavailable',
      metric_basis: 'attempts',
      status_basis: 'circuit_breaker',
      request_count: 0,
      service_availability: { numerator: 0, denominator: 20, value: 0 },
      attempts: {
        succeeded_count: 0,
        failed_count: 20,
        in_progress_count: 0,
        cancelled_count: 0,
        success: { numerator: 0, denominator: 20, value: 0 },
      },
      circuit_breaker: {
        active_keys: 2,
        open_keys: 2,
        degraded_keys: 2,
        open_formats: ['openai:responses'],
      },
      timeline: [{
        from: '2026-09-11T05:45:00Z',
        to: '2026-09-11T06:00:00Z',
        status: 'unavailable',
        service_availability: { numerator: 0, denominator: 20, value: 0 },
        unknown_failure_count: 0,
      }],
    })
    api.getAdminHealthObjects.mockResolvedValue(adminPage([providerItem], summaryData({
      status: 'unavailable',
      object_count: 1,
      active_object_count: 1,
      unavailable_count: 1,
      healthy_count: 0,
      open_circuit_provider_count: 1,
      requests: providerItem,
      attempts: providerItem.attempts,
    })))
    api.getAdminHealthObject.mockResolvedValue({ meta, data: providerItem })

    const { root, router } = await mountView(true, false, true)
    await router.push('/admin/health-monitor?kind=provider')
    await flush()

    expect(root.textContent).toContain('熔断中 (2/2)')
    expect(root.textContent).toContain('20 次失败')

    const navigated = new Promise<void>(resolve => { const stop = router.afterEach(() => { stop(); resolve() }) })
    button(root, 'OpenAI Primary').click()
    await navigated
    await flush()

    expect(api.getAdminHealthObject).toHaveBeenCalledWith('prov1', expect.objectContaining({ kind: 'provider' }), expect.any(AbortSignal))
    expect(root.textContent).toContain('平均首字节')
    expect(root.textContent).toContain('openai:responses')
    // Clicking a timeline slice in the detail modal inspects it inline.
    const barButton = root.querySelector<HTMLButtonElement>('section button[title*="0.00%"]')
    expect(barButton).not.toBeNull()
    barButton!.click()
    await flush()
    expect(root.textContent).toContain('0.00% (0/20)')
  })

  it('supports search, activity filter pills, and segmented window switching without blanking summary', async () => {
    const { root, router } = await mountView(true, false, true)
    await router.replace({ query: { search: 'claude' } })
    await flush()
    expect(api.getAdminHealthObjects).toHaveBeenLastCalledWith(expect.objectContaining({ search: 'claude' }), expect.any(AbortSignal))
    expect(root.querySelector<HTMLInputElement>('input[type="search"]')?.value).toBe('claude')

    const filterNav = new Promise<void>(resolve => { const stop = router.afterEach(() => { stop(); resolve() }) })
    button(root, '有流量').click()
    await filterNav
    await flush()
    expect(router.currentRoute.value.query.filter).toBe('active')
    expect(api.getAdminHealthObjects).toHaveBeenLastCalledWith(expect.objectContaining({ filter: 'active' }), expect.any(AbortSignal))

    const windowNav = new Promise<void>(resolve => { const stop = router.afterEach(() => { stop(); resolve() }) })
    button(root, '24小时').click()
    await windowNav
    await flush()
    expect(router.currentRoute.value.query.window).toBe('24h')
    expect(api.getAdminHealthObjects).toHaveBeenLastCalledWith(expect.objectContaining({ window: '24h' }), expect.any(AbortSignal))
  })

  it('retains previous data when a manual refresh fails', async () => {
    const { root } = await mountView()
    api.getPublicHealthObjects.mockRejectedValueOnce(new Error('network unavailable'))
    root.querySelector<HTMLButtonElement>('[aria-label="刷新健康数据"]')!.click()
    await flush()
    expect(root.textContent).toContain('健康数据暂时不可用')
    expect(root.textContent).toContain('Chat API')
  })

  it('keeps changed filters when an older request resolves late', async () => {
    let resolveOld!: (value: ReturnType<typeof page>) => void
    api.getPublicHealthObjects.mockReturnValueOnce(new Promise(resolve => { resolveOld = resolve }))
    const { root, router } = await mountView()
    await router.push('/status?kind=model')
    await flush()
    resolveOld(page('Obsolete data'))
    await flush()
    expect(root.textContent).toContain('Chat API')
    expect(root.textContent).not.toContain('Obsolete data')
  })

  it('shows publication save failures without dismissing the editor and supports quick-add from catalog', async () => {
    const { root } = await mountView(true, false, true)
    button(root, '状态页发布').click()
    await flush()

    const quickAdd = root.querySelector<HTMLSelectElement>('#health-publication-quick-add')
    expect(quickAdd).not.toBeNull()
    quickAdd!.value = 'api_format:openai:chat'
    quickAdd!.dispatchEvent(new Event('change'))
    await flush()

    api.saveHealthPublication.mockRejectedValueOnce({ response: { data: { detail: 'Duplicate public ID' } } })
    button(root, '保存').click()
    await flush()
    expect(api.saveHealthPublication).toHaveBeenCalledWith({
      enabled: false,
      objects: [{ kind: 'api_format', value: 'openai:chat', public_id: 'openai-chat', display_name: 'OpenAI Chat' }],
    })
    expect(root.textContent).toContain('Duplicate public ID')
    expect(root.textContent).toContain('状态页发布（/status）')
  })

  it('distinguishes recovered live status from historical window incident and builds valid usage drilldown links', async () => {
    const subsecondMeta: HealthMeta = {
      ...meta,
      range: {
        from: '2026-12-08T04:59:12.345Z',
        to: '2026-12-08T10:59:12.345Z',
        timezone: 'UTC',
        time_basis: 'request_started_at',
      },
    }
    const recovered: AdminHealthObject = adminObject('OpenAI Responses', 'openai:responses', {
      id: 'responses',
      status: 'healthy',
      window_status: 'unavailable',
      status_basis: 'recent',
      service_availability: { numerator: 900, denominator: 1000, value: 0.9 },
      recent_availability: { numerator: 200, denominator: 200, value: 1 },
      timeline: [
        { from: '2026-12-08T09:00:00Z', to: '2026-12-08T10:00:00Z', status: 'unavailable', service_availability: { numerator: 50, denominator: 100, value: 0.5 }, unknown_failure_count: 0 },
        { from: '2026-12-08T10:00:00Z', to: '2026-12-08T10:45:00Z', status: 'healthy', service_availability: ratio, unknown_failure_count: 0 },
      ],
    })
    const idle: AdminHealthObject = adminObject('OpenAI Responses Compact', 'openai:responses_compact', {
      id: 'compact',
      status: 'unknown',
      window_status: 'unknown',
      status_basis: 'idle',
      request_count: 0,
      request_success: { numerator: 0, denominator: 0, value: null },
      service_availability: { numerator: 0, denominator: 0, value: null },
      recent_availability: { numerator: 0, denominator: 0, value: null },
      coverage: { status: 'complete', sample_status: 'empty', classified_count: 0, excluded_count: 0, unknown_failure_count: 0, exclusion_policy: 'policy' },
      average_latency_ms: null,
      latency_sample_count: 0,
      average_first_byte_ms: null,
      first_byte_sample_count: 0,
    })

    api.getAdminHealthObjects.mockResolvedValueOnce({
      meta: subsecondMeta,
      data: {
        items: [recovered, idle],
        total: 2,
        limit: 25,
        offset: 0,
        summary: summaryData({
          status: 'healthy',
          object_count: 2,
          active_object_count: 1,
          idle_object_count: 1,
          healthy_count: 1,
          unknown_count: 1,
        }),
      },
    })
    api.getAdminHealthObject.mockResolvedValueOnce({ meta: subsecondMeta, data: recovered })

    const { root, router } = await mountView(true, false, true)
    expect(root.textContent).toContain('所有活跃服务运行正常')
    expect(root.textContent).toContain('窗口内曾有异常')
    expect(root.textContent).toContain('近期 100.00%')
    expect(root.textContent).toContain('无流量')
    expect(root.textContent).toContain('—')

    const navigated = new Promise<void>(resolve => { const stop = router.afterEach(() => { stop(); resolve() }) })
    button(root, 'OpenAI Responses').click()
    await navigated
    await flush()

    const link = root.querySelector<HTMLAnchorElement>('a[href*="/admin/usage"]')
    expect(link).not.toBeNull()
    const url = new URL(link!.getAttribute('href') || '', 'http://localhost')
    expect(url.pathname).toBe('/admin/usage')
    expect(url.searchParams.get('from')).toBe('2026-12-08T04:59:12.000Z')
    expect(url.searchParams.get('to')).toBe('2026-12-08T10:59:13.000Z')
    expect(url.searchParams.get('api_format')).toBe('openai:responses')
    expect(url.searchParams.get('timezone')).toBeTruthy()
    expect(url.searchParams.get('timezone')).toBe(Intl.DateTimeFormat().resolvedOptions().timeZone || 'UTC')
  })
})
