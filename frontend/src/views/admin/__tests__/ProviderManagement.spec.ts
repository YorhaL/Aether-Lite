import { beforeEach, describe, expect, it, vi } from 'vitest'
import { h, nextTick } from 'vue'
import { createMemoryHistory, createRouter, RouterView, type Router } from 'vue-router'
import type { ProviderWithEndpointsSummary } from '@/api/endpoints'
import { cleanupMounted, flushPromises, mountComponent } from '@/tests/helpers/mount'
import ProviderManagement from '../ProviderManagement.vue'
import { createSchedulingPolicy, writeSchedulingPolicies } from '@/features/routing/utils/schedulingPolicies'
import { createEmptyRoutingGroupConfig, getDefaultModelPolicy, getModelPolicy, setModelProviderPriorityOverrides, type RoutingGroupConfig, type RoutingModelPolicy } from '@/features/routing/utils/routingPolicy'

const workspace = vi.hoisted(() => ({
  groups: {} as Record<string, RoutingGroupConfig>,
  busy: false,
  selectionReady: true,
  updatePriorityPolicy: vi.fn(),
  updateDraftConfig: vi.fn(),
  refreshGroups: vi.fn().mockResolvedValue(undefined),
  ensureSaved: vi.fn().mockResolvedValue(true),
}))
const apiMocks = vi.hoisted(() => ({ getProvidersSummary: vi.fn(), getProvider: vi.fn(), updateProvider: vi.fn() }))
const toastMocks = vi.hoisted(() => ({ success: vi.fn(), error: vi.fn(), info: vi.fn() }))

vi.mock('@/api/endpoints', async importOriginal => ({ ...await importOriginal<typeof import('@/api/endpoints')>(), ...apiMocks }))
vi.mock('@/composables/useConfirm', () => ({ useConfirm: () => ({ confirmDanger: vi.fn().mockResolvedValue(false) }) }))
vi.mock('@/composables/useToast', () => ({ useToast: () => toastMocks }))
vi.mock('@/features/providers/components/ProviderBatchActionDialog.vue', () => ({ default: { render: () => null } }))

vi.mock('@/features/providers/components/ProviderFormDialog.vue', async () => {
  const { defineComponent, h } = await import('vue')
  return {
    default: defineComponent({
      props: { modelValue: Boolean, routingGroupId: { type: String, default: '' }, routingGroupName: { type: String, default: '' } },
      setup: props => () => props.modelValue
        ? h('form', { 'data-provider-form': '', 'data-routing-group-id': props.routingGroupId, 'data-routing-group-name': props.routingGroupName })
        : null,
    }),
  }
})

vi.mock('@/features/providers/components/ProviderDetailDrawer.vue', async () => {
  const { defineComponent, h } = await import('vue')
  return {
    __esModule: true,
    default: defineComponent({
      props: { open: Boolean, providerId: { type: String, default: '' } },
      setup: props => () => props.open ? h('div', { 'data-provider-detail': props.providerId }) : null,
    }),
  }
})

