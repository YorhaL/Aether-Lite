import { beforeEach, describe, expect, it, vi } from 'vitest'
import { defineComponent, h, nextTick, ref } from 'vue'
import { flushPromises, mountComponent } from '@/tests/helpers/mount'

import type { Model } from '@/api/endpoints'
import ProviderModelFormDialog from '../ProviderModelFormDialog.vue'
import { findButton, makeGlobalModel, makeModel, typeInto } from './modelFixtures'

const modelMocks = vi.hoisted(() => ({ createModel: vi.fn(), updateModel: vi.fn(), getProviderModels: vi.fn() }))
const globalModelMocks = vi.hoisted(() => ({ createGlobalModel: vi.fn(), getGlobalModel: vi.fn(), listGlobalModels: vi.fn() }))

vi.mock('@/api/endpoints/models', () => modelMocks)
vi.mock('@/api/global-models', () => globalModelMocks)
vi.mock('@/composables/useToast', () => ({ useToast: () => ({ error: vi.fn(), success: vi.fn() }) }))

const inherited = {
  tiers: [{ up_to: null, input_price_per_1m: 5, output_price_per_1m: 30 }],
  processing_tiers: {
    priority: { price_multiplier: 2.5 },
    fast: { price_multiplier: 2 },
    hyperlane: { tiers: [{ up_to: null, input_price_per_1m: 8, output_price_per_1m: 48 }] },
  },
}
const editingModel = makeModel({
  id: 'provider-model-1', global_model_id: 'global-model-1', tiered_pricing: null, price_per_request: null,
  effective_price_per_request: 0.25, config: null, effective_tiered_pricing: inherited,
} as Partial<Model>)
const reopened = (override: Model['tiered_pricing']) => ({ ...editingModel, tiered_pricing: override, effective_tiered_pricing: override }) as Model

const $ = <T extends Element = HTMLInputElement>(selector: string) => document.body.querySelector<T>(selector)
const multiplier = (tier: string) => $(`[data-testid="processing-tier-multiplier-${tier}"]`)!
const settle = () => flushPromises(5)

async function mountDialog(model: Model | null = editingModel, tab = 'Token') {
  const open = ref(false)
  mountComponent(defineComponent({ setup: () => () => h(ProviderModelFormDialog, { open: open.value, providerId: 'provider-1', editingModel: model }) }))
  open.value = true
  await settle()
  findButton(document.body, tab).click()
  await nextTick()
}

async function save() {
  findButton(document.body, '保存').click()
  await settle()
  return modelMocks.updateModel.mock.calls[0][2]
}

beforeEach(() => {
  vi.clearAllMocks()
  document.body.innerHTML = ''
  modelMocks.updateModel.mockResolvedValue(editingModel)
  globalModelMocks.getGlobalModel.mockResolvedValue({ ...makeGlobalModel('global-model-1', 'gpt-test'), default_tiered_pricing: inherited })
})

describe('ProviderModelFormDialog pricing', () => {
  it('shows inherited processing tiers grouped and saves nothing when untouched', async () => {
    await mountDialog()
    expect(document.body.textContent).toContain('选择计费模式')
    expect($('[data-processing-tier="standard"]')).not.toBeNull()
    expect($('[data-processing-tier="hyperlane"]')).not.toBeNull()
    expect($('[data-processing-tier-group="fast"]')).not.toBeNull()
    expect(multiplier('priority').value).toBe('2.5')
    expect(multiplier('fast').value).toBe('2')

    const payload = await save()
    for (const key of ['tiered_pricing', 'price_per_request', 'config']) expect(payload).not.toHaveProperty(key)
  })

  it('creates a Provider price override only for the edited inherited tier', async () => {
    await mountDialog()
    typeInto(multiplier('priority'), '3')
    await nextTick()
    const payload = await save()
    expect(payload.tiered_pricing).toEqual({ processing_tiers: { priority: { price_multiplier: 3 } } })
    expect(payload).not.toHaveProperty('price_per_request')
  })

  it('reopens a processing-only override with inherited Standard and keeps the next save partial', async () => {
    await mountDialog(reopened({ processing_tiers: { priority: { price_multiplier: 3 } } }))
    expect(globalModelMocks.getGlobalModel).toHaveBeenCalledWith('global-model-1')
    expect($('input[aria-label="Standard 阶梯 1 输入价格（美元/百万 Token）"]')?.value).toBe('5')
    expect(multiplier('priority').value).toBe('3')
    expect(multiplier('fast').value).toBe('2')
    typeInto(multiplier('priority'), '4')
    await nextTick()
    expect((await save()).tiered_pricing).toEqual({ processing_tiers: { priority: { price_multiplier: 4 } } })
  })

  it('edits the per-request override through the billing-mode tabs', async () => {
    await mountDialog(editingModel, '按次')
    typeInto($('input[placeholder="留空使用全局模型默认值"]')!, '0.5')
    await nextTick()
    const payload = await save()
    expect(payload.price_per_request).toBe(0.5)
    expect(payload).not.toHaveProperty('tiered_pricing')
  })

  it('enables the Provider image capability when the Image tab is selected', async () => {
    await mountDialog(editingModel, '图片')
    const payload = await save()
    expect(payload.supports_image_generation).toBe(true)
    expect(payload).not.toHaveProperty('tiered_pricing')
  })
})

describe('ProviderModelFormDialog create', () => {
  it('creates a manual global model and links it without a Provider override', async () => {
    globalModelMocks.listGlobalModels.mockResolvedValue({ models: [] })
    modelMocks.getProviderModels.mockResolvedValue([])
    globalModelMocks.createGlobalModel.mockResolvedValue(makeGlobalModel('gm-new', 'intranet-v1'))
    await mountDialog(null)
    expect(globalModelMocks.listGlobalModels).toHaveBeenCalledWith({ limit: 1000, is_active: true })
    findButton(document.body, '手动添加').click()
    await nextTick()
    typeInto($('#manual-global-model-name')!, 'intranet-v1')
    await nextTick()
    expect($('#provider-model-name')!.value).toBe('intranet-v1')
    findButton(document.body, '添加').click()
    await settle()
    expect(globalModelMocks.createGlobalModel).toHaveBeenCalledWith(expect.objectContaining({ name: 'intranet-v1', display_name: 'intranet-v1', is_active: true }))
    expect(modelMocks.createModel).toHaveBeenCalledWith('provider-1', expect.objectContaining({
      global_model_id: 'gm-new', provider_model_name: 'intranet-v1', tiered_pricing: undefined, price_per_request: undefined, is_active: true,
    }))
  })
})
