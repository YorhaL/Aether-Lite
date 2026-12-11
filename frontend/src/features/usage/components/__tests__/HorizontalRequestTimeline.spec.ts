import { afterEach, describe, expect, it, vi } from 'vitest'
import { defineComponent, h, nextTick } from 'vue'
import { cleanupMounted, flushPromises, mountComponent } from '@/tests/helpers/mount'
import type { CandidateRecord, RequestTrace } from '@/api/requestTrace'
import HorizontalRequestTimeline from '../HorizontalRequestTimeline.vue'

const mocks = vi.hoisted(() => ({ getRequestTrace: vi.fn(), prepare: vi.fn(), copy: vi.fn() }))

vi.mock('@/api/requestTrace', () => ({ requestTraceApi: { getRequestTrace: mocks.getRequestTrace } }))
vi.mock('@/composables/useClipboard', () => ({ useClipboard: () => ({ copyToClipboard: mocks.copy }) }))
vi.mock('@/features/usage/utils/diagnosticExport', async importOriginal => ({
  ...await importOriginal<typeof import('@/features/usage/utils/diagnosticExport')>(),
  prepareDiagnosticExport: mocks.prepare,
}))
vi.mock('@/components/ui/card.vue', async () => ({ default: (await import('@/tests/helpers/uiStubs')).passthroughStub('section', 'CardStub') }))
vi.mock('@/components/ui/badge.vue', async () => ({ default: (await import('@/tests/helpers/uiStubs')).passthroughStub('span', 'BadgeStub') }))
vi.mock('@/components/ui/skeleton.vue', async () => ({ default: (await import('@/tests/helpers/uiStubs')).passthroughStub('div', 'SkeletonStub') }))
vi.mock('lucide-vue-next', async () => (await import('@/tests/helpers/uiStubs')).createIconStubs(['ChevronLeft', 'ChevronRight', 'ExternalLink']))
vi.mock('../JsonContentPanel.vue', async () => ({
  default: (await import('vue')).defineComponent({
    props: { data: { type: null, default: null }, title: { type: String, default: 'JSON' }, customCopy: Boolean, copyDisabled: Boolean, copied: Boolean },
    emits: ['copy'],
    setup: (props, { emit }) => () => h('div', [
      h('pre', { 'data-title': props.title }, JSON.stringify(props.data)),
      props.customCopy && h('button', { 'data-copy-diagnostic': '', 'data-copied': props.copied, disabled: props.copyDisabled, onClick: () => emit('copy') }),
    ]),
  }),
}))

/** 第 index 个候选默认属于独立的 Provider index。 */
const candidate = (index: number, overrides: Partial<CandidateRecord> = {}): CandidateRecord => ({
  id: `cand-${index}`, request_id: 'req-1', candidate_index: index, retry_index: 0,
  provider_id: `provider-${index}`, provider_name: `Provider ${index}`, key_id: `key-${index}`, key_name: `Key ${index}`,
  status: 'failed', is_cached: false,
  created_at: '2026-05-06T12:00:00.000Z', started_at: '2026-05-06T12:00:00.000Z', finished_at: '2026-05-06T12:00:01.000Z',
  ...overrides,
})

const buildTrace = (candidates: CandidateRecord[], overrides: Partial<RequestTrace> = {}): RequestTrace => ({
  request_id: 'req-1', total_candidates: candidates.length, final_status: 'success', total_latency_ms: 1000, candidates, ...overrides,
})

const flush = () => flushPromises(2)

async function mountTimeline(trace: RequestTrace, extraProps: Record<string, unknown> = {}) {
  const { root } = mountComponent(HorizontalRequestTimeline, { props: { requestId: trace.request_id, traceData: trace, ...extraProps } })
  await nextTick()
  return root
}

