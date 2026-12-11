import { beforeEach, describe, expect, it, vi } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import type { UserAnnouncement as Announcement } from '@/api/announcements'
import type { UnreadAnnouncements } from '@/api/types/UnreadAnnouncements'
import type { UserAnnouncementPage } from '@/api/types/UserAnnouncementPage'

const api = vi.hoisted(() => ({
  feed: vi.fn(),
  unread: vi.fn(),
  markRead: vi.fn(),
  markAllRead: vi.fn(),
}))

vi.mock('@/api/announcements', () => ({ announcementApi: api }))

import { useAnnouncementStore } from '@/stores/announcements'

function notice(id: string, overrides: Partial<Announcement> = {}): Announcement {
  return {
    id,
    title: `Notice ${id}`,
    content: `Content ${id}`,
    type: 'info',
    priority: 0,
    is_pinned: false,
    is_active: true,
    requires_ack: false,
    is_read: false,
    author: { id: 'author', username: 'Author' },
    start_time: null,
    end_time: null,
    created_at: '2026-09-15T00:00:00Z',
    updated_at: '2026-09-15T00:00:00Z',
    ...overrides,
  }
}

function page(items: Announcement[], total: number, unread_count: number): UserAnnouncementPage {
  return { items, total, unread_count }
}

function status(count: number, required: Announcement[] = []): UnreadAnnouncements {
  return { count, required }
}

function deferred<T>() {
  let resolve!: (value: T) => void
  let reject!: (error: Error) => void
  const promise = new Promise<T>((resolvePromise, rejectPromise) => {
    resolve = resolvePromise
    reject = rejectPromise
  })
  return { promise, resolve, reject }
}

beforeEach(() => {
  setActivePinia(createPinia())
  vi.resetAllMocks()
  api.feed.mockResolvedValue(page([], 0, 0))
  api.unread.mockResolvedValue(status(0))
  api.markRead.mockResolvedValue(undefined)
  api.markAllRead.mockResolvedValue(undefined)
})

describe('announcement store loading', () => {
  it('does not fetch while logged out and clears all personal state on logout', async () => {
    const store = useAnnouncementStore()
    await Promise.all([store.refresh(), store.loadList(), store.markRead('notice'), store.markAllRead()])
    expect(api.feed).not.toHaveBeenCalled()
    expect(api.unread).not.toHaveBeenCalled()
    expect(api.markRead).not.toHaveBeenCalled()
    expect(api.markAllRead).not.toHaveBeenCalled()

    store.resetSession('alice')
    api.feed.mockResolvedValue(page([notice('alice-notice')], 50, 40))
    await store.loadList()
    store.resetSession(null)
    expect(store.items).toEqual([])
    expect(store.requiredItems).toEqual([])
    expect(store.unreadCount).toBeNull()
    expect(store.total).toBe(0)
    expect(store.hasMore).toBe(false)
    expect(store.loading).toBe(false)
    expect(store.error).toBeNull()
  })

  it('shares one status fetch across header consumers and uses the global count', async () => {
    const desktop = useAnnouncementStore()
    const mobile = useAnnouncementStore()
    expect(mobile).toBe(desktop)
    desktop.resetSession('alice')
    const unread = deferred<UnreadAnnouncements>()
    api.unread.mockReturnValue(unread.promise)

    const first = desktop.refreshStatus()
    const second = mobile.refreshStatus()
    expect(api.unread).toHaveBeenCalledTimes(1)
    unread.resolve(status(87, [notice('required', { requires_ack: true })]))
    await Promise.all([first, second])
    expect(desktop.unreadCount).toBe(87)
    expect(mobile.requiredItems.map(item => item.id)).toEqual(['required'])
    expect(desktop.items).toEqual([])

    api.feed.mockResolvedValue(page([notice('first-page-item')], 100, 87))
    await mobile.loadList()
    expect(desktop.unreadCount).toBe(87)
    expect(desktop.items).toHaveLength(1)
    expect(desktop.total).toBe(100)
    expect(desktop.hasMore).toBe(true)
  })

  it('loads further pages using loaded offsets while retaining server totals and unread counts', async () => {
    const store = useAnnouncementStore()
    store.resetSession('alice')
    const items = Array.from({ length: 45 }, (_, index) => notice(`notice-${index}`))
    api.feed
      .mockResolvedValueOnce(page(items.slice(0, 20), 45, 38))
      .mockResolvedValueOnce(page(items.slice(20, 40), 45, 37))
      .mockResolvedValueOnce(page(items.slice(40), 45, 36))

    await store.loadList()
    expect(store.hasMore).toBe(true)
    await store.loadList(true)
    expect(store.items).toHaveLength(40)
    expect(store.total).toBe(45)
    expect(store.unreadCount).toBe(37)
    await store.loadList(true)
    expect(store.items.map(item => item.id)).toEqual(items.map(item => item.id))
    expect(store.unreadCount).toBe(36)
    expect(store.hasMore).toBe(false)
    await store.loadList(true)
    expect(api.feed.mock.calls.map(([query]) => query)).toEqual([
      { limit: 20, offset: 0 },
      { limit: 20, offset: 20 },
      { limit: 20, offset: 40 },
    ])
  })

  it('advances by consumed page rows even when later pages repeat announcements', async () => {
    const store = useAnnouncementStore()
    store.resetSession('alice')
    const items = Array.from({ length: 39 }, (_, index) => notice(`notice-${index}`))
    api.feed
      .mockResolvedValueOnce(page(items.slice(0, 20), 41, 35))
      .mockResolvedValueOnce(page([items[18]!, items[19]!, ...items.slice(20, 38)], 41, 34))
      .mockResolvedValueOnce(page(items.slice(38), 41, 33))

    await store.loadList()
    await store.loadList(true)
    expect(store.items).toHaveLength(38)
    expect(store.hasMore).toBe(true)
    await store.loadList(true)

    expect(api.feed.mock.calls.map(([query]) => query.offset)).toEqual([0, 20, 40])
    expect(store.items.map(item => item.id)).toEqual(items.map(item => item.id))
    expect(store.total).toBe(41)
    expect(store.unreadCount).toBe(33)
    expect(store.hasMore).toBe(false)
    await store.loadList(true)
    expect(api.feed).toHaveBeenCalledTimes(3)
  })

  it('retains loaded rows and counts when load-more fails, then retries the same offset', async () => {
    const store = useAnnouncementStore()
    store.resetSession('alice')
    api.feed.mockResolvedValueOnce(page([notice('first')], 2, 2))
    await store.loadList()
    api.feed.mockRejectedValueOnce(new Error('unavailable'))
    await store.loadList(true)
    expect(store.items.map(item => item.id)).toEqual(['first'])
    expect(store.total).toBe(2)
    expect(store.unreadCount).toBe(2)
    expect(store.hasMore).toBe(true)
    expect(store.loading).toBe(false)
    expect(store.error).toBeTruthy()
    api.feed.mockResolvedValueOnce(page([notice('second')], 2, 2))
    await store.loadList(true)
    expect(api.feed).toHaveBeenLastCalledWith({ limit: 20, offset: 1 })
    expect(store.items.map(item => item.id)).toEqual(['first', 'second'])
    expect(store.error).toBeNull()
  })

  it('retains prior status when polling fails and exposes the failure', async () => {
    const store = useAnnouncementStore()
    store.resetSession('alice')
    api.unread.mockResolvedValueOnce(status(30, [notice('required', { requires_ack: true })]))
    await store.refreshStatus()
    api.unread.mockRejectedValueOnce(new Error('unavailable'))
    await store.refreshStatus()
    expect(store.unreadCount).toBe(30)
    expect(store.requiredItems.map(item => item.id)).toEqual(['required'])
    expect(store.error).toBeTruthy()
  })
})

