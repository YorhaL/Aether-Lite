import { afterEach, describe, expect, it, vi } from 'vitest'
import { nextTick } from 'vue'
import { cleanupMounted } from '@/tests/helpers/mount'
import { buildRequestDetail, openRequestDetailDrawer } from './RequestDetailDrawer.fixtures'

const mocks = vi.hoisted(() => ({ getRequestDetail: vi.fn() }))

vi.mock('@/api/dashboard', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/api/dashboard')>()
  return { ...actual, dashboardApi: { ...actual.dashboardApi, getRequestDetail: mocks.getRequestDetail } }
})
vi.mock('../HorizontalRequestTimeline.vue', async () => {
  const { defineComponent, h } = await import('vue')
  return {
    default: defineComponent({
      props: { requestId: { type: String, default: null } },
      setup: props => () => h('div', { 'data-testid': 'timeline-request-id' }, props.requestId ?? ''),
    }),
  }
})
vi.mock('../RequestDetailDrawer/JsonContent.vue', () => ({ default: { render: () => null } }))

afterEach(async () => {
  cleanupMounted()
  await nextTick()
  document.body.replaceChildren()
  mocks.getRequestDetail.mockReset()
})

describe('RequestDetailDrawer trace timeline request ID resolution', () => {
  it.each([
    ['prefers execution request_id over a decoupled trace_id', {}, '16f12a90-exec-id'],
    ['falls back to the detail id when request_id is blank', { request_id: '   ', id: 'usage-fallback-id' }, 'usage-fallback-id'],
    ['falls back to trace_id when request_id and id are absent', { request_id: '', id: '' }, 'client-shared-trace-id'],
  ])('%s', async (_name, overrides, expected) => {
    const detail = buildRequestDetail({
      id: 'usage-row-1',
      request_id: '16f12a90-exec-id',
      status: 'failed',
      status_code: 503,
      request_headers: { 'x-trace-id': 'client-shared-trace-id' },
      trace: { trace_id: 'client-shared-trace-id' },
      metadata: { trace_id: 'client-shared-trace-id' },
      ...overrides,
    })
    mocks.getRequestDetail.mockResolvedValue(detail)
    await openRequestDetailDrawer(detail.id || detail.request_id || 'usage-row-1')
    await vi.waitFor(() => {
      expect(document.body.querySelector('[data-testid="timeline-request-id"]')?.textContent).toBe(expected)
    })
  })
})
