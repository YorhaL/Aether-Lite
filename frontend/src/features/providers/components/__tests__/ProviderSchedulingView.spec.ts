import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { defineComponent, h, nextTick, ref } from 'vue'
import { createMemoryHistory, createRouter, RouterView, type LocationQueryRaw } from 'vue-router'
import { mountComponent, settleDom } from '@/tests/helpers/mount'
import ProviderSchedulingView from '../ProviderSchedulingView.vue'
import { createEmptyModelPolicy, createEmptyRoutingGroupConfig, setModelProviderPriorityOverrides, type RoutingGroupConfig, type RoutingModelPolicy } from '@/features/routing/utils/routingPolicy'
import { createSchedulingPolicy, getModelScheduling, readSchedulingPolicies, writeSchedulingPolicies } from '@/features/routing/utils/schedulingPolicies'
import type { RoutingGroupRecord, RoutingGroupUpdateRequest } from '@/api/routing-profiles'

const routingApi = vi.hoisted(() => ({ listRoutingGroups: vi.fn(), updateRoutingGroup: vi.fn(), createRoutingGroup: vi.fn(), deleteRoutingGroup: vi.fn() }))
const confirm = vi.hoisted(() => vi.fn())
const toast = vi.hoisted(() => ({ success: vi.fn(), error: vi.fn() }))
const contextChange = vi.hoisted(() => vi.fn())
vi.mock('@/api/routing-profiles', () => routingApi)
vi.mock('@/api/global-models', () => ({ getGlobalModels: vi.fn().mockResolvedValue({ models: [
  { id: 'id-a', name: 'model-a', display_name: '模型 A' },
  { id: 'id-b', name: 'model-b', display_name: '模型 B' },
] }) }))
vi.mock('@/composables/useToast', () => ({ useToast: () => toast }))
vi.mock('@/composables/useConfirm', () => ({ useConfirm: () => ({ confirm }) }))
vi.mock('@/utils/logger', () => ({ log: { error: vi.fn(), warn: vi.fn() } }))

const STORAGE_KEY = 'aether-provider-policy-collapsed'
const SAVE = '保存调度'
const NAME = '策略名称'
type Workspace = { updateDraftConfig: (config: RoutingGroupConfig) => void; updatePriorityPolicy: (policy: RoutingModelPolicy) => void; refreshGroups: () => Promise<void>; ensureSaved: () => Promise<boolean> }

function group(id: string, overrides: Partial<RoutingGroupRecord> = {}): RoutingGroupRecord {
  return { id, name: id, enabled: true, is_system_default: false, sort_order: 0, config_json: createEmptyRoutingGroupConfig(), version: 1, created_at: 1, updated_at: 1, ...overrides }
}
const withPolicies = (...entries: Array<Partial<ReturnType<typeof createSchedulingPolicy>>>) => {
  const config = createEmptyRoutingGroupConfig()
  return writeSchedulingPolicies(config, entries.map(entry => ({ ...createSchedulingPolicy(config, entry.scope), ...entry })))
}

async function flush() {
  await settleDom()
  await vi.waitFor(() => expect(document.querySelector('.policy-panel-enter-active, .policy-panel-leave-active')).toBeNull(), { interval: 10 })
}