// Minimal scheduling workspace: one group per `?group=`, selectable model configurations, and the exposed draft API.
vi.mock('@/features/providers/components/ProviderSchedulingView.vue', async () => {
  const { computed, defineComponent, h, ref, shallowRef, watch } = await import('vue')
  const { useRoute } = await import('vue-router')
  const { createEmptyRoutingGroupConfig } = await import('@/features/routing/utils/routingPolicy')
  const { readSchedulingPolicies, writeSchedulingPolicies } = await import('@/features/routing/utils/schedulingPolicies')
  return {
    __esModule: true,
    default: defineComponent({
      emits: ['context-change'],
      setup: (_props, { emit, expose, slots }) => {
        const route = useRoute()
        const groupId = computed(() => typeof route.query.group === 'string' ? route.query.group : 'group-a')
        const config = shallowRef<RoutingGroupConfig>(createEmptyRoutingGroupConfig())
        const selected = ref(0)
        const panelCollapsed = ref(false)
        watch(groupId, (id) => { config.value = workspace.groups[id] ?? createEmptyRoutingGroupConfig(); selected.value = 0 }, { immediate: true })
        const policies = computed(() => readSchedulingPolicies(config.value))
        const activePolicy = computed(() => {
          const entry = policies.value[selected.value]!
          return {
            policy: workspace.selectionReady ? entry.policy : null,
            priorityMode: entry.priorityMode,
            schedulingMode: entry.schedulingMode,
            scope: workspace.selectionReady ? entry.scope : null,
            modelNames: entry.models,
          }
        })
        watch([groupId, config, activePolicy], () => emit('context-change', {
          groupId: groupId.value === 'new' ? null : groupId.value,
          groupName: `Group ${groupId.value}`,
          config: config.value,
          busy: workspace.busy,
          activePolicy: activePolicy.value,
        }), { immediate: true })
        const commit = (next: RoutingGroupConfig) => { workspace.groups[groupId.value] = next; config.value = next }
        expose({
          updateDraftConfig: (value: RoutingGroupConfig) => { workspace.updateDraftConfig(value); commit(value) },
          updatePriorityPolicy(value: RoutingModelPolicy) {
            workspace.updatePriorityPolicy(value)
            commit(writeSchedulingPolicies(config.value, policies.value.map((entry, index) => index === selected.value ? { ...entry, policy: value } : entry)))
          },
          refreshGroups: workspace.refreshGroups,
          ensureSaved: workspace.ensureSaved,
        })
        return () => h('section', { 'data-scheduling-group': groupId.value, 'data-panel-collapsed': String(panelCollapsed.value) }, [
          ...policies.value.map((_entry, index) => h('button', { 'data-select-policy': index, onClick: () => { selected.value = index } }, `配置 ${index + 1}`)),
          slots.default?.({ panelCollapsed: panelCollapsed.value, togglePanel: () => { panelCollapsed.value = !panelCollapsed.value } }),
        ])
      },
    }),
  }
})

function createProvider(overrides: Partial<ProviderWithEndpointsSummary> = {}): ProviderWithEndpointsSummary {
  return {
    id: 'provider-1', name: 'Provider One', description: 'Primary provider', provider_priority: 10, is_active: true,
    total_endpoints: 2, active_endpoints: 1, total_keys: 3, active_keys: 2, total_models: 4, active_models: 3,
    global_model_ids: ['model-1'], avg_health_score: 0.8, unhealthy_endpoints: 0, api_formats: ['openai:chat'],
    endpoint_health_details: [{ api_format: 'openai:chat', health_score: 0.8, is_active: true, total_keys: 3, active_keys: 2 }],
    created_at: '2026-09-07T00:00:00Z', updated_at: '2026-09-07T00:00:00Z',
    ...overrides,
  }
}

/** `count` providers named "Provider N" with priority N*10, served from one summary page. */
function mockProviders(count = 4, extra: (index: number) => Partial<ProviderWithEndpointsSummary> = () => ({})) {
  const providers = Array.from({ length: count }, (_, index) => createProvider({
    id: `provider-${index + 1}`, name: `Provider ${index + 1}`, provider_priority: (index + 1) * 10, ...extra(index),
  }))
  apiMocks.getProvidersSummary.mockResolvedValue({ items: providers, total: providers.length })
  return providers
}

function useConfigurations(...models: Array<string[] | 'all'>) {
  const config = createEmptyRoutingGroupConfig()
  workspace.groups['group-a'] = writeSchedulingPolicies(config, models.map(entry => entry === 'all'
    ? createSchedulingPolicy(config, 'all')
    : { ...createSchedulingPolicy(config), models: entry }))
}

let router: Router | null = null
const settle = () => flushPromises(8)

async function mountView(path = '/admin/providers') {
  router = createRouter({ history: createMemoryHistory(), routes: [{ path: '/admin/providers', name: 'ProviderManagement', component: ProviderManagement }] })
  await router.push(path)
  await router.isReady()
  const { root } = mountComponent({ render: () => h(RouterView) }, { plugins: [router], withI18n: true })
  await settle()
  await vi.waitFor(() => expect(root.querySelector('[data-scheduling-group]')).not.toBeNull())
  await settle()
  return root
}

const button = (root: ParentNode, title: string) => {
  const found = root.querySelector<HTMLButtonElement>(`button[title="${title}"]`)
  expect(found, `Missing button: ${title}`).not.toBeNull()
  return found!
}
const items = (root: HTMLElement, layout: 'table' | 'mobile' = 'table') => [...root.querySelectorAll<HTMLElement>('[data-provider-sort-id]')]
  .filter(element => (layout === 'table') === Boolean(element.closest('table')))
