import { beforeEach, describe, expect, it, vi } from 'vitest'
import { defineComponent, h, nextTick, ref, type Component } from 'vue'
import { flushPromises, mountComponent } from '@/tests/helpers/mount'

import ModelMappingDialog from '../ModelMappingDialog.vue'
import type { ProviderModelAlias } from '@/api/endpoints'
import { updateModel } from '@/api/endpoints/models'
import { groupAliases } from '../../utils/modelMappingScope'
import { findButton, makeEndpoint, makeModel, typeInto } from './modelFixtures'

const fetchUpstreamModels = vi.hoisted(() => vi.fn())

vi.mock('@/components/ui', async () => (await import('@/tests/helpers/uiStubs')).createUiStubs())
vi.mock('@/components/common/MultiSelect.vue', async () => {
  const { defineComponent, h } = await import('vue')
  return {
    default: defineComponent({
      props: { options: { type: Array, default: () => [] } },
      emits: ['update:modelValue'],
      setup: (props, { emit }) => () => h('div', (props.options as Array<{ value: string; label: string }>).map(option =>
        h('button', { type: 'button', 'data-endpoint-id': option.value, onClick: () => emit('update:modelValue', [option.value]) }, option.label))),
    }),
  }
})
vi.mock('@/api/endpoints/models', () => ({ updateModel: vi.fn().mockResolvedValue(undefined) }))
vi.mock('@/composables/useToast', () => ({ useToast: () => ({ error: vi.fn(), success: vi.fn(), warning: vi.fn() }) }))
vi.mock('../../composables/useUpstreamModelsCache', () => ({ fetchUpstreamModels }))

const chat = makeEndpoint('endpoint-chat', 'openai:chat')
const responses = makeEndpoint('endpoint-responses', 'openai:responses')
const sol = (mappings: ProviderModelAlias[] = []) =>
  makeModel({ id: 'model-sol', provider_model_name: 'gpt-5.6-sol', global_model_display_name: 'GPT-5.6 Sol', provider_model_mappings: mappings })
const luna = (scope: Partial<ProviderModelAlias>) => ({ name: 'gpt-5.6-luna', priority: 1, ...scope })

/** Mounts closed then opens, like the tab does; edits the first alias group of `models[0]` when `edit` is set. */
async function openDialog(props: Record<string, unknown>, edit = false) {
  const open = ref(false)
  const models = props.models as ReturnType<typeof sol>[]
  const { root } = mountComponent(defineComponent({
    setup: () => () => h(ModelMappingDialog as Component, {
      providerId: 'provider-1',
      ...props,
      editingGroup: edit ? groupAliases(models)[0] : null,
      open: open.value,
      'onUpdate:open': (value: boolean) => { open.value = value },
    }),
  }))
  open.value = true
  await flushPromises(3)
  return root
}

const clickEndpoint = async (root: HTMLElement, id: string) => {
  root.querySelector<HTMLButtonElement>(`[data-endpoint-id="${id}"]`)?.click()
  await nextTick()
}
async function save(root: HTMLElement) {
  findButton(root, '保存映射').click()
  await vi.waitFor(() => expect(updateModel).toHaveBeenCalledTimes(1))
  return vi.mocked(updateModel).mock.calls[0][2]
}

beforeEach(() => {
  vi.mocked(updateModel).mockClear()
  fetchUpstreamModels.mockReset()
})

describe('ModelMappingDialog', () => {
  it('fetches upstream models on open and forces a refresh from the picker', async () => {
    fetchUpstreamModels.mockResolvedValue({ models: [] })
    const root = await openDialog({ models: [sol()], hasAutoFetchKey: true })
    expect(fetchUpstreamModels).toHaveBeenCalledWith('provider-1', undefined, false)

    fetchUpstreamModels.mockResolvedValue({ models: [{ id: 'gpt-old' }] })
    root.querySelector<HTMLButtonElement>('[title="从提供商获取模型"]')!.click()
    await vi.waitFor(() => expect(root.textContent).toContain('gpt-old'))
    expect(fetchUpstreamModels).toHaveBeenLastCalledWith('provider-1', undefined, true)

    fetchUpstreamModels.mockResolvedValue({ models: [{ id: 'gpt-6-astra' }] })
    root.querySelector<HTMLButtonElement>('[title="刷新上游模型"]')!.click()
    await vi.waitFor(() => expect(root.textContent).toContain('gpt-6-astra'))
    expect(root.textContent).not.toContain('gpt-old')
  })

  it.each([
    ['saves a new custom provider model name', [], 1],
    ['rejects a name that already maps in an overlapping scope', [luna({})], 0],
  ])('%s', async (_, mappings, calls) => {
    const root = await openDialog({ models: [sol(mappings)], preselectedModelId: 'model-sol' })
    typeInto(root.querySelector('input') as HTMLInputElement, 'gpt-5.6-luna')
    await nextTick()
    ;(root.querySelector('.border-dashed') as HTMLElement).click()
    await nextTick()
    findButton(root, '添加映射').click()
    await flushPromises(3)
    expect(updateModel).toHaveBeenCalledTimes(calls)
    if (calls) expect(vi.mocked(updateModel).mock.calls[0][2]).toEqual({ provider_model_mappings: [luna({})] })
  })

  it('returns to all requests when a compact mapping switches away from Responses', async () => {
    const root = await openDialog({ endpoints: [responses, chat], models: [sol([luna({ endpoint_ids: [responses.id], operations: ['compact'] })])] }, true)
    expect(root.textContent).toContain('仅会话压缩')
    await clickEndpoint(root, chat.id)
    expect(root.querySelector('[role="radio"][aria-checked="true"]')?.textContent).toContain('所有请求')
    expect(await save(root)).toEqual({ provider_model_mappings: [luna({ endpoint_ids: [chat.id] })] })
  })

  it('preserves an edited compact scope when endpoint capabilities are unavailable', async () => {
    const mapping = luna({ endpoint_ids: ['endpoint-responses'], operations: ['compact'] })
    const root = await openDialog({ endpoints: [], models: [sol([mapping])] }, true)
    expect(await save(root)).toEqual({ provider_model_mappings: [mapping] })
  })

  it('normalizes and replaces an edited compact operation scope', async () => {
    const root = await openDialog({ endpoints: [responses], models: [sol([luna({ endpoint_ids: [responses.id], operations: ['Compact'] })])] }, true)
    findButton(root, '所有请求').click()
    await nextTick()
    findButton(root, '仅会话压缩').click()
    await nextTick()
    expect(await save(root)).toEqual({ provider_model_mappings: [luna({ endpoint_ids: [responses.id], operations: ['compact'] })] })
  })
})