async function mountWorkspace(query: LocationQueryRaw = {}, items = [group('first'), group('default', { is_system_default: true }), group('last')]) {
  routingApi.listRoutingGroups.mockResolvedValue({ items, total: items.length })
  routingApi.updateRoutingGroup.mockImplementation(async (id: string, payload: RoutingGroupUpdateRequest) => ({ ...items.find(item => item.id === id), ...payload, version: 2 }))
  routingApi.createRoutingGroup.mockImplementation(async payload => group('created', payload))
  const workspace = ref<Workspace | null>(null)
  const Providers = defineComponent(() => () => h(ProviderSchedulingView, { ref: workspace, onContextChange: contextChange }, {
    default: ({ panelCollapsed, togglePanel }: { panelCollapsed: boolean; togglePanel: () => void }) => h('div', { 'data-testid': 'provider-directory' }, [
      h('button', { 'aria-label': panelCollapsed ? '展开策略分组' : '收起策略分组', 'aria-expanded': String(!panelCollapsed), onClick: togglePanel }),
    ]),
  }))
  const router = createRouter({ history: createMemoryHistory(), routes: [
    { path: '/providers', name: 'ProviderManagement', component: Providers },
    { path: '/other', name: 'Other', component: { render: () => h('div', '其他页面') } },
  ] })
  await router.push({ name: 'ProviderManagement', query })
  await router.isReady()
  const { root } = mountComponent({ render: () => h(RouterView) }, { plugins: [router] })
  await flush()

  const find = <T extends HTMLElement>(selector: string): T => {
    const found = root.querySelector<T>(selector) ?? document.body.querySelector<T>(selector)
    if (!found) throw new Error(`Missing ${selector}`)
    return found
  }
  const button = (label: string) => find<HTMLButtonElement>(`button[aria-label="${label}"]`)
  const click = async (label: string) => { button(label).click(); await flush() }
  const clickText = async (text: string) => {
    const found = [...root.querySelectorAll<HTMLButtonElement>('button')].find(item => item.textContent?.trim() === text)
    if (!found) throw new Error(`Missing button: ${text}`)
    found.click()
    await flush()
  }
  const input = async (label: string, value: string) => {
    const field = find<HTMLInputElement>(`[aria-label="${label}"]`)
    field.value = value
    field.dispatchEvent(new Event('input', { bubbles: true }))
    await nextTick()
  }
  const editJson = async (section: string, value: string) => {
    if (!root.querySelector(`[aria-label="${section} JSON"]`)) await click(`切到${section} JSON`)
    await input(`${section} JSON`, value)
  }
  const selector = () => find<HTMLButtonElement>('button[role="combobox"][aria-label="当前调度策略"]')
  const openOptions = async () => {
    selector().focus()
    selector().dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true, cancelable: true }))
    await flush()
    return [...document.querySelectorAll<HTMLElement>('[role="listbox"] [role="option"]')]
  }
  const chooseGroup = async (label: string) => {
    const option = (await openOptions()).find(item => item.textContent?.trim() === label)!
    option.focus()
    option.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }))
    await flush()
  }
  const name = () => find<HTMLInputElement>(`[aria-label="${NAME}"]`).value
  const panelHidden = () => find('#provider-policy-editor').style.display === 'none'
  const canSave = () => !button(SAVE).disabled
  const context = () => contextChange.mock.lastCall?.[0]
  const savedConfig = () => routingApi.updateRoutingGroup.mock.lastCall?.[1].config_json
  return { root, router, workspace, find, button, click, clickText, input, editJson, selector, openOptions, chooseGroup, name, panelHidden, canSave, context, savedConfig }
}

beforeEach(() => {
  vi.clearAllMocks()
  localStorage.removeItem(STORAGE_KEY)
  confirm.mockResolvedValue(false)
  vi.stubGlobal('matchMedia', vi.fn((media: string) => ({ matches: false, media, addEventListener: vi.fn(), removeEventListener: vi.fn(), addListener: vi.fn(), removeListener: vi.fn() })))
  Object.defineProperty(HTMLElement.prototype, 'scrollIntoView', { value: vi.fn(), configurable: true, writable: true })
})
afterEach(() => {
  localStorage.removeItem(STORAGE_KEY)
  vi.unstubAllGlobals()
  Reflect.deleteProperty(HTMLElement.prototype, 'scrollIntoView')
})

