import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { Component } from 'vue'
import { flushPromises, mountComponent } from '@/tests/helpers/mount'
import KeyFormDialog from '@/features/providers/components/KeyFormDialog.vue'
import type { EndpointAPIKey } from '@/api/endpoints'

const endpointMocks = vi.hoisted(() => ({
  addProviderKey: vi.fn(),
  updateProviderKey: vi.fn(),
  getAllCapabilities: vi.fn(),
  sortApiFormats: vi.fn((formats: string[]) => [...formats].sort()),
}))

vi.mock('@/api/endpoints', () => ({
  addProviderKey: endpointMocks.addProviderKey,
  updateProviderKey: endpointMocks.updateProviderKey,
  getAllCapabilities: endpointMocks.getAllCapabilities,
  sortApiFormats: endpointMocks.sortApiFormats,
}))

vi.mock('@/components/ui', async () => (await import('@/tests/helpers/uiStubs')).createUiStubs())

vi.mock('@/composables/useToast', () => ({
  useToast: () => ({
    success: vi.fn(),
    error: vi.fn(),
  }),
}))

vi.mock('@/composables/useConfirm', () => ({
  useConfirm: () => ({
    confirmWarning: vi.fn().mockResolvedValue(true),
  }),
}))

vi.mock('lucide-vue-next', async () => (await import('@/tests/helpers/uiStubs')).createIconStubs([
  'CircleHelp', 'Key', 'SquarePen',
]))

function createProviderKey(overrides: Partial<EndpointAPIKey> = {}): EndpointAPIKey {
  return {
    id: 'provider-key-1',
    provider_id: 'provider-1',
    api_formats: ['openai:chat'],
    api_key_masked: 'sk-***',
    auth_type: 'api_key',
    name: 'Primary key',
    rate_multipliers: null,
    internal_priority: 10,
    rpm_limit: 30,
    concurrent_limit: null,
    allowed_models: null,
    capabilities: null,
    cache_ttl_minutes: 5,
    max_probe_interval_minutes: 32,
    health_score: 100,
    consecutive_failures: 0,
    request_count: 0,
    success_count: 0,
    error_count: 0,
    success_rate: 1,
    avg_response_time_ms: 0,
    is_active: true,
    note: '',
    created_at: '2026-04-27T00:00:00Z',
    updated_at: '2026-04-27T00:00:00Z',
    auto_fetch_models: false,
    model_include_patterns: [],
    model_exclude_patterns: [],
    ...overrides,
  }
}

const mountDialog = (component: Component, props: Record<string, unknown>) => mountComponent(component, { props }).root
const settle = () => flushPromises()

function findInput(root: HTMLElement, id: string) {
  const input = root.querySelector<HTMLInputElement>(`#${id}`)
  expect(input).not.toBeNull()
  return input as HTMLInputElement
}

function updateInput(input: HTMLInputElement, value: string) {
  input.value = value
  input.dispatchEvent(new Event('input', { bubbles: true }))
}

async function submit(root: HTMLElement) {
  const form = root.querySelector('form')
  expect(form).not.toBeNull()
  form?.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }))
  await settle()
}

function lastUpdatePayload() {
  const calls = endpointMocks.updateProviderKey.mock.calls
  expect(calls.length).toBeGreaterThan(0)
  return calls[calls.length - 1][1] as Record<string, unknown>
}

beforeEach(() => {
  endpointMocks.addProviderKey.mockReset()
  endpointMocks.updateProviderKey.mockReset()
  endpointMocks.getAllCapabilities.mockReset()
  endpointMocks.sortApiFormats.mockClear()

  endpointMocks.addProviderKey.mockResolvedValue(createProviderKey())
  endpointMocks.updateProviderKey.mockResolvedValue(createProviderKey())
  endpointMocks.getAllCapabilities.mockResolvedValue([])
})

describe('provider key concurrent_limit form behavior', () => {
  it('hydrates and serializes a positive concurrent_limit number from the normal key form', async () => {
    const saved = vi.fn()
    const updatedKey = createProviderKey({ rpm_limit: 42, concurrent_limit: 5 })
    endpointMocks.updateProviderKey.mockResolvedValue(updatedKey)
    const root = mountDialog(KeyFormDialog, {
      open: true,
      endpoint: null,
      editingKey: createProviderKey({ rpm_limit: 42, concurrent_limit: 3 }),
      providerId: 'provider-1',
      providerType: 'custom',
      availableApiFormats: ['openai:chat'],
      onSaved: saved,
    })
    await settle()

    const concurrentLimitInput = findInput(root, 'concurrent_limit')
    expect(concurrentLimitInput.value).toBe('3')
    expect(findInput(root, 'rpm_limit').value).toBe('42')

    updateInput(concurrentLimitInput, '5')
    await submit(root)

    const payload = lastUpdatePayload()
    expect(payload.concurrent_limit).toBe(5)
    expect(typeof payload.concurrent_limit).toBe('number')
    expect(payload.concurrent_limit).not.toBe('')
    expect(payload.rpm_limit).toBe(42)
    expect(saved).toHaveBeenCalledWith(updatedKey)
  })

  it('serializes cleared normal key concurrent_limit as null instead of an empty string', async () => {
    const root = mountDialog(KeyFormDialog, {
      open: true,
      endpoint: null,
      editingKey: createProviderKey({ rpm_limit: 24, concurrent_limit: 6 }),
      providerId: 'provider-1',
      providerType: 'custom',
      availableApiFormats: ['openai:chat'],
    })
    await settle()

    updateInput(findInput(root, 'concurrent_limit'), '')
    await submit(root)

    const payload = lastUpdatePayload()
    expect(payload).toHaveProperty('concurrent_limit', null)
    expect(payload.concurrent_limit).not.toBe('')
    expect(payload.rpm_limit).toBe(24)
  })

})
