import type { EndpointAPIKey, Model, ProviderEndpoint, ProviderWithEndpointsSummary } from '@/api/endpoints'

const at = '2026-01-01T00:00:00Z'

export const makeModel = (overrides: Partial<Model> = {}): Model => ({
  id: 'model-1', provider_id: 'provider-1', global_model_id: 'gm-1', provider_model_name: 'gpt-test',
  is_active: true, is_available: true, created_at: at, updated_at: at, ...overrides,
})

export const makeEndpoint = (id: string, api_format: string, overrides: Partial<ProviderEndpoint> = {}) =>
  ({ id, api_format, base_url: 'https://api.example.com/v1', is_active: true, ...overrides }) as ProviderEndpoint

export const makeGlobalModel = (id: string, name: string, display_name = name) =>
  ({ id, name, display_name, is_active: true, default_tiered_pricing: { tiers: [] }, created_at: at })

export const makeKey = (overrides: Partial<EndpointAPIKey> = {}): EndpointAPIKey => ({
  id: 'key-1', provider_id: 'provider-1', name: 'Primary key', api_formats: ['openai:chat'], api_key_masked: 'sk-***',
  auth_type: 'api_key', internal_priority: 0, cache_ttl_minutes: 0, max_probe_interval_minutes: 5, health_score: 1,
  consecutive_failures: 0, request_count: 0, success_count: 0, error_count: 0, success_rate: 1, avg_response_time_ms: 0,
  is_active: true, created_at: at, updated_at: at, ...overrides,
})

export const makeProvider = (overrides: Partial<ProviderWithEndpointsSummary> = {}): ProviderWithEndpointsSummary => ({
  id: 'provider-1', name: 'Demo Provider', is_active: true, provider_priority: 0, api_formats: [], total_endpoints: 0,
  active_endpoints: 0, total_keys: 0, active_keys: 0, total_models: 0, active_models: 0, global_model_ids: [],
  avg_health_score: null, unhealthy_endpoints: 0, endpoint_health_details: [], created_at: at, updated_at: at, ...overrides,
})

/** Exact text match first, then substring. */
export function findButton(root: ParentNode, text: string) {
  const buttons = [...root.querySelectorAll('button')]
  return (buttons.find(button => button.textContent?.trim() === text) ?? buttons.find(button => button.textContent?.includes(text))) as HTMLButtonElement
}

export function typeInto(input: HTMLInputElement, value: string) {
  input.value = value
  input.dispatchEvent(new Event('input', { bubbles: true }))
}