describe('ProviderSchedulingView groups', () => {
  it('opens the system default with an icon-only header and collapsed sections', async () => {
    const view = await mountWorkspace()
    expect(view.selector().textContent?.trim()).toBe('default · 默认')
    expect(view.canSave()).toBe(false)
    const combined = view.find('[aria-label="策略分组与调度配置"]')
    const header = view.find('h3').parentElement!
    expect(combined.contains(header)).toBe(true)
    expect(combined.contains(view.find('[data-testid="provider-directory"]'))).toBe(false)
    const actions = ['新建策略', '删除策略', '设为系统默认', SAVE]
    expect([...header.querySelectorAll('button[aria-label]')].map(button => button.getAttribute('aria-label')).filter(label => actions.includes(label!))).toEqual(actions)
    for (const label of actions) expect(view.button(label).textContent?.trim()).toBe('')
    expect(view.button('设为系统默认').getAttribute('aria-pressed')).toBe('true')
    for (const section of ['高级设置', '故障转移']) expect(view.button(section).getAttribute('aria-expanded')).toBe('false')
    expect(view.context()).toMatchObject({ groupId: 'default', priorityMode: 'provider', schedulingMode: 'cache_affinity', providerModelIds: undefined, busy: false })
  })

  it('collapses the panel without losing the draft and remembers it across visits', async () => {
    const view = await mountWorkspace()
    await view.input(NAME, '折叠后保留')
    await view.click('收起策略分组')
    expect(view.panelHidden()).toBe(true)
    expect(localStorage.getItem(STORAGE_KEY)).toBe('true')
    expect(view.context().groupName).toBe('折叠后保留')
    expect(view.canSave()).toBe(true)
    await view.click('展开策略分组')
    expect(view.name()).toBe('折叠后保留')
    await view.click('收起策略分组')
    confirm.mockResolvedValue(true)
    await view.router.push({ name: 'Other' })
    await view.router.push({ name: 'ProviderManagement' })
    await flush()
    expect(view.panelHidden()).toBe(true)
    expect(view.selector().textContent?.trim()).toBe('default · 默认')
  })

  it('reveals and focuses the empty name when saving from a collapsed panel', async () => {
    const view = await mountWorkspace()
    await view.input(NAME, '')
    await view.click('收起策略分组')
    confirm.mockResolvedValueOnce(true)
    expect(await view.workspace.value?.ensureSaved()).toBe(false)
    await flush()
    expect(view.panelHidden()).toBe(false)
    expect(document.activeElement).toBe(view.find(`[aria-label="${NAME}"]`))
    expect(toast.error).toHaveBeenCalledWith('策略名称不能为空')
    expect(routingApi.updateRoutingGroup).not.toHaveBeenCalled()
  })

  it('saves visibility, membership and execution toggles with the draft base version', async () => {
    const legacy = createEmptyRoutingGroupConfig()
    Reflect.deleteProperty(legacy, 'user_visible')
    const view = await mountWorkspace({}, [group('default', { is_system_default: true, config_json: legacy })])
    expect(view.button('用户可见').getAttribute('aria-checked')).toBe('false')
    await view.click('用户可见')
    await view.click('高级设置')
    await view.click('Cyber继续转移')
    const config = setModelProviderPriorityOverrides(JSON.parse(JSON.stringify(view.context().config)), '*', { 'provider-a': 4 })
    config.disabled_providers = ['provider-c']
    view.workspace.value?.updateDraftConfig(config)
    await nextTick()
    await view.click(SAVE)
    expect(routingApi.updateRoutingGroup).toHaveBeenLastCalledWith('default', expect.objectContaining({ enabled: true, expected_version: 1, config_json: config }))
    expect(view.savedConfig()).toMatchObject({ user_visible: true, default_policy: { cyber_continue_failover: true } })
    expect(view.canSave()).toBe(false)
    await view.click('用户可见')
    confirm.mockResolvedValue(true)
    expect(await view.workspace.value?.ensureSaved()).toBe(true)
    expect(view.savedConfig().user_visible).toBe(false)
  })

  it('saves metadata alone without resending an unchanged configuration', async () => {
    const config = createEmptyRoutingGroupConfig()
    config.default_policy.sticky_key_attempts = 120
    const view = await mountWorkspace({ group: 'last' }, [group('default', { is_system_default: true }), group('last', { config_json: config })])
    await view.input(NAME, '主要策略')
    await view.click('设为系统默认')
    await view.click(SAVE)
    expect(routingApi.updateRoutingGroup).toHaveBeenCalledWith('last', expect.objectContaining({ name: '主要策略', is_system_default: true }))
    expect(routingApi.updateRoutingGroup.mock.lastCall?.[1]).not.toHaveProperty('config_json')
    expect(view.context().config.default_policy.sticky_key_attempts).toBe(120)
    expect(view.selector().textContent?.trim()).toBe('主要策略 · 默认')
    const options = await view.openOptions()
    expect(options.find(option => option.getAttribute('aria-selected') === 'true')?.textContent?.trim()).toBe('主要策略 · 默认')
    expect(options.find(option => option.textContent?.trim() === 'default')).toBeTruthy()
  })

  it('keeps edits after a failed save and retries; a 409 offers reloading the latest version', async () => {
    const view = await mountWorkspace()
    await view.input(NAME, '我的修改')
    routingApi.updateRoutingGroup.mockRejectedValueOnce(new Error('offline'))
    await view.click(SAVE)
    expect(view.name()).toBe('我的修改')
    expect(view.canSave()).toBe(true)
    expect(document.querySelector('button[aria-label="重新加载分组"]')).toBeNull()
    routingApi.listRoutingGroups.mockResolvedValue({ items: [group('default', { is_system_default: true, version: 9, name: '其他人的修改' })] })
    await view.workspace.value?.refreshGroups()
    expect(view.name()).toBe('我的修改')
    routingApi.updateRoutingGroup.mockRejectedValueOnce({ response: { status: 409 } })
    await view.click('收起策略分组')
    await view.click(SAVE)
    expect(view.panelHidden()).toBe(false)
    expect(routingApi.updateRoutingGroup).toHaveBeenLastCalledWith('default', expect.objectContaining({ expected_version: 1 }))
    expect(toast.error).toHaveBeenLastCalledWith(expect.stringContaining('其他操作中更新'))
    confirm.mockResolvedValue(true)
    await view.click('重新加载分组')
    expect(view.name()).toBe('其他人的修改')
    await view.input(NAME, '基于新版修改')
    await view.click(SAVE)
    expect(routingApi.updateRoutingGroup).toHaveBeenLastCalledWith('default', expect.objectContaining({ expected_version: 9 }))
    expect(view.canSave()).toBe(false)
  })

  it('deletes the current group and falls back to the system default', async () => {
    const view = await mountWorkspace({ group: 'last' })
    await view.click('删除策略')
    const dialog = [...document.querySelectorAll<HTMLButtonElement>('[role="alertdialog"] button, [role="dialog"] button')].find(item => item.textContent?.trim() === '删除')!
    dialog.click()
    await flush()
    expect(routingApi.deleteRoutingGroup).toHaveBeenCalledWith('last')
    expect(view.router.currentRoute.value.query.group).toBe('default')
    expect(view.selector().textContent?.trim()).toBe('default · 默认')
  })
})

