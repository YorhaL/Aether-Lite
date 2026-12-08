import { afterEach, describe, expect, it, vi } from 'vitest'
import { createApp, defineComponent, h, nextTick, ref, type App } from 'vue'
import type { RequestDetail } from '@/api/dashboard'
import RequestDetailDrawer from '../RequestDetailDrawer.vue'

const mocks = vi.hoisted(() => ({
  getRequestDetail: vi.fn(),
  timelineRequestIds: [] as Array<string | null | undefined>,
}))

vi.mock('@/api/dashboard', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/api/dashboard')>()
  return {
    ...actual,
    dashboardApi: {
      ...actual.dashboardApi,
      getRequestDetail: mocks.getRequestDetail,
    },
  }
})

vi.mock('../HorizontalRequestTimeline.vue', async () => {
  const { defineComponent, h, watchEffect } = await import('vue')
  return {
    default: defineComponent({
      props: {
        requestId: { type: String, default: null },
      },
      setup(props) {
        watchEffect(() => {
          mocks.timelineRequestIds.push(props.requestId)
        })
        return () => h('div', { 'data-testid': 'timeline-request-id' }, props.requestId ?? '')
      },
    }),
  }
})

vi.mock('../RequestDetailDrawer/JsonContent.vue', () => ({ default: { render: () => null } }))

const mountedApps: Array<{ app: App, root: HTMLElement }> = []

afterEach(async () => {
  for (const { app, root } of mountedApps.splice(0)) {
    app.unmount()
    root.remove()
  }
  await nextTick()
  document.body.replaceChildren()
  mocks.getRequestDetail.mockReset()
  mocks.timelineRequestIds.length = 0
})

function buildDetail(overrides: Partial<RequestDetail> = {}): RequestDetail {
  return {
    id: 'usage-row-1',
    request_id: '16f12a90-exec-id',
    user: { id: 'user-1', username: 'niwei', email: 'niwei@example.com' },
    api_key: { id: 'key-1', name: 'SYC-key', display: 'SYC-key' },
    provider: 'Codex - Now',
    api_format: 'openai:responses',
    model: 'gpt-6.1-sol',
    tokens: { input: 0, output: 0, total: 0 },
    cost: { input: 0, output: 0, total: 0 },
    request_type: 'chat',
    is_stream: false,
    status: 'failed',
    status_code: 503,
    response_time_ms: 77,
    created_at: '2026-12-08T08:56:52Z',
    request_headers: {
      'content-type': 'application/json',
      'x-trace-id': 'client-shared-trace-id',
    },
    trace: {
      trace_id: 'client-shared-trace-id',
    },
    metadata: {
      trace_id: 'client-shared-trace-id',
    },
    ...overrides,
  }
}

async function openDrawer(detail: RequestDetail) {
  mocks.getRequestDetail.mockResolvedValue(detail)
  const isOpen = ref(false)
  const requestId = ref(detail.id || detail.request_id || 'usage-row-1')
  const root = document.createElement('div')
  document.body.appendChild(root)
  const app = createApp(defineComponent({
    setup: () => () => h(RequestDetailDrawer, {
      isOpen: isOpen.value,
      requestId: requestId.value,
    }),
  }))
  app.mount(root)
  mountedApps.push({ app, root })
  isOpen.value = true
  await nextTick()
  await vi.waitFor(() => {
    expect(document.body.querySelector('[data-testid="timeline-request-id"]')).not.toBeNull()
  })
}

describe('RequestDetailDrawer trace timeline request ID resolution', () => {
  it('prefers execution request_id over decoupled trace_id', async () => {
    await openDrawer(buildDetail())

    expect(
      document.body.querySelector('[data-testid="timeline-request-id"]')?.textContent,
    ).toBe('16f12a90-exec-id')
  })

  it('falls back to detail id and then trace_id when execution request_id is empty', async () => {
    await openDrawer(buildDetail({ request_id: '   ', id: 'usage-fallback-id' }))

    expect(
      document.body.querySelector('[data-testid="timeline-request-id"]')?.textContent,
    ).toBe('usage-fallback-id')
  })

  it('falls back to trace_id when both request_id and id are absent', async () => {
    await openDrawer(buildDetail({ request_id: '', id: '' }))

    expect(
      document.body.querySelector('[data-testid="timeline-request-id"]')?.textContent,
    ).toBe('client-shared-trace-id')
  })
})
