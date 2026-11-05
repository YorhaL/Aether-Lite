import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import {  createSSRApp, h,  type App } from 'vue'
import { renderToString } from '@vue/server-renderer'

import type { ProviderWithEndpointsSummary } from '@/api/endpoints'
import type { EndpointAPIKey } from '@/api/endpoints/keys'
import ModelMappingTab from '../provider-tabs/ModelMappingTab.vue'

const keyMocks = vi.hoisted(() => ({ getProviderKeys: vi.fn() }))
vi.mock('@/api/endpoints/keys', () => keyMocks)

const testMocks = vi.hoisted(() => ({
  testModel: vi.fn(),
  getRequestTrace: vi.fn(),
  showError: vi.fn(),
  showSuccess: vi.fn(),
}))

vi.mock('@/api/endpoints/providers', async importOriginal => ({
  ...await importOriginal<typeof import('@/api/endpoints/providers')>(),
  testModel: testMocks.testModel,
}))
vi.mock('@/api/requestTrace', () => ({
  requestTraceApi: { getRequestTrace: testMocks.getRequestTrace },
}))
vi.mock('@/composables/useToast', () => ({
  useToast: () => ({ error: testMocks.showError, success: testMocks.showSuccess }),
}))

const provider: ProviderWithEndpointsSummary = {
  id: 'provider-demo',
  name: 'Demo Provider',
  is_active: true,
  active_keys: 0,
  api_formats: [],
  provider_priority: 0,


  total_endpoints: 0,
  active_endpoints: 0,
  total_keys: 0,
  total_models: 0,
  active_models: 0,
  global_model_ids: [],
  avg_health_score: null,
  unhealthy_endpoints: 0,
  endpoint_health_details: [],
  created_at: '2026-01-01T00:00:00Z',
  updated_at: '2026-01-01T00:00:00Z',
}





function createTestKey(overrides: Partial<EndpointAPIKey>): EndpointAPIKey {
  return {
    id: 'test-key',
    provider_id: provider.id,
    name: 'Test Key',
    api_formats: [],
    api_key_masked: '',
    auth_type: 'api_key',
    internal_priority: 0,
    cache_ttl_minutes: 0,
    max_probe_interval_minutes: 1,
    health_score: 1,
    consecutive_failures: 0,
    request_count: 0,
    success_count: 0,
    error_count: 0,
    success_rate: 0,
    avg_response_time_ms: 0,
    is_active: true,
    created_at: provider.created_at,
    updated_at: provider.updated_at,
    ...overrides,
  }
}

const testKeys = [
  createTestKey({ id: 'chat-key', name: 'Chat Key', api_key_masked: 'sk-****chat', api_formats: ['openai:chat'], internal_priority: 0 }),
  createTestKey({ id: 'claude-key', name: 'Claude Key', api_formats: ['claude:messages'], internal_priority: 1 }),
  createTestKey({ id: 'disabled-key', is_active: false, internal_priority: 2 }),
]
const mounted: Array<{ app: App; root: HTMLElement }> = []







beforeEach(() => {
  vi.resetAllMocks()
  keyMocks.getProviderKeys.mockResolvedValue(testKeys)
  testMocks.testModel.mockResolvedValue({ success: true, model: 'test-model' })
  testMocks.getRequestTrace.mockResolvedValue(null)
})

afterEach(() => {
  for (const { app, root } of mounted.splice(0)) {
    app.unmount()
    root.remove()
  }
})

describe('ModelMappingTab response contracts', () => {

  it('keeps the module visible when a legacy or malformed preview reaches the component', async () => {
    const props: InstanceType<typeof ModelMappingTab>['$props'] = {
      provider,
      models: [],
      endpoints: [],
      providerKeys: [],
      loading: false,
    }
    Reflect.set(props, 'mappingPreview', {
      message: '演示模式：该接口暂未模拟',
      demo_mode: true,
    })
    const app = createSSRApp({
      render: () => h(ModelMappingTab, props),
    })

    const html = await renderToString(app)

    expect(html).toContain('模型映射')
    expect(html).toContain('暂无模型映射')
  })
})