const order = (root: HTMLElement, layout: 'table' | 'mobile' = 'table') => items(root, layout).map(element => element.dataset.providerSortId!)
const item = (root: HTMLElement, id: string, layout: 'table' | 'mobile' = 'table') => items(root, layout).find(element => element.dataset.providerSortId === id)!
const groupToggle = (row: ParentNode, name: string) => row.querySelector<HTMLButtonElement>(`[aria-label="${name} 本组启用"]`)!
const priorityOverrides = (model = '*', group = 'group-a') => getModelPolicy(workspace.groups[group]!, model).provider_priority_overrides
const enabledOverrides = (model = '*', group = 'group-a') => getModelPolicy(workspace.groups[group]!, model).provider_enabled_overrides
const noDrawer = (root: HTMLElement) => expect(root.querySelector('[data-provider-detail]')).toBeNull()

async function setPriority(root: HTMLElement, name: string, value: string, commit: 'enter' | 'blur' = 'enter') {
  const label = `${name} 的组内优先级`
  root.querySelector<HTMLButtonElement>(`button[aria-label="${label}"]`)!.click()
  await nextTick()
  const input = root.querySelector<HTMLInputElement>(`input[aria-label="${label}"]`)!
  expect(input.disabled).toBe(false)
  input.value = value
  input.dispatchEvent(new Event('input', { bubbles: true }))
  if (commit === 'enter') input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }))
  else input.blur()
  await settle()
}

async function search(root: HTMLElement, text: string) {
  const input = root.querySelector<HTMLInputElement>('#provider-search')!
  input.value = text
  input.dispatchEvent(new Event('input', { bubbles: true }))
  await settle()
}

async function click(target: HTMLElement | null) {
  target!.click()
  await settle()
}

function pointerEvent(type: string, clientX: number, clientY: number, { button = 0, pointerType = 'mouse' } = {}) {
  const event = new MouseEvent(type, { bubbles: true, cancelable: true, clientX, clientY, button })
  Object.defineProperties(event, { pointerId: { value: 1 }, isPrimary: { value: true }, pointerType: { value: pointerType } })
  return event
}

function startDrag(root: HTMLElement, sourceId: string, targetId: string, pointerType = 'mouse', layout: 'table' | 'mobile' = 'table') {
  const handle = item(root, sourceId, layout).querySelector<HTMLButtonElement>('[data-provider-drag-handle]')!
  const target = item(root, targetId, layout)
  const hitTest = vi.fn((): Element | null => target)
  Object.defineProperty(document, 'elementFromPoint', { configurable: true, value: hitTest })
  handle.dispatchEvent(pointerEvent('pointerdown', 40, 100, { pointerType }))
  window.dispatchEvent(pointerEvent('pointermove', 100, 200, { pointerType }))
  return { handle, target, hitTest }
}

async function drop(handle: HTMLButtonElement) {
  window.dispatchEvent(pointerEvent('pointerup', 100, 200))
  await click(handle)
}

beforeEach(() => {
  vi.clearAllMocks()
  workspace.groups = { 'group-a': createEmptyRoutingGroupConfig(), 'group-b': createEmptyRoutingGroupConfig() }
  workspace.busy = false
  workspace.selectionReady = true
  apiMocks.getProvidersSummary.mockResolvedValue({ items: [createProvider()], total: 1 })
  apiMocks.getProvider.mockResolvedValue(createProvider())
  apiMocks.updateProvider.mockResolvedValue(createProvider({ is_active: false }))
})