describe('ProviderSchedulingView navigation guards', () => {
  it.each([[false, 'default · 默认'], [true, 'last']])('switches groups only after discard is confirmed (%s)', async (approve, expected) => {
    const view = await mountWorkspace()
    await view.input(NAME, '未保存名称')
    confirm.mockResolvedValue(approve)
    await view.chooseGroup('last')
    expect(confirm).toHaveBeenCalledOnce()
    expect(view.selector().textContent?.trim()).toBe(expected)
    expect(view.name()).toBe(approve ? 'last' : '未保存名称')
    expect(view.canSave()).toBe(!approve)
  })

  it('protects leaving the page, ignores unrelated query changes, and warns before unload', async () => {
    const view = await mountWorkspace()
    const unload = () => { const event = new Event('beforeunload', { cancelable: true }); window.dispatchEvent(event); return event.defaultPrevented }
    expect(unload()).toBe(false)
    await view.input(NAME, '需要保护')
    expect(unload()).toBe(true)
    await view.router.push({ name: 'ProviderManagement', query: { search: 'sample' } })
    expect(confirm).not.toHaveBeenCalled()
    await view.router.push({ name: 'Other' })
    expect(view.router.currentRoute.value.name).toBe('ProviderManagement')
    confirm.mockResolvedValue(true)
    await view.router.push({ name: 'Other' })
    expect(view.router.currentRoute.value.name).toBe('Other')
  })

  it('blocks navigation while saving', async () => {
    const view = await mountWorkspace()
    await view.input(NAME, '已保存名称')
    let resolve!: (value: RoutingGroupRecord) => void
    routingApi.updateRoutingGroup.mockReturnValue(new Promise<RoutingGroupRecord>(done => { resolve = done }))
    view.button(SAVE).click()
    await nextTick()
    await view.router.push({ name: 'Other' })
    expect(view.router.currentRoute.value.name).toBe('ProviderManagement')
    expect(toast.error).toHaveBeenCalledWith('正在保存调度设置，请稍候再切换')
    resolve(group('default', { name: '已保存名称', is_system_default: true }))
    await flush()
    expect(view.canSave()).toBe(false)
    await view.router.push({ name: 'Other' })
    expect(view.router.currentRoute.value.name).toBe('Other')
  })
})

