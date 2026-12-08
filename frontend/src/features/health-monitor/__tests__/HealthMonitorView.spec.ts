import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createApp, defineComponent, h, nextTick, type App } from 'vue'
import { createMemoryHistory, createRouter, type Router } from 'vue-router'
import HealthMonitorView from '../HealthMonitorView.vue'
import type { AdminHealthObject, HealthMeta, PublicHealthObject } from '@/api/endpoints/health-v2'
import { getI18nLocale, setI18nLocale } from '@/i18n'

const api = vi.hoisted(() => ({
  getAdminHealthSummary: vi.fn(), getAdminHealthObjects: vi.fn(), getAdminHealthObject: vi.fn(),
  getPublicHealthSummaryV2: vi.fn(), getPublicHealthObjects: vi.fn(), getPublicHealthObject: vi.fn(),
  getUserHealthSummary: vi.fn(), getUserHealthObjects: vi.fn(), getUserHealthObject: vi.fn(),
  getHealthPublication: vi.fn(), saveHealthPublication: vi.fn(),
}))
vi.mock('@/api/endpoints/health-v2', () => api)
vi.mock('@/components/ui/dialog/Dialog.vue', () => ({
  default: defineComponent({ props: { open: Boolean, title: String }, setup: (props, { slots }) => () => props.open ? h('section', [h('h2', props.title), slots.default?.()]) : null }),
}))