describe('ProviderManagement provider directory', () => {
  it('toggles the policy panel from the provider management header', async () => {
    const root = await mountView()
    const panel = root.querySelector<HTMLElement>('[data-scheduling-group]')!
    const collapse = button(root, '收起策略分组')
    expect([panel.dataset.panelCollapsed, collapse.getAttribute('aria-controls'), collapse.getAttribute('aria-expanded')]).toEqual(['false', 'provider-policy-editor', 'true'])
    await click(collapse)
    expect(panel.dataset.panelCollapsed).toBe('true')
    const expand = button(root, '展开策略分组')
    expect(expand.getAttribute('aria-expanded')).toBe('false')
    await click(expand)
    expect(panel.dataset.panelCollapsed).toBe('false')
  })

  it('filters and paginates the current search locally', async () => {
    mockProviders(30, () => ({ name: 'Provider' }))
    const root = await mountView()
    await search(root, 'Provider')
    await click(root.querySelector('button[aria-label="第 2 页"]'))
    expect(root.querySelector<HTMLInputElement>('#provider-search')!.value).toBe('Provider')
    expect(root.querySelector('[aria-current="page"]')?.textContent?.trim()).toBe('2')
    expect(apiMocks.getProvidersSummary).toHaveBeenCalledExactlyOnceWith({ page: 1, page_size: 10000 }, expect.any(Object))
  })

  it.each(['table', 'mobile'] as const)('supports note editing, status actions, and details from the %s list', async (layout) => {
    const root = await mountView()
    const row = items(root, layout)[0]!
    await click(row.querySelector<HTMLElement>('[title="Primary provider"]'))
    const input = row.querySelector<HTMLInputElement>('[data-desc-editor] input')!
    expect(input.value).toBe('Primary provider')
    input.value = 'Updated note'
    input.dispatchEvent(new Event('input', { bubbles: true }))
    input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }))
    await settle()
    expect(apiMocks.updateProvider).toHaveBeenCalledWith('provider-1', { description: 'Updated note' })
    expect(root.textContent).toContain('Updated note')
    noDrawer(root)

    await click(button(row, '停用提供商'))
    expect(apiMocks.updateProvider).toHaveBeenCalledWith('provider-1', { is_active: false })
    noDrawer(root)

    button(row, '查看详情').click()
    await vi.waitFor(() => expect(root.querySelector('[data-provider-detail="provider-1"]')).not.toBeNull())
  })

  it('uses account labels and handles providers without endpoints', async () => {
    apiMocks.getProvidersSummary.mockResolvedValue({ items: [createProvider({ is_active: false, endpoint_health_details: [] })], total: 1 })
    const root = await mountView()
    expect(items(root)[0]?.textContent).toContain('密钥')
    expect(root.textContent).toContain('暂无端点')
    expect(button(root, '启用提供商')).not.toBeNull()
  })

  it('does not display provider rows during loading or with an empty result', async () => {
    let resolveRequest!: (value: { items: ProviderWithEndpointsSummary[]; total: number }) => void
    apiMocks.getProvidersSummary.mockReturnValue(new Promise((resolve) => { resolveRequest = resolve }))
    const root = await mountView()
    expect(root.querySelector('[data-provider-sort-id]')).toBeNull()
    expect(button(root, '刷新').disabled).toBe(true)
    resolveRequest({ items: [], total: 0 })
    await settle()
    expect(root.querySelector('[data-provider-sort-id]')).toBeNull()
    expect(root.textContent).toContain('暂无提供商，点击右上角添加')
    expect(button(root, '刷新').disabled).toBe(false)
  })

  it('collects every API page before applying group priority', async () => {
    apiMocks.getProvidersSummary
      .mockResolvedValueOnce({ items: [createProvider({ id: 'provider-1' })], total: 2 })
      .mockResolvedValueOnce({ items: [createProvider({ id: 'provider-2', name: 'Second Provider' })], total: 2 })
    workspace.groups['group-a'] = setModelProviderPriorityOverrides(createEmptyRoutingGroupConfig(), '*', { 'provider-2': 0 })
    const root = await mountView()
    expect(apiMocks.getProvidersSummary).toHaveBeenNthCalledWith(2, { page: 2, page_size: 10000 }, expect.any(Object))
    expect(order(root)).toEqual(['provider-2', 'provider-1'])
  })
})

