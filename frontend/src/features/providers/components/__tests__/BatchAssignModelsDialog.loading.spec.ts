import { beforeEach, describe, expect, it, vi } from 'vitest'
import { defineComponent, h, ref } from 'vue'
import { flushPromises, mountComponent } from '@/tests/helpers/mount'

import BatchAssignModelsDialog from '../BatchAssignModelsDialog.vue'
import { findButton, makeGlobalModel, makeKey, makeModel, typeInto } from './modelFixtures'

const getGlobalModels = vi.hoisted(() => vi.fn())
const fetchUpstreamModels = vi.hoisted(() => vi.fn())
const endpointMocks = vi.hoisted(() => ({
  getProviderModels: vi.fn(), getProviderKeys: vi.fn(), batchAssignModelsToProvider: vi.fn(), deleteModel: vi.fn(),
}))

vi.mock('@/api/endpoints/global-models', () => ({ getGlobalModels }))
vi.mock('@/api/endpoints', () => endpointMocks)
vi.mock('@/composables/useToast', () => ({ useToast: () => ({ error: vi.fn(), success: vi.fn(), warning: vi.fn() }) }))
vi.mock('@/composables/useConfirm', () => ({ useConfirm: () => ({ confirmWarning: vi.fn().mockResolvedValue(true) }) }))
vi.mock('@/features/providers/composables/useUpstreamModelsCache', () => ({ fetchUpstreamModels }))
vi.mock('@/features/models/components/GlobalModelFormDialog.vue', async () => {
  const { defineComponent, h } = await import('vue')
  return {
    default: defineComponent({
      props: { open: Boolean },
      emits: ['success'],
      setup: (props, { emit }) => () => props.open
        ? h('button', { 'data-testid': 'global-model-form-dialog-stub', onClick: () => emit('success') }, 'submit')
        : null,
    }),
  }
})
vi.mock('@/components/ui/dialog/Dialog.vue', async () => ({ default: (await import('@/tests/helpers/uiStubs')).DialogStub }))
vi.mock('@/components/ui', async () => {
  const { defineComponent, h } = await import('vue')
  return (await import('@/tests/helpers/uiStubs')).createUiStubs({
    DropdownMenuItem: defineComponent({ emits: ['select'], setup: (_, { emit, slots }) => () => h('button', { onClick: () => emit('select') }, slots.default?.()) }),
  })
})

const settle = () => flushPromises(5)
const catalog = [makeGlobalModel('gm-zeta', 'zeta-model', 'Zeta'), makeGlobalModel('gm-alpha', 'alpha-model', 'Alpha'), makeGlobalModel('gm-mu', 'mu-model', 'Mu')]
const linked = (...ids: string[]) => ids.map(id => makeModel({ id: `pm-${id}`, global_model_id: id }))

beforeEach(() => {
  vi.clearAllMocks()
  getGlobalModels.mockResolvedValue({ models: catalog, total: 3 })
  endpointMocks.getProviderModels.mockResolvedValue(linked('gm-mu'))
  endpointMocks.getProviderKeys.mockResolvedValue([])
})

async function mountDialog() {
  const open = ref(true)
  const { root } = mountComponent(defineComponent({
    setup: () => () => open.value
      ? h(BatchAssignModelsDialog, { open: true, providerId: 'provider-1', 'onUpdate:open': (value: boolean) => { open.value = value } })
      : null,
  }))
  await settle()
  return { root, open }
}

const visible = (root: HTMLElement) =>
  [...root.querySelectorAll('[data-testid^="batch-assign-model-"]')].map(node => node.getAttribute('data-testid')!.replace('batch-assign-model-', ''))
const click = async (root: HTMLElement, id: string) => {
  root.querySelector<HTMLElement>(`[data-testid="batch-assign-model-${id}"]`)!.click()
  await settle()
}
const isChecked = (root: HTMLElement, id: string) => !!root.querySelector(`[data-testid="batch-assign-model-${id}"] .bg-primary`)

describe('BatchAssignModelsDialog', () => {
  it('loads catalog, associations and keys, pinning saved associations first', async () => {
    const { root } = await mountDialog()
    expect(getGlobalModels).toHaveBeenCalledWith({ limit: 1000 })
    expect(endpointMocks.getProviderModels).toHaveBeenCalledWith('provider-1')
    expect(endpointMocks.getProviderKeys).toHaveBeenCalledWith('provider-1')
    expect(visible(root)).toEqual(['gm-mu', 'gm-alpha', 'gm-zeta'])
  })

  it('unpins a saved model when unchecked and keeps new checks in name order, including search results', async () => {
    const { root } = await mountDialog()
    await click(root, 'gm-mu')
    expect(visible(root)).toEqual(['gm-alpha', 'gm-mu', 'gm-zeta'])
    expect(isChecked(root, 'gm-mu')).toBe(false)
    await click(root, 'gm-mu')
    await click(root, 'gm-zeta')
    expect(isChecked(root, 'gm-zeta')).toBe(true)
    typeInto(root.querySelector('input')!, 'model')
    await settle()
    expect(visible(root)).toEqual(['gm-mu', 'gm-alpha', 'gm-zeta'])
    typeInto(root.querySelector('input')!, 'zeta')
    await settle()
    expect(visible(root)).toEqual(['gm-zeta'])
  })

  it('saves additions and removals, then pins the new association when reopened', async () => {
    endpointMocks.batchAssignModelsToProvider.mockResolvedValue({ success: [{ global_model_id: 'gm-zeta' }], errors: [] })
    const { root, open } = await mountDialog()
    await click(root, 'gm-zeta')
    await click(root, 'gm-mu')
    findButton(root, '保存').click()
    await settle()
    expect(endpointMocks.deleteModel).toHaveBeenCalledWith('provider-1', 'pm-gm-mu')
    expect(endpointMocks.batchAssignModelsToProvider).toHaveBeenCalledWith('provider-1', ['gm-zeta'])
    expect(open.value).toBe(false)

    endpointMocks.getProviderModels.mockResolvedValue(linked('gm-mu', 'gm-zeta'))
    open.value = true
    await settle()
    expect(visible(root)).toEqual(['gm-mu', 'gm-zeta', 'gm-alpha'])
  })

  it('selects catalog models matching a key\'s upstream models', async () => {
    endpointMocks.getProviderKeys.mockResolvedValue([makeKey({ id: 'key-9', name: 'Matcher' })])
    fetchUpstreamModels.mockResolvedValue({ models: [{ id: ' alpha-model ' }, { id: 'unknown' }] })
    const { root } = await mountDialog()
    findButton(root, 'Matcher').click()
    await settle()
    expect(fetchUpstreamModels).toHaveBeenCalledWith('provider-1', 'key-9', true)
    expect(isChecked(root, 'gm-alpha')).toBe(true)
    expect(isChecked(root, 'gm-zeta')).toBe(false)
  })

  it('refreshes the catalog after a model is created from the nested dialog', async () => {
    const { root } = await mountDialog()
    getGlobalModels.mockResolvedValue({ models: [...catalog, makeGlobalModel('gm-new', 'new-model', 'New')], total: 4 })
    root.querySelector<HTMLButtonElement>('[data-testid="batch-assign-create-model"]')!.click()
    await settle()
    root.querySelector<HTMLButtonElement>('[data-testid="global-model-form-dialog-stub"]')!.click()
    await settle()
    expect(getGlobalModels).toHaveBeenCalledTimes(2)
    expect(visible(root)).toEqual(['gm-mu', 'gm-alpha', 'gm-new', 'gm-zeta'])
  })
})