const ratio = { numerator: 100, denominator: 100, value: 1 }
const meta: HealthMeta = {
  schema_version: 2, metric_version: 'service-health-v1', scope: { kind: 'published', object_kind: 'api_format' },
  range: { from: '2026-09-11T00:00:00Z', to: '2026-09-11T06:00:00Z', timezone: 'UTC', time_basis: 'request_started_at' },
  generated_at: '2026-09-11T06:00:00Z', data_through: '2026-09-11T06:00:00Z', freshness: 'current',
  policy: { version: 'service-health-v1', minimum_samples: 20, healthy_threshold: 0.99, degraded_threshold: 0.95 },
}
function object(name = 'Chat API'): PublicHealthObject {
  return {
    id: 'chat',
    kind: 'api_format',
    name,
    status: 'healthy',
    request_count: 100,
    request_success: ratio,
    service_availability: ratio,
    coverage: { status: 'complete', sample_status: 'sufficient', classified_count: 100, excluded_count: 0, unknown_failure_count: 0, exclusion_policy: 'policy' },
    average_latency_ms: 450,
    latency_sample_count: 100,
    average_first_byte_ms: 120,
    first_byte_sample_count: 100,
    last_request_at: null,
    timeline: [],
  }
}
function adminObject(name = 'OpenAI Chat', sourceValue = 'openai:chat'): AdminHealthObject {
  return {
    ...object(name),
    source_value: sourceValue,
    attempts: { succeeded_count: 100, failed_count: 0, in_progress_count: 0, cancelled_count: 0, success: ratio },
  }
}
function summary() { return { meta, data: { status: 'healthy', object_count: 40, healthy_count: 40, degraded_count: 0, unavailable_count: 0, unknown_count: 0, requests: object() } } }
function page(name = 'Chat API') { return { meta, data: { items: [object(name)], total: 40, limit: 25, offset: 0 } } }
function adminPage(items: AdminHealthObject[] = [adminObject()]) { return { meta, data: { items, total: items.length, limit: 25, offset: 0 } } }
const mounted: Array<{ app: App; root: HTMLElement }> = []
async function flush() { for (let i = 0; i < 8; i++) { await Promise.resolve(); await nextTick() } }
async function mountView(
  admin = false,
  publicPage = !admin,
  canManagePublication?: boolean,
): Promise<{ root: HTMLElement; router: Router }> {
  const router = createRouter({ history: createMemoryHistory(), routes: [{ path: '/:pathMatch(.*)*', component: defineComponent({ setup: () => () => h('div') }) }] })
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
function button(root: HTMLElement, text: string) { return Array.from(root.querySelectorAll('button')).find(button => button.textContent?.includes(text))! }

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
        service_availability: ratio,
        unknown_failure_count: 0,
      }]
      api.getPublicHealthObjects.mockResolvedValueOnce(response)
      const { root } = await mountView()
      expect(root.querySelector('[title*="Degraded"]')?.getAttribute('title')).toContain('100 samples')
      api.getPublicHealthSummaryV2.mockRejectedValueOnce(new Error('network unavailable'))
      root.querySelector<HTMLButtonElement>('[aria-label="Refresh health data"]')!.click()
      await flush()
      expect(root.textContent).toContain('Health data is temporarily unavailable. Refresh later.')
    } finally {
      setI18nLocale(previousLocale)
    }
  })

  it('keeps authenticated health independent of the public publication switch', async () => {
    const { root } = await mountView(false, false)
    expect(api.getUserHealthSummary).toHaveBeenCalledOnce()
    expect(api.getUserHealthObjects).toHaveBeenCalledOnce()
    expect(api.getPublicHealthSummaryV2).not.toHaveBeenCalled()
    expect(api.getAdminHealthSummary).not.toHaveBeenCalled()
    expect(root.textContent).toContain('Chat API')
    expect(root.textContent).toContain('120 ms')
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
    expect(api.getPublicHealthSummaryV2).toHaveBeenLastCalledWith(expect.objectContaining({ kind: 'model' }), expect.any(AbortSignal))
  })

  it('hides status page publication editor for read-only audit admins', async () => {
    const { root } = await mountView(true, false, false)
    expect(root.textContent).toContain('提供商')
    expect(root.textContent).not.toContain('状态页发布')
  })

  it('renders average TTFB and empty timeline placeholder in detail dialog', async () => {
    const { root, router } = await mountView(true, false, true)
    const navigated = new Promise<void>(resolve => { const stop = router.afterEach(() => { stop(); resolve() }) })
    button(root, 'OpenAI Chat').click()
    await navigated
    await flush()
    expect(api.getAdminHealthObject).toHaveBeenCalledWith('chat', expect.objectContaining({ kind: 'api_format' }), expect.any(AbortSignal))
    expect(root.textContent).toContain('平均首字节')
    expect(root.textContent).toContain('120 ms')
    expect(root.querySelector('section [title="暂无样本"]')).not.toBeNull()
  })

  it('filters objects via search query without passing search to summary', async () => {
    const { root, router } = await mountView(true, false, true)
    await router.replace({ query: { search: 'claude' } })
    await flush()
    expect(api.getAdminHealthObjects).toHaveBeenLastCalledWith(expect.objectContaining({ search: 'claude' }), expect.any(AbortSignal))
    expect(api.getAdminHealthSummary).toHaveBeenLastCalledWith(expect.not.objectContaining({ search: 'claude' }), expect.any(AbortSignal))
    expect(root.querySelector<HTMLInputElement>('input[type="search"]')?.value).toBe('claude')
  })

  it('retains previous data when a manual refresh fails', async () => {
    const { root } = await mountView()
    api.getPublicHealthSummaryV2.mockRejectedValueOnce(new Error('network unavailable'))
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

  it('builds second-aligned browser-timezone usage drilldown links and indicates recovered latest window', async () => {
    const subsecondMeta: HealthMeta = {
      ...meta,
      range: {
        from: '2026-12-08T04:59:12.345Z',
        to: '2026-12-08T10:59:12.345Z',
        timezone: 'UTC',
        time_basis: 'request_started_at',
      },
    }
    const recovered: AdminHealthObject = {
      ...adminObject('OpenAI Responses', 'openai:responses'),
      id: 'responses',
      status: 'unavailable',
      timeline: [
        { from: '2026-12-08T09:00:00Z', to: '2026-12-08T10:00:00Z', status: 'unavailable', service_availability: { numerator: 50, denominator: 100, value: 0.5 }, unknown_failure_count: 0 },
        { from: '2026-12-08T10:00:00Z', to: '2026-12-08T10:45:00Z', status: 'healthy', service_availability: ratio, unknown_failure_count: 0 },
        { from: '2026-12-08T10:45:00Z', to: '2026-12-08T10:59:12Z', status: 'unknown', service_availability: { numerator: 0, denominator: 0, value: null }, unknown_failure_count: 0 },
      ],
    }
    api.getAdminHealthSummary.mockResolvedValueOnce({ ...summary(), meta: subsecondMeta })
    api.getAdminHealthObjects.mockResolvedValueOnce({ meta: subsecondMeta, data: { items: [recovered], total: 1, limit: 25, offset: 0 } })
    api.getAdminHealthObject.mockResolvedValueOnce({ meta: subsecondMeta, data: recovered })

    const { root, router } = await mountView(true, false, true)
    expect(root.textContent).toContain('最新时段正常')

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
