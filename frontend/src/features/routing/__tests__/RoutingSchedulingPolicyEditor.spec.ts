import { describe, expect, it, vi } from 'vitest'
import { h, nextTick, ref } from 'vue'
import { mountComponent } from '@/tests/helpers/mount'
import type { GlobalModelResponse } from '@/api/global-models'
import RoutingSchedulingPolicyEditor from '../components/RoutingSchedulingPolicyEditor.vue'
import { createEmptyRoutingGroupConfig, getDefaultModelPolicy, getModelPolicy, type RoutingGroupConfig } from '../utils/routingPolicy'
import { createSchedulingPolicy, getModelScheduling, readSchedulingPolicies, writeSchedulingPolicies } from '../utils/schedulingPolicies'

type Mode = 'fixed_order' | 'load_balance' | 'cache_affinity'

/** Config with one model-specific configuration per spec, plus an optional legacy all-model fallback. */
function configWith(specs: Array<[string[], Mode]>, fallback?: Mode): RoutingGroupConfig {
  const base = createEmptyRoutingGroupConfig()
  const entries = specs.map(([models, schedulingMode]) => ({ ...createSchedulingPolicy(base), models, schedulingMode }))
  return writeSchedulingPolicies(base, fallback ? [...entries, { ...createSchedulingPolicy(base, 'all'), schedulingMode: fallback }] : entries)
}

async function flush() {
  await nextTick()
  await new Promise(resolve => setTimeout(resolve, 0))
  await nextTick()
}

function mountEditor(initial = createEmptyRoutingGroupConfig(), initialSelection?: { id?: string | null; scope: 'all' | 'selected'; modelNames: string[] }) {
  const config = ref(initial)
  const valid = ref(true)
  const disabled = ref(false)
  const loading = ref(false)
  const error = ref<string | null>(null)
  const reload = vi.fn()
  const selection = vi.fn()
  const editor = ref<InstanceType<typeof RoutingSchedulingPolicyEditor> | null>(null)
  const models = ref(['a', 'b', 'c'].map(name => ({ id: `id-${name}`, name: `model-${name}`, display_name: `模型 ${name.toUpperCase()}` })) as GlobalModelResponse[])
  const { root } = mountComponent({
    setup: () => () => h(RoutingSchedulingPolicyEditor, {
      ref: editor,
      initialSelection,
      config: config.value,
      disabled: disabled.value,
      globalModels: models.value,
      loadingModels: loading.value,
      modelsError: error.value,
      'onUpdate:config': (value: RoutingGroupConfig) => { config.value = value },
      onValidityChange: (value: boolean) => { valid.value = value },
      onReloadModels: reload,
      onSelectionChange: selection,
    }),
  })
  const control = <T extends HTMLElement>(label: string, scope: ParentNode = document.body): T => {
    const element = scope.querySelector<T>(`[aria-label="${label}"]`)
    if (!element) throw new Error(`Missing control: ${label}`)
    return element
  }
  const query = (label: string) => document.querySelector(`[aria-label="${label}"]`)
  const click = async (label: string, scope?: ParentNode) => { control<HTMLButtonElement>(label, scope).click(); await flush() }
  const clickText = async (text: string, scope: ParentNode = root) => {
    const button = [...scope.querySelectorAll<HTMLButtonElement>('button')].find(item => item.textContent?.trim() === text)
    if (!button) throw new Error(`Missing button: ${text}`)
    button.click()
    await flush()
  }
  /** Opens the portal tooltip of the strategy help and returns its text. */
  const hint = async () => {
    const button = control<HTMLButtonElement>('调度策略说明')
    button.click()
    await flush()
    const text = document.querySelector('[role="tooltip"]')?.textContent ?? ''
    button.click()
    await flush()
    return text
  }
  const card = (index: number) => control(`调度配置 ${index}`, root)
  /** Opens the model popover of the selected configuration (switching to per-model scope first). */
  const openModels = async () => {
    if (control('全部模型').getAttribute('aria-pressed') === 'true') await click('区分模型')
    if (!query('编辑适用模型')) {
      const selected = root.querySelector('[aria-label^="选择调度配置 "][aria-pressed="true"]')!.closest('section')!
      await click('编辑模型', selected)
    }
    return control('编辑适用模型')
  }
  const toggleModel = async (model: string) => { control<HTMLInputElement>(`选择模型 ${model}`, await openModels()).click(); await flush() }
  const search = async (value: string) => {
    const input = control<HTMLInputElement>('搜索全局模型')
    input.value = value
    input.dispatchEvent(new Event('input', { bubbles: true }))
    await flush()
  }
  const scheduling = (model: string) => getModelScheduling(config.value, model).scheduling_mode
  const entries = () => readSchedulingPolicies(config.value)
  return { root, config, valid, disabled, loading, error, models, reload, selection, editor, control, query, click, clickText, card, hint, openModels, toggleModel, search, scheduling, entries }
}

