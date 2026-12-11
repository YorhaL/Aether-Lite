import apiClient from './client'
import type { Announcement } from './types/Announcement'
import type { AnnouncementInput } from './types/AnnouncementInput'
import type { UnreadAnnouncements } from './types/UnreadAnnouncements'
import type { UserAnnouncementPage } from './types/UserAnnouncementPage'

export type { Announcement } from './types/Announcement'
export type { AnnouncementInput } from './types/AnnouncementInput'
export type { AnnouncementKind } from './types/AnnouncementKind'
export type { UserAnnouncement } from './types/UserAnnouncement'

interface Paging {
  limit?: number
  offset?: number
}

export const announcementApi = {
  /** The signed-in user's announcements with read state. */
  async feed(params?: Paging & { unread_only?: boolean }): Promise<UserAnnouncementPage> {
    return (await apiClient.get<UserAnnouncementPage>('/api/me/announcements', { params })).data
  },

  async unread(): Promise<UnreadAnnouncements> {
    return (await apiClient.get<UnreadAnnouncements>('/api/me/announcements/unread')).data
  },

  async markRead(id: string): Promise<void> {
    await apiClient.post(`/api/me/announcements/${encodeURIComponent(id)}/read`)
  },

  async markAllRead(): Promise<void> {
    await apiClient.post('/api/me/announcements/read-all')
  },

  /** Admin: every announcement, including inactive and scheduled ones, with the admin's read state. */
  async list(params?: Paging): Promise<UserAnnouncementPage> {
    return (await apiClient.get<UserAnnouncementPage>('/api/admin/announcements', { params })).data
  },

  async create(input: AnnouncementInput): Promise<Announcement> {
    return (await apiClient.post<Announcement>('/api/admin/announcements', input)).data
  },

  async update(id: string, input: AnnouncementInput): Promise<Announcement> {
    return (await apiClient.patch<Announcement>(`/api/admin/announcements/${encodeURIComponent(id)}`, input)).data
  },

  async remove(id: string): Promise<void> {
    await apiClient.delete(`/api/admin/announcements/${encodeURIComponent(id)}`)
  },
}