describe('announcement acknowledgements', () => {
  it('updates list and badge while refilling a required queue larger than twenty', async () => {
    const store = useAnnouncementStore()
    store.resetSession('alice')
    const all = Array.from({ length: 23 }, (_, index) => notice(`required-${index}`, { requires_ack: true }))
    const acknowledged = new Set<string>()
    const unread = () => all.filter(item => !acknowledged.has(item.id))
    api.feed.mockImplementation(async () => page(all.slice(0, 20), 23, unread().length))
    api.unread.mockImplementation(async () => status(unread().length, unread().slice(0, 20)))
    api.markRead.mockImplementation(async (id: string) => { acknowledged.add(id) })

    await Promise.all([store.loadList(), store.refreshStatus()])
    expect(store.requiredItems).toHaveLength(20)
    for (const [index, item] of all.entries()) {
      expect(store.requiredItems[0]?.id).toBe(item.id)
      await store.markRead(item.id)
      expect(store.unreadCount).toBe(22 - index)
      expect(store.requiredItems.some(required => required.id === item.id)).toBe(false)
    }
    expect(store.requiredItems).toEqual([])
    expect(store.items.every(item => item.is_read)).toBe(true)
    expect(api.markRead.mock.calls.map(([id]) => id)).toEqual(all.map(item => item.id))
    expect(api.unread).toHaveBeenCalledTimes(24)
  })

  it('deduplicates one pending acknowledgement and leaves unread state on failure', async () => {
    const store = useAnnouncementStore()
    store.resetSession('alice')
    const item = notice('required', { requires_ack: true })
    store.items = [item]
    store.requiredItems = [item]
    store.unreadCount = 7
    const write = deferred<void>()
    api.markRead.mockReturnValueOnce(write.promise)
    const first = store.markRead(item.id)
    const second = store.markRead(item.id)
    const failures = Promise.allSettled([first, second])
    expect(api.markRead).toHaveBeenCalledTimes(1)
    expect(store.unreadCount).toBe(7)
    write.reject(new Error('write failed'))
    expect((await failures).every(result => result.status === 'rejected')).toBe(true)
    expect(store.items[0]?.is_read).toBe(false)
    expect(store.requiredItems.map(required => required.id)).toEqual([item.id])
    expect(store.unreadCount).toBe(7)
    expect(api.unread).not.toHaveBeenCalled()
  })

  it('does not allow pre-acknowledgement list or status responses to resurrect an unread item', async () => {
    const store = useAnnouncementStore()
    store.resetSession('alice')
    const item = notice('required', { requires_ack: true })
    store.items = [item]
    store.requiredItems = [item]
    store.unreadCount = 1
    const oldList = deferred<UserAnnouncementPage>()
    const oldStatus = deferred<UnreadAnnouncements>()
    api.feed.mockReturnValueOnce(oldList.promise)
    api.unread.mockReturnValueOnce(oldStatus.promise)
    const listRequest = store.loadList()
    const statusRequest = store.refreshStatus()

    await store.markRead(item.id)
    expect(store.items[0]?.is_read).toBe(true)
    expect(store.unreadCount).toBe(0)
    oldList.resolve(page([item], 1, 1))
    oldStatus.resolve(status(1, [item]))
    await Promise.all([listRequest, statusRequest])
    expect(store.items[0]?.is_read).toBe(true)
    expect(store.requiredItems).toEqual([])
    expect(store.unreadCount).toBe(0)
    expect(store.loading).toBe(false)
  })

  it('only clears all reads after a successful write and preserves state after a rejected write', async () => {
    const store = useAnnouncementStore()
    store.resetSession('alice')
    const item = notice('required', { requires_ack: true })
    store.items = [item]
    store.requiredItems = [item]
    store.unreadCount = 60
    const rejected = deferred<void>()
    api.markAllRead.mockReturnValueOnce(rejected.promise)
    const failed = expect(store.markAllRead()).rejects.toThrow('write failed')
    await store.markAllRead()
    expect(api.markAllRead).toHaveBeenCalledTimes(1)
    expect(store.markingAll).toBe(true)
    expect(store.unreadCount).toBe(60)
    rejected.reject(new Error('write failed'))
    await failed
    expect(store.markingAll).toBe(false)
    expect(store.unreadCount).toBe(60)
    expect(store.items[0]?.is_read).toBe(false)
    expect(store.requiredItems).toHaveLength(1)

    api.unread.mockRejectedValueOnce(new Error('refresh failed'))
    await store.markAllRead()
    expect(store.items[0]?.is_read).toBe(true)
    expect(store.requiredItems).toEqual([])
    expect(store.unreadCount).toBe(0)
    expect(store.markingAll).toBe(false)
    expect(store.error).toBeTruthy()
  })
})