describe('RoutingSchedulingPolicyEditor', () => {
  it('starts with one all-model configuration that edits the default scheduling and ranking', async () => {
    const initial = createEmptyRoutingGroupConfig()
    initial.default_policy.priority_mode = 'global_key'
    initial.model_policies = [{ ...getDefaultModelPolicy(initial), key_priority_overrides: { legacy: 3 } }]
    const view = mountEditor(initial)
    expect(view.control('调度范围').getAttribute('role')).toBe('group')
    expect(view.control('全部模型').getAttribute('aria-pressed')).toBe('true')
    expect(view.root.textContent).toContain('全局配置')
    expect(view.query('添加调度配置')).toBeNull()
    expect(view.query('编辑模型')).toBeNull()
    expect(view.valid.value).toBe(true)
    expect(view.selection).toHaveBeenLastCalledWith(expect.objectContaining({ scope: 'all', modelNames: [], priorityMode: 'provider', schedulingMode: 'cache_affinity' }))
    expect(await view.hint()).toContain('缓存亲和：')
    await view.clickText('固定顺序')
    expect(view.config.value.default_policy).toMatchObject({ priority_mode: 'provider', scheduling_mode: 'fixed_order' })
    expect(view.scheduling('future-model')).toBe('fixed_order')
    expect(getDefaultModelPolicy(view.config.value).key_priority_overrides).toEqual({ legacy: 3 })
    expect(await view.hint()).toContain('固定顺序：')
    view.editor.value!.updateSelectedPolicy({ ...getDefaultModelPolicy(view.config.value), provider_priority_overrides: { provider: 4 } })
    await flush()
    expect(getDefaultModelPolicy(view.config.value).provider_priority_overrides).toEqual({ provider: 4 })
    expect(view.selection).toHaveBeenLastCalledWith(expect.objectContaining({ policy: expect.objectContaining({ provider_priority_overrides: { provider: 4 } }) }))
  })

  it('switches to per-model scope inheriting settings, and restores each scope draft', async () => {
    const view = mountEditor()
    view.config.value.default_policy.max_transfer_count = 9
    await view.clickText('负载均衡')
    view.editor.value!.updateSelectedPolicy({ ...getDefaultModelPolicy(view.config.value), provider_priority_overrides: { provider: 7 } })
    await view.click('区分模型')
    expect(view.valid.value).toBe(false)
    expect(view.selection).toHaveBeenLastCalledWith(expect.objectContaining({ policy: null, scope: 'selected', modelNames: [] }))
    view.editor.value!.updateSelectedPolicy({ ...getDefaultModelPolicy(view.config.value), provider_priority_overrides: { ignored: 1 } })
    await flush()
    expect(view.config.value.model_policies.some(policy => policy.provider_priority_overrides.ignored)).toBe(false)
    await view.toggleModel('model-a')
    expect(view.valid.value).toBe(true)
    expect(view.scheduling('model-a')).toBe('load_balance')
    expect(getModelPolicy(view.config.value, 'model-a').provider_priority_overrides).toEqual({ provider: 7 })
    expect(view.scheduling('new-model')).toBe('cache_affinity')
    expect(view.config.value.default_policy.max_transfer_count).toBe(9)
    await view.clickText('固定顺序')
    await view.click('全部模型')
    expect(view.config.value.rules).toEqual([])
    expect(view.config.value.model_policies.map(policy => policy.model)).toEqual(['*'])
    expect(view.scheduling('new-model')).toBe('load_balance')
    await view.click('区分模型')
    expect(view.entries()[0].models).toEqual(['model-a'])
    expect(view.scheduling('model-a')).toBe('fixed_order')
  })

  it.each([
    ['the first model configuration', configWith([[['model-a'], 'fixed_order'], [['model-b'], 'load_balance']]), 'fixed_order'],
    ['the legacy fallback', configWith([[['model-a'], 'fixed_order']], 'load_balance'), 'load_balance'],
  ] as const)('uses %s when first switching mixed configurations to all models', async (_name, initial, expected) => {
    const view = mountEditor(initial)
    const before = view.entries().map(entry => entry.models)
    await view.click('全部模型')
    expect(view.entries()).toEqual([expect.objectContaining({ scope: 'all', models: [], schedulingMode: expected })])
    expect(view.config.value.rules).toEqual([])
    expect(view.scheduling('model-a')).toBe(expected)
    await view.click('区分模型')
    expect(view.entries().map(entry => entry.models)).toEqual(before)
    expect(view.scheduling('model-a')).toBe('fixed_order')
  })

  it('selects, expands and collapses configuration cards and edits only the selected one', async () => {
    const initial = configWith([[['model-a', 'model-c'], 'fixed_order'], [['model-b'], 'load_balance']])
    const [first, second] = readSchedulingPolicies(initial)
    const view = mountEditor(initial)
    expect(view.control('选择调度配置 1').textContent).toContain('模型 A +1')
    expect(view.control('选择调度配置 1').getAttribute('aria-expanded')).toBe('true')
    expect(view.control('已配置模型').querySelector('[title="model-c"]')?.textContent).toBe('模型 C')
    expect(view.card(2).querySelector('[aria-label="调度策略"]')).toBeNull()
    expect(await view.hint()).toContain('固定顺序：')
    await view.click('选择调度配置 1')
    expect(view.control('选择调度配置 1').getAttribute('aria-expanded')).toBe('false')
    expect(view.control('选择调度配置 1').getAttribute('aria-pressed')).toBe('true')
    view.editor.value!.updateSelectedPolicy({ ...first.policy, provider_priority_overrides: { shared: 3 } })
    await flush()
    expect(getModelPolicy(view.config.value, 'model-c').provider_priority_overrides).toEqual({ shared: 3 })
    expect(getModelPolicy(view.config.value, 'model-b').provider_priority_overrides).toEqual({})
    await view.click('选择调度配置 2')
    expect(view.selection).toHaveBeenLastCalledWith(expect.objectContaining({ id: second.id, modelNames: ['model-b'], schedulingMode: 'load_balance' }))
    expect(await view.hint()).toContain('负载均衡：')
    await view.clickText('缓存亲和', view.card(2))
    expect(view.control('选择调度配置 2').textContent).toContain('缓存亲和')
    expect(view.scheduling('model-b')).toBe('cache_affinity')
    expect(view.scheduling('model-a')).toBe('fixed_order')
    await view.click('删除调度配置 1')
    expect(view.config.value.model_policies.map(policy => policy.model)).toEqual(['model-b'])
    expect(view.selection).toHaveBeenLastCalledWith(expect.objectContaining({ id: second.id }))
  })

  it('shows the legacy fallback as a model-less default card', async () => {
    const view = mountEditor(configWith([[['model-a'], 'fixed_order']], 'cache_affinity'))
    expect(view.control('选择调度配置 2').textContent).toContain('默认配置')
    await view.click('选择调度配置 2')
    expect(view.card(2).querySelector('[aria-label="编辑模型"]')).toBeNull()
    expect(view.control('当前配置的适用模型').textContent).toContain('未单独指定的模型')
    await view.clickText('负载均衡')
    expect(view.scheduling('model-a')).toBe('fixed_order')
    expect(view.scheduling('model-b')).toBe('load_balance')
    await view.click('删除调度配置 1')
    expect(view.control('全部模型').getAttribute('aria-pressed')).toBe('true')
    expect(view.config.value.rules).toEqual([])
    await view.click('区分模型')
    expect(view.entries()).toHaveLength(1)
    expect(view.valid.value).toBe(false)
  })

  it.each([
    [{ id: 'stale-id', scope: 'selected' as const, modelNames: ['model-c', 'model-b'] }, configWith([[['model-a'], 'fixed_order'], [['model-b', 'model-c'], 'load_balance']])],
    [{ id: 'stale-default', scope: 'all' as const, modelNames: [] }, configWith([[['model-a'], 'fixed_order']], 'cache_affinity')],
  ])('restores the previously chosen configuration %#', (initialSelection, initial) => {
    const view = mountEditor(initial, initialSelection)
    expect(view.control('选择调度配置 2').getAttribute('aria-pressed')).toBe('true')
    expect(view.selection).toHaveBeenLastCalledWith(expect.objectContaining({ scope: initialSelection.scope, modelNames: [...initialSelection.modelNames].sort() }))
  })

  it('picks models in a popover that searches, bulk-selects and blocks models owned elsewhere', async () => {
    const view = mountEditor(configWith([[['model-a'], 'fixed_order']]))
    const picker = await view.openModels()
    expect(view.control<HTMLInputElement>('选择模型 model-a', picker).checked).toBe(true)
    await view.search('模型 B')
    expect(picker.querySelector('[aria-label="选择模型 model-a"]')).toBeNull()
    await view.click('全选搜索结果', picker)
    expect(view.entries()[0].models).toEqual(['model-a', 'model-b'])
    await view.click('全选搜索结果', picker)
    expect(view.entries()[0].models).toEqual(['model-a'])
    await view.click('完成选择', picker)
    expect(view.query('编辑适用模型')).toBeNull()
    await vi.waitFor(() => expect(document.activeElement).toBe(view.control('编辑模型', view.card(1))))

    await view.click('添加调度配置')
    expect(view.control('选择调度配置 2').getAttribute('aria-pressed')).toBe('true')
    expect(view.control('当前配置的适用模型').textContent).toContain('请选择适用模型')
    expect(view.control<HTMLButtonElement>('添加调度配置').disabled).toBe(true)
    const next = await view.openModels()
    expect(next.querySelector('[aria-label="选择模型 model-a"]')).toBeNull()
    await view.search('model-a')
    expect(view.control<HTMLInputElement>('选择模型 model-a', next).disabled).toBe(true)
    expect(next.textContent).toContain('已用于配置 1')
    await view.search('')
    await view.click('选择当前列表', next)
    view.control('搜索全局模型').dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))
    await flush()
    expect(view.query('编辑适用模型')).toBeNull()
    await view.clickText('负载均衡', view.card(2))
    expect(view.entries().map(entry => entry.models)).toEqual([['model-a'], ['model-b', 'model-c']])
    expect(view.scheduling('model-b')).toBe('load_balance')
    expect(view.scheduling('model-a')).toBe('fixed_order')
    expect(view.control<HTMLButtonElement>('添加调度配置').disabled).toBe(true)
    await view.click('删除调度配置 1')
    await view.toggleModel('model-a')
    expect(view.entries()[0].models).toEqual(['model-b', 'model-c', 'model-a'])
  })

  it('reports model loading failures without dropping selections and offers a retry', async () => {
    const view = mountEditor(configWith([[['removed-model'], 'cache_affinity']]))
    view.models.value = []
    view.loading.value = true
    const picker = await view.openModels()
    expect(picker.textContent).toContain('正在加载全局模型')
    view.loading.value = false
    view.error.value = '模型加载失败'
    await flush()
    expect(picker.textContent).toContain('模型加载失败')
    await view.clickText('重试', picker)
    expect(view.reload).toHaveBeenCalledOnce()
    expect(view.entries()[0].models).toEqual(['removed-model'])
    expect(view.valid.value).toBe(true)
    expect(view.control<HTMLButtonElement>('添加调度配置').disabled).toBe(true)
  })

  it('locks every control and closes the picker while saving', async () => {
    const view = mountEditor(configWith([[['model-a'], 'cache_affinity']]))
    await view.openModels()
    const saved = JSON.stringify(view.config.value)
    view.disabled.value = true
    await flush()
    expect(view.query('编辑适用模型')).toBeNull()
    expect(view.control<HTMLButtonElement>('全部模型').disabled).toBe(true)
    expect(view.root.querySelector('fieldset')?.disabled).toBe(true)
    await view.click('全部模型')
    await view.clickText('负载均衡')
    expect(view.control('区分模型').getAttribute('aria-pressed')).toBe('true')
    expect(JSON.stringify(view.config.value)).toBe(saved)
  })
})
