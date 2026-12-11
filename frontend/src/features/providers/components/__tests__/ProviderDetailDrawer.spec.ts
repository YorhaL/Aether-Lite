import { beforeEach, describe, expect, it, vi } from 'vitest'
import { flushPromises, mountComponent } from '@/tests/helpers/mount'
import ProviderDetailDrawer from '../ProviderDetailDrawer.vue'
import { makeProviderKey } from './providerKey.fixture'

const api = vi.hoisted(() => Object.fromEntries([
  'getProvider', 'getProviderEndpoints', 'getProviderKeysPage', 'getProviderModels', 'getProviderMappingPreview',
  'updateProviderKey', 'recoverKeyHealth', 'revealEndpointKey', 'deleteEndpointKey',
].map(name => [name, vi.fn()])))
const clipboard = vi.hoisted(() => vi.fn())
const stub = vi.hoisted(() => async (name: string) => {
  const { h } = await import('vue')
  return { default: { inheritAttrs: false, render: () => h('i', { 'data-stub': name }) } }
})

vi.mock('@/api/endpoints', () => ({ ...api, API_FORMAT_ORDER: ['openai:chat'], sortApiFormats: (f: string[]) => f }))
vi.mock('@/composables/useClipboard', () => ({ useClipboard: () => ({ copyToClipboard: clipboard }) }))
vi.mock('@/composables/useToast', () => ({ useToast: () => ({ success: vi.fn(), error: vi.fn() }) }))
vi.mock('../BatchAssignModelsDialog.vue', () => stub('BatchAssignModelsDialog'))
vi.mock('../EndpointFormDialog.vue', () => stub('EndpointFormDialog'))
vi.mock('../FailoverRulesDialog.vue', () => stub('FailoverRulesDialog'))
vi.mock('../KeyAllowedModelsEditDialog.vue', () => stub('KeyAllowedModelsEditDialog'))
vi.mock('../KeyFormDialog.vue', () => stub('KeyFormDialog'))
vi.mock('../provider-tabs/ModelsTab.vue', () => stub('ModelsTab'))
vi.mock('../provider-tabs/ModelMappingTab.vue', () => stub('ModelMappingTab'))
vi.mock('../ProviderModelFormDialog.vue', () => stub('ProviderModelFormDialog'))

const provider = { id: 'p1', name: 'Acme', is_active: true, website: 'https://acme.test', failover_rules: { stop_on_transport_errors: true } }

beforeEach(() => {
  document.body.innerHTML = ''
  Object.values(api).forEach(fn => fn.mockReset())
  api.getProvider.mockResolvedValue(provider)
  api.getProviderEndpoints.mockResolvedValue([{ id: 'e1', api_format: 'openai:chat', is_active: true }])
  api.getProviderKeysPage.mockResolvedValue({
    keys: [makeProviderKey({ health_score: 0.42, circuit_breaker_open: true }), makeProviderKey({ id: 'k2', name: '', is_active: false })],
    total: 6, page: 1, page_size: 4,
  })
  api.getProviderModels.mockResolvedValue([])
  api.getProviderMappingPreview.mockResolvedValue(null)
  api.revealEndpointKey.mockResolvedValue({ api_key: 'sk-full' })
  api.updateProviderKey.mockResolvedValue(makeProviderKey({ is_active: false }))
})

async function mountDrawer() {
  const onRefresh = vi.fn()
  mountComponent(ProviderDetailDrawer, { props: { providerId: 'p1', open: true, onRefresh }, withI18n: true })
  await flushPromises(8)
  const byTitle = (title: string) => [...document.body.querySelectorAll<HTMLElement>(`[title="${title}"]`)]
  return { onRefresh, byTitle, text: () => document.body.textContent || '' }
}

describe('ProviderDetailDrawer', () => {
  it('loads all provider resources and renders header, keys and pagination', async () => {
    const { text, byTitle } = await mountDrawer()
    expect(api.getProviderKeysPage).toHaveBeenCalledWith('p1', { page: 1, page_size: 4 })
    for (const fn of [api.getProvider, api.getProviderEndpoints, api.getProviderModels, api.getProviderMappingPreview]) {
      expect(fn).toHaveBeenCalledWith('p1')
    }
    expect(text()).toContain('Acme')
    expect(text()).toContain('https://acme.test')
    expect(text()).toContain('未命名密钥')
    expect(text()).toContain('6 · 1 / 2')
    expect(document.body.querySelector('[data-testid="provider-key-health"]')?.textContent).toContain('42%')
    expect(document.body.querySelector('[data-testid="provider-key-circuit-badge"]')).toBeTruthy()
    expect(byTitle('点击停用').length + byTitle('点击启用').length).toBeGreaterThanOrEqual(3)
  })

  it('copies key names and revealed secrets, caching the reveal', async () => {
    const { byTitle } = await mountDrawer()
    document.body.querySelector<HTMLElement>('[data-testid="provider-key-name"]')!.click()
    expect(clipboard).toHaveBeenCalledWith('Primary key')
    byTitle('复制密钥')[0].click()
    await flushPromises()
    byTitle('复制密钥')[0].click()
    await flushPromises()
    expect(clipboard).toHaveBeenLastCalledWith('sk-full')
    expect(api.revealEndpointKey).toHaveBeenCalledTimes(1)
  })

  it('toggles a key and notifies the parent', async () => {
    const { onRefresh } = await mountDrawer()
    document.body.querySelector<HTMLButtonElement>('[data-testid="provider-key-toggle-active"]')!.click()
    await flushPromises()
    expect(api.updateProviderKey).toHaveBeenCalledWith('provider-key-1', { is_active: false })
    expect(onRefresh).toHaveBeenCalled()
  })
})

describe('ProviderDetailDrawer child dialogs', () => {
  it.each([
    ['已配置故障转移规则（点击编辑）', 'FailoverRulesDialog'],
    ['编辑密钥', 'KeyFormDialog'],
    ['模型权限', 'KeyAllowedModelsEditDialog'],
  ])('opens one dialog at a time from "%s"', async (title, name) => {
    const { byTitle } = await mountDrawer()
    byTitle(title)[0].click()
    await flushPromises()
    expect([...document.body.querySelectorAll<HTMLElement>('[data-stub$=Dialog]')].map(el => el.dataset.stub)).toEqual([name])
  })
})