describe('ProviderManagement group directory', () => {
  it.each(['table', 'mobile'] as const)('keeps the %s group action before details and isolated from global provider state', async (layout) => {
    const providers = mockProviders(4, index => ({ is_active: index !== 3 }))
    workspace.groups['group-b'] = {
      ...setModelProviderPriorityOverrides(createEmptyRoutingGroupConfig(), '*', { 'provider-4': 0, 'provider-2': 1, 'provider-3': 2, 'provider-1': 3 }),
      disabled_providers: ['provider-4'],
    }
    const root = await mountView('/admin/providers?group=group-a')
    expect(order(root)).toEqual(['provider-1', 'provider-2', 'provider-3', 'provider-4'])
    await router!.push('/admin/providers?group=group-b')
    await settle()
    expect(order(root)).toEqual(['provider-4', 'provider-2', 'provider-3', 'provider-1'])
    const row = item(root, 'provider-4', layout)
    const toggle = groupToggle(row, 'Provider 4')
    expect(toggle.nextElementSibling).toBe(button(row, '查看详情'))
    expect([toggle.getAttribute('aria-pressed'), toggle.title, toggle.textContent?.trim()]).toEqual(['false', '本组启用提供商', ''])
    expect(row.querySelector('[role="switch"]')).toBeNull()
    expect(row.textContent).toContain('本组禁用')
    expect(row.textContent).toContain('全局停用')
    toggle.dispatchEvent(new MouseEvent('pointerdown', { bubbles: true }))
    toggle.dispatchEvent(new MouseEvent('mousedown', { bubbles: true }))
    await click(toggle)
    expect([toggle.getAttribute('aria-pressed'), toggle.title]).toEqual(['true', '本组禁用提供商'])
    expect(row.textContent).toContain('本组启用')
    expect(row.textContent).not.toContain('本组禁用')
    expect(row.textContent).toContain('全局停用')
    expect(workspace.groups['group-b']!.disabled_providers).toEqual(['provider-4'])
    expect(enabledOverrides('*', 'group-b')).toEqual({ 'provider-4': true })
    expect(workspace.groups['group-a']!.disabled_providers).toEqual([])
    expect(workspace.updateDraftConfig).not.toHaveBeenCalled()
    expect(workspace.updatePriorityPolicy).toHaveBeenCalledOnce()
    expect(providers[3]!.is_active).toBe(false)
    expect(apiMocks.updateProvider).not.toHaveBeenCalled()
    expect(apiMocks.getProvidersSummary).toHaveBeenCalledTimes(1)
    noDrawer(root)
  })

  it('disables group actions while the selected group is busy', async () => {
    workspace.busy = true
    const root = await mountView()
    const toggles = root.querySelectorAll<HTMLButtonElement>('[aria-label="Provider One 本组启用"]')
    expect(toggles.length).toBe(2)
    toggles.forEach((toggle) => {
      expect(toggle.disabled).toBe(true)
      toggle.click()
    })
    await settle()
    expect(workspace.updatePriorityPolicy).not.toHaveBeenCalled()
    expect(apiMocks.updateProvider).not.toHaveBeenCalled()
    noDrawer(root)
  })

  it('edits the selected group priority from a row without opening details', async () => {
    mockProviders()
    const root = await mountView()
    expect(root.querySelector('input[aria-label$="的组内优先级"]')).toBeNull()
    await setPriority(root, 'Provider 4', '0', 'blur')
    expect(order(root)).toEqual(['provider-4', 'provider-1', 'provider-2', 'provider-3'])
    expect(priorityOverrides()['provider-4']).toBe(0)
    expect(apiMocks.updateProvider).not.toHaveBeenCalled()
    noDrawer(root)
  })

  it('changes priority for every model in the selected configuration while preserving other configurations', async () => {
    mockProviders()
    useConfigurations(['Model One', 'Model Two'], ['Model Three'])
    const root = await mountView()
    await setPriority(root, 'Provider 3', '0')
    expect(order(root)).toEqual(['provider-3', 'provider-1', 'provider-2', 'provider-4'])
    expect(priorityOverrides('Model One')['provider-3']).toBe(0)
    expect(priorityOverrides('Model Two')['provider-3']).toBe(0)
    expect(priorityOverrides('Model Three')).toEqual({})
    expect(workspace.updatePriorityPolicy).toHaveBeenCalledOnce()

    await click(root.querySelector('[data-select-policy="1"]'))
    expect(order(root)).toEqual(['provider-1', 'provider-2', 'provider-3', 'provider-4'])
    await setPriority(root, 'Provider 4', '2', 'blur')
    expect(priorityOverrides('Model Three')).toEqual({ 'provider-4': 2 })
    expect(priorityOverrides('Model One')).toEqual({ 'provider-3': 0 })
    await click(root.querySelector('[data-select-policy="0"]'))
    expect(order(root)).toEqual(['provider-3', 'provider-1', 'provider-2', 'provider-4'])
    expect(workspace.updateDraftConfig).not.toHaveBeenCalled()
  })

  it.each(['table', 'mobile'] as const)('keeps model configuration membership independent in the %s', async (layout) => {
    const providers = mockProviders()
    useConfigurations(['Model One', 'Model Two'], ['Model Three'], 'all')
    const root = await mountView()
    const row = item(root, 'provider-1', layout)
    const toggle = groupToggle(row, 'Provider 1')
    await click(toggle)
    expect(toggle.getAttribute('aria-pressed')).toBe('false')
    expect(row.textContent).toContain('本组禁用')
    expect(enabledOverrides('Model One')).toEqual({ 'provider-1': false })
    expect(enabledOverrides('Model Two')).toEqual({ 'provider-1': false })
    expect(enabledOverrides('Model Three')).toEqual({})
    expect(getDefaultModelPolicy(workspace.groups['group-a']!).provider_enabled_overrides).toEqual({})
    expect(workspace.groups['group-a']!.disabled_providers).toEqual([])

    await click(root.querySelector('[data-select-policy="1"]'))
    expect(toggle.getAttribute('aria-pressed')).toBe('true')
    expect(row.textContent).not.toContain('本组禁用')
    await click(root.querySelector('[data-select-policy="0"]'))
    expect(toggle.getAttribute('aria-pressed')).toBe('false')
    await click(toggle)
    expect(enabledOverrides('Model One')).toEqual({ 'provider-1': true })
    expect(enabledOverrides('Model Three')).toEqual({})
    expect(workspace.updateDraftConfig).not.toHaveBeenCalled()
    expect(providers[0]!.is_active).toBe(true)
    expect(apiMocks.updateProvider).not.toHaveBeenCalled()
  })

  it('keeps full-directory pagination when the selected configuration changes', async () => {
    const providers = mockProviders(22, index => ({ provider_priority: index, global_model_ids: [index < 11 ? 'model-1' : 'model-2'] }))
    useConfigurations(['Model One'], ['Model Two'])
    localStorage.setItem('provider-management-page-size', '10')
    const root = await mountView()
    await click(root.querySelector('button[aria-label="第 2 页"]'))
    expect(order(root)).toEqual(providers.slice(10, 20).map(provider => provider.id))
    await click(root.querySelector('[data-select-policy="1"]'))
    expect(root.querySelector('[aria-current="page"]')?.textContent?.trim()).toBe('1')
    expect(order(root)).toEqual(providers.slice(0, 10).map(provider => provider.id))
    expect(apiMocks.getProvidersSummary).toHaveBeenCalledTimes(1)
  })

  it.each([
    ['legacy Key groups', '*', () => { workspace.groups['group-a']!.default_policy.priority_mode = 'global_key' }],
    ['a selected model without matching providers', 'Missing Model', () => useConfigurations(['Missing Model'])],
  ] as const)('keeps ranking and group enablement editable for %s', async (_case, model, setup) => {
    mockProviders()
    setup()
    const root = await mountView()
    expect(items(root)[0]!.querySelector<HTMLButtonElement>('[data-provider-drag-handle]')?.disabled).toBe(false)
    await setPriority(root, 'Provider 1', '7')
    expect(workspace.groups['group-a']!.default_policy.priority_mode).toBe('provider')
    expect(priorityOverrides(model)['provider-1']).toBe(7)
    await click(groupToggle(items(root)[0]!, 'Provider 1'))
    expect(enabledOverrides(model)).toEqual({ 'provider-1': false })
    expect(workspace.groups['group-a']!.disabled_providers).toEqual([])
    expect(order(root)).toEqual(['provider-1', 'provider-2', 'provider-3', 'provider-4'])
    expect(workspace.updatePriorityPolicy).toHaveBeenCalledTimes(2)
  })

  it('disables ranking and membership before a configuration is selected without blocking provider creation', async () => {
    mockProviders()
    workspace.selectionReady = false
    const root = await mountView()
    expect(order(root)).toEqual(['provider-1', 'provider-2', 'provider-3', 'provider-4'])
    const row = items(root)[0]!
    expect(row.querySelector<HTMLButtonElement>('button[aria-label$="的组内优先级"]')!.disabled).toBe(true)
    expect(row.querySelector<HTMLButtonElement>('[data-provider-drag-handle]')!.disabled).toBe(true)
    const toggle = groupToggle(row, 'Provider 1')
    expect(toggle.disabled).toBe(true)
    await click(toggle)
    await click(button(root, '新增提供商'))
    expect(root.querySelector('[data-routing-group-id="group-a"]')).not.toBeNull()
    expect(workspace.updatePriorityPolicy).not.toHaveBeenCalled()
  })

  it('passes the current group to creation and captures it until the dialog closes', async () => {
    const root = await mountView('/admin/providers?group=group-b')
    await click(button(root, '新增提供商'))
    const form = root.querySelector<HTMLElement>('[data-provider-form]')!
    expect([form.dataset.routingGroupId, form.dataset.routingGroupName]).toEqual(['group-b', 'Group group-b'])
    await router!.push('/admin/providers?group=group-a')
    await settle()
    expect(form.dataset.routingGroupId).toBe('group-b')
  })

  it('does not create a provider before the new group has been saved', async () => {
    const root = await mountView('/admin/providers?group=new')
    await click(button(root, '新增提供商'))
    expect(root.querySelector('[data-provider-form]')).toBeNull()
    expect(toastMocks.info).toHaveBeenCalledWith('请先保存新分组，再添加提供商')
    expect(workspace.ensureSaved).not.toHaveBeenCalled()
  })

  it('edits provider priority and membership in an unsaved group without saving it', async () => {
    const providers = mockProviders()
    workspace.groups.new = { ...createEmptyRoutingGroupConfig(), disabled_providers: ['provider-4'] }
    const saved = structuredClone({ a: workspace.groups['group-a'], b: workspace.groups['group-b'] })
    const root = await mountView('/admin/providers?group=new')
    await setPriority(root, 'Provider 4', '0')
    expect(order(root)).toEqual(['provider-4', 'provider-1', 'provider-2', 'provider-3'])
    const toggle = groupToggle(items(root)[0]!, 'Provider 4')
    expect(toggle.getAttribute('aria-pressed')).toBe('false')
    await click(toggle)
    expect(toggle.getAttribute('aria-pressed')).toBe('true')
    expect(workspace.groups.new!.disabled_providers).toEqual(['provider-4'])
    expect(enabledOverrides('*', 'new')).toEqual({ 'provider-4': true })
    expect(priorityOverrides('*', 'new')['provider-4']).toBe(0)
    expect(workspace.updatePriorityPolicy).toHaveBeenCalledTimes(2)
    expect({ a: workspace.groups['group-a'], b: workspace.groups['group-b'] }).toEqual(saved)
    for (const spy of [workspace.updateDraftConfig, workspace.ensureSaved, workspace.refreshGroups, apiMocks.updateProvider]) expect(spy).not.toHaveBeenCalled()
    expect(providers.map(provider => provider.provider_priority)).toEqual([10, 20, 30, 40])
    expect(router!.currentRoute.value.query.group).toBe('new')
    noDrawer(root)
  })
})

