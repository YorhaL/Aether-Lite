import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { nextTick } from 'vue'
import type { ProviderWithEndpointsSummary } from '@/api/endpoints/types'
import { flushPromises, mountComponent } from '@/tests/helpers/mount'
import ProviderFormDialog from '../ProviderFormDialog.vue'

const api = vi.hoisted(() => ({ createProvider: vi.fn(), updateProvider: vi.fn() }))
vi.mock('@/api/endpoints', () => api)
vi.mock('@/composables/useToast', () => ({ useToast: () => ({ success: vi.fn(), error: vi.fn() }) }))

const SCOPE_NOTE = '其他策略分组中默认禁用'

async function mountDialog(props: { routingGroupId?: string; routingGroupName?: string; provider?: ProviderWithEndpointsSummary } = {}) {
  mountComponent(ProviderFormDialog, { props: { modelValue: true, ...props } })
  await flushPromises(4)
}

async function submit(text: string, name?: string) {
  if (name) {
    const input = document.body.querySelector<HTMLInputElement>('#name')!
    input.value = name
    input.dispatchEvent(new Event('input', { bubbles: true }))
    await nextTick()
  }
  const button = [...document.body.querySelectorAll<HTMLButtonElement>('button')].find(item => item.textContent?.trim() === text)!
  button.click()
  await flushPromises(4)
}

beforeEach(() => {
  vi.clearAllMocks()
  api.createProvider.mockResolvedValue({ id: 'new-provider' })
  api.updateProvider.mockResolvedValue({ id: 'existing-provider' })
})
afterEach(() => { document.body.innerHTML = '' })

describe('ProviderFormDialog routing group assignment', () => {
  it('explains the creation scope and submits the selected routing group', async () => {
    await mountDialog({ routingGroupId: 'group-b', routingGroupName: '备用策略' })
    expect(document.body.textContent).toContain('备用策略')
    expect(document.body.textContent).toContain(SCOPE_NOTE)
    await submit('创建', 'New Provider')
    expect(api.createProvider).toHaveBeenCalledWith(expect.objectContaining({ name: 'New Provider', routing_group_id: 'group-b' }))
    expect(api.updateProvider).not.toHaveBeenCalled()
  })

  it('keeps creation without a group compatible with the existing API', async () => {
    await mountDialog()
    expect(document.body.textContent).not.toContain(SCOPE_NOTE)
    await submit('创建', 'New Provider')
    expect(api.createProvider).toHaveBeenCalledOnce()
    expect(api.createProvider.mock.calls[0]![0].routing_group_id).toBeUndefined()
  })

  it('does not change group membership when editing an existing provider', async () => {
    await mountDialog({
      routingGroupId: 'group-b', routingGroupName: '备用策略',
      provider: { id: 'existing-provider', name: 'Existing', provider_priority: 10, is_active: true } as ProviderWithEndpointsSummary,
    })
    expect(document.body.textContent).not.toContain(SCOPE_NOTE)
    await submit('保存')
    expect(api.updateProvider).toHaveBeenCalledWith('existing-provider', expect.objectContaining({ name: 'Existing' }))
    expect(api.updateProvider.mock.calls[0]![1]).not.toHaveProperty('routing_group_id')
    expect(api.createProvider).not.toHaveBeenCalled()
  })
})
