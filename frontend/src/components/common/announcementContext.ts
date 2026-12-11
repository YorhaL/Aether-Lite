import type { InjectionKey } from 'vue'
import type { UserAnnouncement as Announcement } from '@/api/announcements'

export const openAnnouncementKey: InjectionKey<(announcement: Announcement) => void> = Symbol('open-announcement')