const text = (root: Element, selector = '.detail-panel') => root.querySelector(selector)?.textContent ?? ''
const dotClasses = (root: Element) => [...root.querySelectorAll('.node-dot')].map(dot => [...dot.classList].find(c => c.startsWith('status-')))
const unattempted = { started_at: undefined, finished_at: undefined }
const streamFinishError = () => buildTrace([candidate(0, { error_message: 'unsupported provider stream finish reason: error' })])
async function clickCopy(root: Element) {
  const button = root.querySelector<HTMLButtonElement>('[data-copy-diagnostic]')!
  button.click()
  await flush()
  return button
}

afterEach(() => {
  Object.values(mocks).forEach(mock => mock.mockReset())
})

describe('HorizontalRequestTimeline', () => {
  it('exports a skipped conversion failure with context only after clicking copy', async () => {
    mocks.prepare.mockImplementation(async bundle => ({ ...bundle, reproduction: { status: 'sanitized_context' } }))
    mocks.copy.mockResolvedValue(true)
    const root = await mountTimeline(buildTrace([candidate(0, {
      status: 'skipped', skip_reason: 'provider_request_body_build_failed',
      extra_data: { failure_diagnostic: { kind: 'request_conversion', path: '$.n', message: 'lossy conversion blocked from openai:chat to claude:messages at n: multiple outputs' } },
    })]))
    expect(mocks.prepare).not.toHaveBeenCalled()
    const button = await clickCopy(root)
    expect(mocks.prepare).toHaveBeenCalledTimes(1)
    expect(JSON.parse(mocks.copy.mock.calls[0][0])).toMatchObject({ schema_version: 2, breakpoint: '$.n', reproduction: { status: 'sanitized_context' } })
    expect(button.dataset.copied).toBe('true')
  })

  it('does not report copy success when the clipboard rejects it', async () => {
    mocks.prepare.mockImplementation(async bundle => bundle)
    mocks.copy.mockResolvedValue(false)
    expect((await clickCopy(await mountTimeline(streamFinishError()))).dataset.copied).toBe('false')
  })

  it('cancels in-flight diagnostic exports on unmount', async () => {
    let finish: (value: Record<string, unknown>) => void = () => undefined
    mocks.prepare.mockImplementation(() => new Promise(resolve => { finish = resolve }))
    void clickCopy(await mountTimeline(streamFinishError()))
    await nextTick()
    cleanupMounted()
    expect((mocks.prepare.mock.calls[0][3] as AbortSignal).aborted).toBe(true)
    finish({ reproduction: { status: 'sanitized_context' } })
    await flush()
    expect(mocks.copy).not.toHaveBeenCalled()
  })

  it.each([
    ['javascript:alert(document.cookie)', undefined],
    [' HTTPS://provider.example/docs ', 'https://provider.example/docs'],
  ])('only renders allowlisted provider website %s', async (website, href) => {
    const root = await mountTimeline(buildTrace([candidate(0, { provider_website: website })]))
    expect(root.querySelector<HTMLAnchorElement>('.provider-link')?.href).toBe(href)
  })

  it('uses the trace aggregate latency instead of the successful candidate latency', async () => {
    const root = await mountTimeline(buildTrace([
      candidate(0, { latency_ms: 10_000 }),
      candidate(1, { status: 'success', latency_ms: 626 }),
    ], { total_latency_ms: 10_626 }))
    const heading = [...root.querySelectorAll('h4')].find(element => element.textContent?.trim() === '请求链路追踪')
    expect(heading?.parentElement?.parentElement?.lastElementChild?.textContent?.trim()).toBe('10.63s')
  })

  it('groups consecutive keys of a provider and keeps attempted keys visible as sub dots', async () => {
    const root = await mountTimeline(buildTrace([
      candidate(0, { provider_name: 'Provider A', key_name: 'Key A1' }),
      candidate(1, { provider_name: 'Provider A', key_name: 'Key A2' }),
      candidate(2, { provider_name: 'Provider B', key_name: 'Key B1' }),
      candidate(3, { provider_name: 'Provider B', key_name: 'Key B2', status: 'success' }),
    ]))
    expect([...root.querySelectorAll('.sub-dot')].map(dot => dot.getAttribute('title'))).toEqual(['#1 · Key A2 · 失败', '#3 · Key B2 · 成功'])
  })

  it('orders visible candidates by scheduling index and includes unattempted candidates', async () => {
    const root = await mountTimeline(buildTrace([
      candidate(4, { status: 'success' }),
      candidate(0, { status: 'available', ...unattempted }),
      candidate(1, { status: 'skipped', ...unattempted }),
      candidate(2, { status: 'pending', ...unattempted }),
      candidate(3),
    ]))
    expect([...root.querySelectorAll('.node-label')].map(label => label.textContent?.trim()))
      .toEqual(['Provider 0', 'Provider 1', 'Provider 2', 'Provider 3', 'Provider 4'])
    expect(dotClasses(root)).toEqual(['status-available', 'status-skipped', 'status-pending', 'status-failed', 'status-success'])
  })

  it('hides and restores skipped candidates with the toggle', async () => {
    const root = await mountTimeline(buildTrace([candidate(0, { status: 'skipped', ...unattempted }), candidate(1, { status: 'success' })]))
    const toggle = root.querySelector<HTMLButtonElement>('[data-timeline-skipped-toggle]')!
    toggle.click()
    await nextTick()
    expect(root.querySelectorAll('.node-dot')).toHaveLength(1)
    toggle.click()
    await nextTick()
    expect(root.querySelectorAll('.node-dot')).toHaveLength(2)
  })

  it.each([
    ['candidate terminal status over a 200 code', { status: 'failed', status_code: 200 }, 'status-failed'],
    ['3xx terminal responses as failed', { status: 'success', status_code: 302 }, 'status-failed'],
  ] as const)('colors nodes using %s', async (_name, overrides, expected) => {
    expect(dotClasses(await mountTimeline(buildTrace([candidate(0, overrides)])))).toEqual([expected])
  })

  it('renders Codex image progress from candidate image_progress', async () => {
    const root = await mountTimeline(buildTrace([candidate(0, {
      status: 'streaming', finished_at: undefined,
      image_progress: {
        phase: 'upstream_streaming', upstream_ttfb_ms: 3807, upstream_sse_frame_count: 12, partial_image_count: 1,
        last_upstream_event: 'response.output_item.added', last_upstream_frame_at_unix_ms: Date.now(),
        last_client_visible_event: 'image_generation.partial_image',
        downstream_heartbeat_count: 3, downstream_heartbeat_interval_ms: 15000, last_downstream_heartbeat_at_unix_ms: Date.now(),
      },
    })]))
    for (const expected of ['图片生成进度', '上游生成中', '3.81s', '下游心跳', '15.00s', 'response.output_item.added', 'image_generation.partial_image']) {
      expect(root.textContent).toContain(expected)
    }
  })

  it('keeps emitted trace state active while the request lifecycle is still streaming', async () => {
    const onTraceState = vi.fn()
    await mountTimeline(buildTrace([candidate(0, { status_code: 503 })], { final_status: 'failed' }), {
      requestStatus: 'streaming', overrideStatusCode: 200, onTraceState,
    })
    expect(onTraceState.mock.lastCall?.[0]).toMatchObject({ finalStatus: 'streaming', statusCode: 503 })
  })

  it.each([
    ['request metadata', {}, { requestMetadata: { request_path: '/v1beta/models/gemini-2.5-pro:generateContent', request_query_string: 'alt=sse' } },
      '/v1beta/models/gemini-2.5-pro:generateContent?alt=sse'],
    ['trace payload', { request_path: '/v1/images/generations' }, {}, '/v1/images/generations'],
  ])('shows request path from %s', async (_source, traceOverrides, props, expected) => {
    const root = await mountTimeline(buildTrace([candidate(0)], traceOverrides), props)
    expect(root.textContent).toContain('请求路径')
    expect(text(root, '.request-path-code')).toBe(expected)
  })

  it('shows upstream response headers and body in one error envelope', async () => {
    const body = { error: { type: 'invalid_request', message: 'This content was flagged for possible cybersecurity risk.', code: 400 } }
    const headers = { 'content-type': 'application/json', 'x-request-id': 'req_usage-cyber-risk-demo' }
    const runtimeMessage = 'execution runtime stream returned non-success status 400'
    const root = await mountTimeline(buildTrace([candidate(0, {
      error_message: runtimeMessage,
      extra_data: {
        upstream_response: { status_code: 400, headers, body, body_ref: 'usage://request/req-1/response_body', body_state: 'reference' },
        error_flow: { source: 'upstream_response', status_code: 400, decision: 'use_default', propagation: 'none', message: runtimeMessage },
        client_response: { status_code: 502, headers: { 'content-type': 'application/json' } },
      },
    })]))
    expect(root.textContent).toContain('错误信息')
    expect(root.textContent).toContain('HTTP 400')
    const upstream = root.querySelector<HTMLElement>('.error-upstream-response-json pre')!
    expect(upstream.dataset.title).toBe('上游响应')
    expect(JSON.parse(upstream.textContent ?? '{}')).toEqual({ header: headers, body })
    for (const hidden of ['上游返回非成功状态 400', runtimeMessage, 'use_default', 'none']) expect(root.textContent).not.toContain(hidden)
  })

  it('keeps the failure message when upstream response only records an empty body state', async () => {
    const root = await mountTimeline(buildTrace([candidate(0, {
      error_type: 'stream_missing_terminal_event',
      error_message: 'execution runtime stream ended before provider terminal event',
      extra_data: { upstream_response: { body_state: 'none' } },
    })]))
    expect(root.textContent).toContain('execution runtime stream ended before provider terminal event')
    expect(root.querySelector('.error-block .error-json')).toBeNull()
  })

  it('falls back to key id while an active candidate is missing key name', async () => {
    const root = await mountTimeline(buildTrace([candidate(0, { key_id: 'key-active-id', key_name: undefined, status: 'pending', finished_at: undefined })], { final_status: 'pending' }))
    expect(text(root)).toContain('key-active-id')
    expect(text(root)).not.toContain('未知')
  })

  it('uses latency to display the time range when recorded finish time equals start time', async () => {
    const root = await mountTimeline(buildTrace([candidate(0, { status: 'success', finished_at: '2026-05-06T12:00:00.000Z', latency_ms: 22200 })]))
    expect(text(root)).toContain('+22.20s')
  })

  it('selects the successful attempt first and navigates between groups', async () => {
    const root = await mountTimeline(buildTrace([candidate(0, { key_name: 'Failed Key' }), candidate(1, { status: 'success', key_name: 'Success Key' })]))
    expect(text(root)).toContain('Success Key')
    root.querySelector<HTMLButtonElement>('.detail-panel .nav-btn.h-7')!.click()
    await nextTick()
    expect(text(root)).toContain('Failed Key')
  })

  it('follows the active key when silent polling updates the trace', async () => {
    const initial = buildTrace([
      candidate(0, { key_name: 'Available Key', status: 'available', ...unattempted }),
      candidate(1, { key_name: 'Streaming Key', status: 'available', ...unattempted }),
    ], { final_status: 'pending' })
    const active = buildTrace([initial.candidates[0], candidate(1, { key_name: 'Streaming Key', status: 'pending', finished_at: undefined })], { final_status: 'streaming' })
    mocks.getRequestTrace.mockResolvedValueOnce(initial).mockResolvedValueOnce(active)
    let timeline: { refresh: () => Promise<void> | undefined } | null = null
    const { root } = mountComponent(defineComponent({
      setup: () => () => h(HorizontalRequestTimeline, { ref: (value: unknown) => { timeline = value as typeof timeline }, requestId: 'req-1', requestStatus: 'streaming' }),
    }))
    await flush()
    expect(text(root)).toContain('Available Key')
    await timeline!.refresh()
    await flush()
    expect(text(root)).toContain('Streaming Key')
    expect(text(root)).toContain('进行中')
  })
})