describe('ProviderManagement group priority ordering', () => {
  it.each([
    ['the default configuration', '*'],
    ['a shared model configuration', 'Model One'],
  ] as const)('drags table rows in %s, synchronizes the mobile list, and updates only the group draft', async (_case, model) => {
    const providers = mockProviders()
    if (model !== '*') useConfigurations(['Model One', 'Model Two'])
    const root = await mountView()
    const { handle, target } = startDrag(root, 'provider-1', 'provider-3')
    await settle()
    expect(target.classList.contains('ring-2')).toBe(true)
    expect(items(root)[0]?.classList.contains('opacity-40')).toBe(true)
    await drop(handle)
    const expected = ['provider-2', 'provider-3', 'provider-1', 'provider-4']
    expect(order(root)).toEqual(expected)
    expect(order(root, 'mobile')).toEqual(expected)
    noDrawer(root)
    expect(apiMocks.updateProvider).not.toHaveBeenCalled()
    expect(providers.map(provider => provider.provider_priority)).toEqual([10, 20, 30, 40])
    expect(priorityOverrides(model)).toEqual({ 'provider-2': 0, 'provider-3': 1, 'provider-1': 2, 'provider-4': 3 })
    // Models sharing a configuration keep one order.
    if (model !== '*') expect(priorityOverrides('Model Two')).toEqual(priorityOverrides(model))
    expect(workspace.updatePriorityPolicy).toHaveBeenCalledOnce()
  })

  it('supports mobile touch dragging and retains the group draft across resource refresh and remounts', async () => {
    mockProviders()
    let root = await mountView()
    await drop(startDrag(root, 'provider-4', 'provider-1', 'touch', 'mobile').handle)
    const expected = ['provider-4', 'provider-1', 'provider-2', 'provider-3']
    expect(order(root)).toEqual(expected)
    await click(button(root, '刷新'))
    expect(order(root)).toEqual(expected)
    cleanupMounted()
    root = await mountView()
    expect(order(root)).toEqual(expected)
  })

  it.each(['escape', 'pointercancel', 'outside'] as const)('cancels a drag without saving when cancelled by %s', async (reason) => {
    mockProviders()
    const root = await mountView()
    const { handle, hitTest } = startDrag(root, 'provider-1', 'provider-3')
    if (reason === 'escape') window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))
    else if (reason === 'pointercancel') window.dispatchEvent(pointerEvent('pointercancel', 100, 200))
    else hitTest.mockReturnValue(null)
    await drop(handle)
    expect(order(root)).toEqual(['provider-1', 'provider-2', 'provider-3', 'provider-4'])
    expect(workspace.updatePriorityPolicy).not.toHaveBeenCalled()
    expect(root.querySelector('.opacity-40')).toBeNull()
    noDrawer(root)
  })

  it('does not reorder on a handle click or a secondary mouse button', async () => {
    mockProviders()
    const root = await mountView()
    const handle = items(root)[0]!.querySelector<HTMLButtonElement>('[data-provider-drag-handle]')!
    handle.dispatchEvent(pointerEvent('pointerdown', 40, 100))
    window.dispatchEvent(pointerEvent('pointermove', 42, 101))
    window.dispatchEvent(pointerEvent('pointerup', 42, 101))
    handle.click()
    handle.dispatchEvent(pointerEvent('pointerdown', 40, 100, { button: 2 }))
    window.dispatchEvent(pointerEvent('pointermove', 100, 200))
    window.dispatchEvent(pointerEvent('pointerup', 100, 200))
    await settle()
    expect(order(root)).toEqual(['provider-1', 'provider-2', 'provider-3', 'provider-4'])
    noDrawer(root)
  })

  it('keeps hidden providers in the complete group order while dragging a filtered result', async () => {
    mockProviders(4, index => ({ description: index % 2 === 0 ? 'filtered' : 'other' }))
    const root = await mountView()
    await search(root, 'filtered')
    expect(order(root)).toEqual(['provider-1', 'provider-3'])
    await drop(startDrag(root, 'provider-1', 'provider-3').handle)
    expect(order(root)).toEqual(['provider-3', 'provider-1'])
    await click(button(root, '重置筛选'))
    expect(order(root)).toEqual(['provider-2', 'provider-3', 'provider-1', 'provider-4'])
    expect(apiMocks.getProvidersSummary).toHaveBeenCalledTimes(1)
  })

  it('supports keyboard ordering and keeps focus on the moved handle', async () => {
    mockProviders()
    const root = await mountView()
    const handle = items(root)[0]!.querySelector<HTMLButtonElement>('[data-provider-drag-handle]')!
    handle.focus()
    handle.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true, cancelable: true }))
    await settle()
    expect(order(root)).toEqual(['provider-2', 'provider-1', 'provider-3', 'provider-4'])
    expect(document.activeElement).toBe(handle)
    expect(root.querySelector('[role="status"]')?.textContent).toContain('调度顺序已调整')
    noDrawer(root)
    handle.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowLeft', bubbles: true, cancelable: true }))
    await settle()
    expect(order(root)).toEqual(['provider-1', 'provider-2', 'provider-3', 'provider-4'])
  })

  it('keeps the group order across local pages and page-size changes', async () => {
    mockProviders(12)
    localStorage.setItem('provider-management-page-size', '50')
    let root = await mountView()
    await drop(startDrag(root, 'provider-12', 'provider-1').handle)
    expect(order(root)[0]).toBe('provider-12')
    cleanupMounted()
    localStorage.setItem('provider-management-page-size', '10')
    root = await mountView()
    expect(order(root)).toEqual(['provider-12', ...Array.from({ length: 9 }, (_, index) => `provider-${index + 1}`)])
    await click(root.querySelector('button[aria-label="第 2 页"]'))
    expect(order(root)).toEqual(['provider-10', 'provider-11'])
    await click(root.querySelector('button[aria-label="第 1 页"]'))
    expect(order(root)[0]).toBe('provider-12')
    expect(workspace.updatePriorityPolicy).toHaveBeenCalledOnce()
  })
})