describe('announcement session isolation', () => {
  it('ignores old account list and status responses even after switching back to that account', async () => {
    const store = useAnnouncementStore()
    store.resetSession('alice')
    const oldList = deferred<UserAnnouncementPage>()
    const oldStatus = deferred<UnreadAnnouncements>()
    api.feed.mockReturnValueOnce(oldList.promise)
    api.unread.mockReturnValueOnce(oldStatus.promise)
    const listRequest = store.loadList()
    const statusRequest = store.refreshStatus()
    store.resetSession('bob')
    store.resetSession('alice')
    const current = notice('new-session-notice', { requires_ack: true })
    api.feed.mockResolvedValueOnce(page([current], 1, 1))
    api.unread.mockResolvedValueOnce(status(1, [current]))
    await Promise.all([store.loadList(), store.refreshStatus()])

    oldList.resolve(page([notice('old-secret')], 99, 90))
    oldStatus.resolve(status(90, [notice('old-required', { requires_ack: true })]))
    await Promise.all([listRequest, statusRequest])
    expect(store.items.map(item => item.id)).toEqual([current.id])
    expect(store.requiredItems.map(item => item.id)).toEqual([current.id])
    expect(store.total).toBe(1)
    expect(store.unreadCount).toBe(1)
    expect(store.error).toBeNull()
  })

  it.each(['one', 'all'] as const)('ignores a late %s acknowledgement from a previous session', async operation => {
    const store = useAnnouncementStore()
    store.resetSession('alice')
    const item = notice('same-notice', { requires_ack: true })
    store.items = [item]
    store.requiredItems = [item]
    store.unreadCount = 1
    const write = deferred<void>()
    if (operation === 'one') api.markRead.mockReturnValueOnce(write.promise)
    else api.markAllRead.mockReturnValueOnce(write.promise)
    const request = operation === 'one' ? store.markRead(item.id) : store.markAllRead()
    store.resetSession('bob')
    store.items = [{ ...item }]
    store.requiredItems = [{ ...item }]
    store.unreadCount = 5
    write.resolve()
    await request
    expect(store.items[0]?.is_read).toBe(false)
    expect(store.requiredItems.map(required => required.id)).toEqual([item.id])
    expect(store.unreadCount).toBe(5)
    expect(store.markingAll).toBe(false)
    expect(api.unread).not.toHaveBeenCalled()
  })
})