describe('ProviderSchedulingView new drafts', () => {
  it('asks before replacing edits, then creates the full draft from the header', async () => {
    const view = await mountWorkspace()
    await view.input(NAME, '保留的分组草稿')
    await view.click('新建策略')
    expect(view.selector().textContent?.trim()).toBe('default · 默认')
    expect(view.context().groupName).toBe('保留的分组草稿')
    confirm.mockResolvedValue(true)
    await view.click('收起策略分组')
    await view.click('新建策略')
    expect(view.router.currentRoute.value.query.group).toBe('new')
    expect(view.panelHidden()).toBe(false)
    expect(document.activeElement).toBe(view.find(`[aria-label="${NAME}"]`))
    expect(view.root.querySelector('button[aria-label="删除策略"]')).toBeNull()
    expect(view.button('设为系统默认').getAttribute('aria-pressed')).toBe('false')
    confirm.mockClear()
    await view.input(NAME, '新策略')
    await view.click('启用策略')
    const config = JSON.parse(JSON.stringify(view.context().config)) as RoutingGroupConfig
    config.disabled_providers = ['provider-a']
    view.workspace.value?.updateDraftConfig(config)
    let finish!: (value: RoutingGroupRecord) => void
    routingApi.createRoutingGroup.mockReturnValue(new Promise(done => { finish = done }))
    view.button(SAVE).click()
    await nextTick()
    expect(view.canSave()).toBe(false)
    view.button(SAVE).click()
    expect(routingApi.createRoutingGroup).toHaveBeenCalledOnce()
    expect(routingApi.createRoutingGroup).toHaveBeenCalledWith(expect.objectContaining({ name: '新策略', enabled: false, is_system_default: false, config_json: config }))
    finish(group('created', { name: '新策略', enabled: false, config_json: config }))
    await flush()
    expect(view.router.currentRoute.value.query.group).toBe('created')
    expect(view.selector().textContent?.trim()).toBe('新策略 · 停用')
    expect(view.canSave()).toBe(false)
    expect(confirm).not.toHaveBeenCalled()
  })

  it.each([[[], true], [[group('existing')], false]] as const)('opens a deep-linked draft (first group default: %#)', async (items, firstGroup) => {
    localStorage.setItem(STORAGE_KEY, 'true')
    const view = await mountWorkspace({ group: 'new' }, [...items])
    expect(view.panelHidden()).toBe(false)
    expect(view.selector().textContent?.trim()).toBe('新建策略')
    expect(view.button('用户可见').getAttribute('aria-checked')).toBe('false')
    expect(view.button('设为系统默认').getAttribute('aria-pressed')).toBe(String(firstGroup))
    await view.input(NAME, '深链新建')
    await view.click(SAVE)
    expect(routingApi.createRoutingGroup).toHaveBeenCalledWith(expect.objectContaining({ name: '深链新建', enabled: true, is_system_default: firstGroup, config_json: expect.objectContaining({ user_visible: false }) }))
  })

  it.each([500, 409])('retries the same create payload after status %s', async status => {
    const view = await mountWorkspace({ group: 'new' })
    await view.input(NAME, '重试创建')
    routingApi.createRoutingGroup.mockRejectedValueOnce({ response: { status } })
    await view.click(SAVE)
    expect(view.router.currentRoute.value.query.group).toBe('new')
    expect(view.root.querySelector('button[aria-label="重新加载分组"]')).toBeNull()
    await view.click(SAVE)
    expect(routingApi.createRoutingGroup).toHaveBeenCalledTimes(2)
    expect(routingApi.createRoutingGroup.mock.calls[1][0]).toEqual(routingApi.createRoutingGroup.mock.calls[0][0])
    expect(view.router.currentRoute.value.query.group).toBe('created')
  })

  it.each(['switch', 'leave'] as const)('confirms discarding a new draft before %s navigation', async navigation => {
    const view = await mountWorkspace({ group: 'new' })
    await view.input(NAME, '保留新建草稿')
    const navigate = () => navigation === 'switch' ? view.chooseGroup('last') : view.router.push({ name: 'Other' })
    await navigate()
    expect(view.name()).toBe('保留新建草稿')
    confirm.mockResolvedValue(true)
    await navigate()
    expect(view.router.currentRoute.value.name).toBe(navigation === 'switch' ? 'ProviderManagement' : 'Other')
    expect(routingApi.createRoutingGroup).not.toHaveBeenCalled()
  })
})

