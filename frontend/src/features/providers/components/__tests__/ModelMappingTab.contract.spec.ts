import { describe, expect, it, vi } from 'vitest'
import { flushPromises, mountComponent } from '@/tests/helpers/mount'

import ModelMappingTab from '../provider-tabs/ModelMappingTab.vue'
import { updateModel } from '@/api/endpoints/models'
import { findButton, makeModel, makeProvider } from './modelFixtures'

vi.mock('@/api/endpoints/models', () => ({ updateModel: vi.fn().mockResolvedValue(undefined) }))
vi.mock('@/composables/useToast', () => ({ useToast: () => ({ error: vi.fn(), success: vi.fn() }) }))
vi.mock('@/components/common/AlertDialog.vue', async () => {
  const { defineComponent, h } = await import('vue')
  return {
    default: defineComponent({
      props: { modelValue: Boolean },
      emits: ['confirm'],
      setup: (props, { emit }) => () => props.modelValue ? h('button', { onClick: () => emit('confirm') }, 'confirm-delete') : null,
    }),
  }
})

const mount = (props: Record<string, unknown>) =>
  mountComponent(ModelMappingTab, { props: { provider: makeProvider(), models: [], loading: false, ...props }, withI18n: true }).root

describe('ModelMappingTab', () => {
  it('keeps the module visible when a legacy or malformed preview reaches the component', () => {
    const root = mount({ mappingPreview: { message: 'demo', demo_mode: true } })
    expect(root.textContent).toContain('模型映射')
    expect(root.textContent).toContain('暂无模型映射')
  })

  it('lists exact groups before regex previews and deletes only the chosen group', async () => {
    const model = makeModel({
      global_model_display_name: 'Zeta',
      provider_model_mappings: [{ name: 'a', priority: 1 }, { name: 'b', priority: 1, operations: ['compact'] }],
    })
    const root = mount({
      models: [model],
      mappingPreview: {
        provider_id: 'provider-1', provider_name: 'p', total_keys: 1, total_matches: 1, truncated: false,
        keys: [{
          key_id: 'k1', key_name: 'Key One', masked_key: 'sk-1', allowed_models: [],
          matching_global_models: [{ global_model_id: 'gm-a', global_model_name: 'alpha', display_name: 'Alpha', matched_models: [{ allowed_model: 'alpha-1', mapping_pattern: 'alpha-.*' }] }],
        }],
      },
    })
    expect([...root.querySelectorAll('.font-semibold.text-sm.truncate')].map(node => node.textContent)).toEqual(['Zeta', 'Zeta', 'Alpha'])
    expect(root.textContent).toContain('alpha-.*')

    root.querySelector<HTMLButtonElement>('button[title="删除映射"]')!.click()
    await flushPromises()
    findButton(root, 'confirm-delete').click()
    await flushPromises()
    expect(updateModel).toHaveBeenCalledWith('provider-1', 'model-1', { provider_model_mappings: [{ name: 'b', priority: 1, operations: ['compact'] }] })
  })
})
