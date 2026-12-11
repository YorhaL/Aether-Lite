import { beforeEach, describe, expect, it, vi } from 'vitest'
import { flushPromises, mountComponent } from '@/tests/helpers/mount'

import KeyAllowedModelsEditDialog from '../KeyAllowedModelsEditDialog.vue'
import { findButton, makeKey, makeModel } from './modelFixtures'

const endpointMocks = vi.hoisted(() => ({ getProviderModels: vi.fn(), updateProviderKey: vi.fn() }))
const fetchUpstreamModels = vi.hoisted(() => vi.fn())

vi.mock('@/api/endpoints', () => endpointMocks)
vi.mock('@/composables/useToast', () => ({ useToast: () => ({ error: vi.fn(), success: vi.fn(), warning: vi.fn() }) }))
vi.mock('@/composables/useConfirm', () => ({ useConfirm: () => ({ confirmWarning: vi.fn().mockResolvedValue(true) }) }))
vi.mock('@/features/providers/composables/useUpstreamModelsCache', () => ({ fetchUpstreamModels }))
vi.mock('@/components/ui', async () => (await import('@/tests/helpers/uiStubs')).createUiStubs())

beforeEach(() => {
  vi.clearAllMocks()
  endpointMocks.getProviderModels.mockResolvedValue([
    makeModel({ provider_model_name: 'gpt-5', global_model_name: 'gpt-5', global_model_display_name: 'GPT-5' }),
    makeModel({ id: 'model-2', provider_model_name: 'gpt-6' }),
  ])
  fetchUpstreamModels.mockResolvedValue({ models: [{ id: 'gpt-up', api_formats: ['openai:chat'] }] })
})

const mount = (overrides = {}) => mountComponent(KeyAllowedModelsEditDialog, {
  props: { open: true, apiKey: makeKey({ allowed_models: ['gpt-5', 'legacy'], ...overrides }), providerId: 'provider-1' },
}).root
const row = (root: HTMLElement, text: string) =>
  [...root.querySelectorAll<HTMLElement>('.rounded.cursor-pointer, .rounded.opacity-80')].find(node => node.textContent?.includes(text))!

describe('KeyAllowedModelsEditDialog', () => {
  it('loads saved permissions and keeps unknown selections as custom models', async () => {
    const root = mount()
    await flushPromises(5)
    expect(endpointMocks.getProviderModels).toHaveBeenCalledWith('provider-1', { limit: 1000 })
    expect(fetchUpstreamModels).not.toHaveBeenCalled()
    expect(root.textContent).toContain('提供商模型')
    expect(root.textContent).toContain('自定义模型')
    expect(root.textContent).toContain('已选 2 个')
  })

  it('locks provider models selected in auto-fetch mode and saves both lists', async () => {
    const root = mount({ auto_fetch_models: true, allowed_models: [], locked_models: [] })
    await flushPromises(5)
    expect(fetchUpstreamModels).toHaveBeenCalledWith('provider-1', 'key-1', false)
    expect(root.textContent).toContain('gpt-up')

    row(root, 'gpt-6').click()
    row(root, 'gpt-up').click()
    await flushPromises()
    findButton(root, '保存').click()
    await flushPromises()
    expect(endpointMocks.updateProviderKey).toHaveBeenCalledWith('key-1', { allowed_models: ['gpt-6'], locked_models: ['gpt-6'] })
  })
})