describe('ProviderSchedulingView scheduling and failover', () => {
  it('saves JSON failover drafts together, blocking and revealing invalid ones', async () => {
    const view = await mountWorkspace()
    await view.click('故障转移')
    await view.editJson('成功转移规则', '[{"pattern":"(?i)capacity"}]')
    await view.editJson('错误终止规则', '{')
    await view.click('故障转移')
    expect(view.canSave()).toBe(true)
    await view.click(SAVE)
    expect(routingApi.updateRoutingGroup).not.toHaveBeenCalled()
    expect(view.button('故障转移').getAttribute('aria-expanded')).toBe('true')
    expect(view.button('高级设置').getAttribute('aria-expanded')).toBe('false')
    expect(view.root.querySelector('[role="alert"]')).not.toBeNull()
    await view.editJson('错误终止规则', '[{"status_codes":[400,413]}]')
    await view.input('错误重试次数', 'x')
    expect(view.canSave()).toBe(false)
    await view.input('错误重试次数', '3')
    await view.click(SAVE)
    expect(view.savedConfig().default_policy).toMatchObject({ sticky_key_attempts: 3, failover_rules: {
      success_failover_patterns: [{ pattern: '(?i)capacity', status_codes: [] }],
      error_stop_patterns: [{ pattern: '', status_codes: [400, 413] }],
    } })
    expect(view.canSave()).toBe(false)
  })

  it('discards local failover drafts when switching group', async () => {
    const view = await mountWorkspace({ group: 'first' })
    await view.click('故障转移')
    await view.editJson('成功转移规则', '[{"pattern":"only-first"}]')
    confirm.mockResolvedValue(true)
    await view.chooseGroup('last')
    await view.click('故障转移')
    expect(view.root.querySelector('textarea')).toBeNull()
    expect(view.canSave()).toBe(false)
    await view.input('全局最大转移次数', '3')
    await view.click(SAVE)
    expect(routingApi.updateRoutingGroup.mock.lastCall?.[0]).toBe('last')
    expect(view.savedConfig().default_policy).toMatchObject({ max_transfer_count: 3, failover_rules: { success_failover_patterns: [] } })
  })

  it('requires models for a per-model configuration and saves the selection with failover edits', async () => {
    const view = await mountWorkspace()
    await view.click('区分模型')
    expect(view.canSave()).toBe(false)
    await view.click('编辑模型')
    for (const model of ['model-a', 'model-b']) {
      view.find<HTMLInputElement>(`input[aria-label="选择模型 ${model}"]`).click()
      await flush()
    }
    await view.click('完成选择')
    await view.clickText('负载均衡')
    await view.click('故障转移')
    await view.input('全局最大转移次数', '5')
    await view.click(SAVE)
    const saved = view.savedConfig()
    expect(saved.default_policy.max_transfer_count).toBe(5)
    expect(saved.model_policies.map((policy: RoutingModelPolicy) => policy.model)).toEqual(['model-a', 'model-b'])
    expect(['model-a', 'model-b', 'other'].map(model => getModelScheduling(saved, model).scheduling_mode)).toEqual(['load_balance', 'load_balance', 'cache_affinity'])
    expect(view.context()).toMatchObject({ providerModelIds: ['id-a', 'id-b'], activePolicy: { modelNames: ['model-a', 'model-b'] } })
  })

  it.each(['selected', 'all'] as const)('applies directory priorities to the selected %s configuration and keeps it selected after saving', async scope => {
    const config = withPolicies({ models: ['model-a'] }, { scope, models: scope === 'selected' ? ['model-b'] : [] })
    const view = await mountWorkspace({}, [group('default', { is_system_default: true, config_json: config })])
    await view.click('选择调度配置 2')
    view.workspace.value?.updatePriorityPolicy({ ...createEmptyModelPolicy('*'), provider_priority_overrides: { 'provider-b': 7 } })
    await flush()
    await view.click(SAVE)
    expect(view.button('选择调度配置 2').getAttribute('aria-pressed')).toBe('true')
    expect(view.context()).toMatchObject({ activePolicy: { scope, policy: { provider_priority_overrides: { 'provider-b': 7 } } }, providerModelIds: scope === 'selected' ? ['id-b'] : undefined })
    expect(readSchedulingPolicies(view.savedConfig())[1].policy.provider_priority_overrides).toEqual({ 'provider-b': 7 })
    expect(view.canSave()).toBe(false)
  })

  it('opens legacy Key scheduling as provider scheduling without saving on open', async () => {
    const config = withPolicies({ models: ['model-a'], policy: { ...createEmptyModelPolicy('*'), key_priority_overrides: { legacyKey: 4 } } })
    config.default_policy.priority_mode = 'global_key'
    for (const rule of config.rules) rule.actions = rule.actions.map(action => ({ ...action as object, priority_mode: 'global_key' }))
    const view = await mountWorkspace({}, [group('default', { is_system_default: true, config_json: config })])
    expect(routingApi.updateRoutingGroup).not.toHaveBeenCalled()
    expect(view.canSave()).toBe(false)
    expect(getModelScheduling(view.context().config, 'model-a').priority_mode).toBe('provider')
    await view.click('全部模型')
    await view.click(SAVE)
    expect(view.savedConfig()).toMatchObject({ rules: [], default_policy: { priority_mode: 'provider' } })
    expect(view.savedConfig().model_policies).toEqual([expect.objectContaining({ model: '*', key_priority_overrides: { legacyKey: 4 } })])
  })
})
