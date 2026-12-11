import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { nextTick } from 'vue'
import { flushPromises as flushTicks, mountComponent } from '@/tests/helpers/mount'

import ServerUserSelector from '../ServerUserSelector.vue'

const getAllUsersMock = vi.hoisted(() => vi.fn())

vi.mock('@/api/users', () => ({ usersApi: { getAllUsers: getAllUsersMock } }))
vi.mock('@/components/ui', async () => ({ Input: (await import('@/tests/helpers/uiStubs')).InputStub }))
vi.mock('lucide-vue-next', async () => (await import('@/tests/helpers/uiStubs')).createIconStubs([
  'Check', 'ChevronDown', 'Search',
]))

const alice = { id: 'user-1', username: 'alice', email: 'alice@example.com' }

async function openSelector(props: Record<string, unknown> = {}) {
  const { root } = mountComponent(ServerUserSelector, { props: { modelValue: '__all__', initialUsers: [], dropdown: true, ...props } })
  root.querySelector('button')!.click()
  await nextTick()
  await flushTicks(1)
  return root
}

beforeEach(() => getAllUsersMock.mockReset())
afterEach(() => vi.useRealTimers())

describe('ServerUserSelector', () => {
  it('loads the initial cached batch when opened, and retries after a failure', async () => {
    getAllUsersMock.mockRejectedValueOnce(new Error('unavailable')).mockResolvedValueOnce([alice])
    const root = await openSelector()
    expect(getAllUsersMock).toHaveBeenCalledWith({ search: '', skip: 0, limit: 50, cacheTtlMs: 30_000 })
    expect(root.querySelector('[role="alert"]')?.textContent).toContain('用户加载失败')

    root.querySelector<HTMLButtonElement>('[role="alert"] button')!.click()
    await nextTick()
    await flushTicks(1)
    expect(root.querySelector('[role="alert"]')).toBeNull()
    expect(root.textContent).toContain('alice')
  })

  it('debounces remote search and bypasses cache for typed queries', async () => {
    vi.useFakeTimers()
    getAllUsersMock.mockResolvedValue([])
    const root = await openSelector()
    const input = root.querySelector('input')!
    input.value = 'bob'
    input.dispatchEvent(new Event('input', { bubbles: true }))

    await vi.advanceTimersByTimeAsync(299)
    expect(getAllUsersMock).toHaveBeenCalledTimes(1)
    await vi.advanceTimersByTimeAsync(1)
    expect(getAllUsersMock).toHaveBeenLastCalledWith({ search: 'bob', skip: 0, limit: 50, cacheTtlMs: 0 })
  })

  it('keeps the selected user pinned when search results do not include it', async () => {
    getAllUsersMock.mockResolvedValue([alice])
    const root = await openSelector({
      modelValue: 'user-99',
      initialUsers: [{ id: 'user-99', username: 'pinned', email: 'pinned@example.com' }],
    })
    expect(root.querySelector('button')!.textContent).toContain('pinned')
    expect(root.textContent).toContain('alice')
  })
})
