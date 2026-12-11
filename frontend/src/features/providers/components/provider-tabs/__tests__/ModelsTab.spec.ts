import { beforeEach, describe, expect, it, vi } from 'vitest'
import { defineComponent, h, reactive } from 'vue'
import { flushPromises, mountComponent } from '@/tests/helpers/mount'

import ModelsTab from '../ModelsTab.vue'
import type { Model } from '@/api/endpoints'
import { findButton, makeModel, makeProvider } from '../../__tests__/modelFixtures'

const updateModel = vi.hoisted(() => vi.fn())
const toast = vi.hoisted(() => ({ success: vi.fn(), error: vi.fn() }))

vi.mock('@/api/endpoints/models', () => ({ updateModel }))
vi.mock('@/composables/useToast', () => ({ useToast: () => toast }))
vi.mock('@/composables/useClipboard', () => ({ useClipboard: () => ({ copyToClipboard: vi.fn() }) }))

const deepseek = makeModel({
  provider_model_name: 'deepseek-v4-flash', global_model_display_name: 'DeepSeek V4 Flash', effective_input_price: 1, effective_output_price: 2,
  effective_tiered_pricing: { tiers: [{ up_to: null, input_price_per_1m: 1, output_price_per_1m: 2, cache_creation_price_per_1m: 1.25, cache_read_price_per_1m: 0.1 }] },
})
const kimi = makeModel({ id: 'model-2', provider_model_name: 'kimi-k3', global_model_display_name: 'Kimi K3', effective_price_per_request: 0.00005 })

function mountTab(models: Model[] = [kimi, deepseek]) {
  const state = reactive({ models })
  const handlers = { onBatchAssign: vi.fn(), onEditModel: vi.fn() }
  const { root } = mountComponent(defineComponent({
    setup: () => () => h(ModelsTab, { provider: makeProvider(), models: state.models, ...handlers }),
  }), { withI18n: true })
  return { root, state, ...handlers }
}

beforeEach(() => vi.clearAllMocks())

describe('ModelsTab', () => {
  it('lists models by name with their prices and no selection controls', async () => {
    const { root } = mountTab()
    await flushPromises()
    const rows = [...root.querySelectorAll('tbody tr')].map(row => row.textContent ?? '')
    expect(rows).toHaveLength(2)
    expect(rows[0]).toContain('DeepSeek V4 Flash')
    expect(rows[0]).toContain('$1.00/$2.00')
    expect(rows[0]).toContain('$1.25/$0.10')
    expect(rows[1]).toContain('$5.00e-5')
    expect(root.querySelector('input[type="checkbox"], [role="checkbox"]')).toBeNull()
  })

  it('opens model association and editing, and toggles the active state', async () => {
    const { root, onBatchAssign, onEditModel } = mountTab([makeModel()])
    await flushPromises()
    findButton(root, '关联模型').click()
    expect(onBatchAssign).toHaveBeenCalledTimes(1)
    root.querySelector<HTMLButtonElement>('button[title="编辑"]')!.click()
    expect(onEditModel.mock.calls[0][0].id).toBe('model-1')

    root.querySelector<HTMLButtonElement>('button[title="点击停用"]')!.click()
    await flushPromises()
    expect(updateModel).toHaveBeenCalledWith('provider-1', 'model-1', { is_active: false })
    expect(toast.success).toHaveBeenCalledWith('模型已停用')
    expect(root.querySelector('button[title="点击启用"]')).toBeTruthy()
  })
})
