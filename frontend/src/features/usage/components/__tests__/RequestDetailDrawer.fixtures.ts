import { defineComponent, h, nextTick, ref, type Ref } from 'vue'
import { mountComponent } from '@/tests/helpers/mount'
import type { RequestDetail } from '@/api/dashboard'
import type { UsageRecord } from '../../types'
import RequestDetailDrawer from '../RequestDetailDrawer.vue'

export function buildRequestDetail(overrides: Partial<RequestDetail> = {}): RequestDetail {
  return {
    id: 'usage-1',
    request_id: 'req-1',
    user: { id: 'user-1', username: 'test-user', email: 'test@example.com' },
    api_key: { id: 'key-1', name: 'test-key', display: 'test-key' },
    provider: 'test-provider',
    model: 'test-model',
    tokens: { input: 0, output: 0, total: 0 },
    cost: { input: 0, output: 0, total: 0 },
    request_type: 'chat',
    is_stream: false,
    status: 'completed',
    status_code: 200,
    response_time_ms: 10,
    created_at: '2026-07-16T00:00:00Z',
    request_headers: { 'content-type': 'application/json' },
    ...overrides,
  }
}

/** Mounts the drawer closed, then opens it so the open watcher runs. */
export async function openRequestDetailDrawer(
  requestId: string,
  summaryRecord?: Ref<Record<string, unknown>> | Record<string, unknown>,
) {
  const isOpen = ref(false)
  const currentId = ref(requestId)
  const summary = summaryRecord && 'value' in summaryRecord ? summaryRecord as Ref<Record<string, unknown>> : ref(summaryRecord)
  mountComponent(defineComponent({
    setup: () => () => h(RequestDetailDrawer, {
      isOpen: isOpen.value,
      requestId: currentId.value,
      summaryRecord: summary.value as UsageRecord | undefined,
    }),
  }))
  isOpen.value = true
  await nextTick()
  return { isOpen, requestId: currentId, summaryRecord: summary }
}
