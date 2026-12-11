import apiClient from './client'
import type { BackgroundTaskKind } from './types/BackgroundTaskKind'
import type { BackgroundTaskStatus } from './types/BackgroundTaskStatus'
import type { TaskRunDetail } from './types/TaskRunDetail'
import type { TaskRunPage } from './types/TaskRunPage'
import type { TaskStats } from './types/TaskStats'

export type { BackgroundTaskEvent } from './types/BackgroundTaskEvent'
export type { BackgroundTaskKind } from './types/BackgroundTaskKind'
export type { BackgroundTaskStatus } from './types/BackgroundTaskStatus'
export type { TaskRunDetail } from './types/TaskRunDetail'
export type { TaskRunSummary } from './types/TaskRunSummary'
export type { TaskStats } from './types/TaskStats'

export interface TaskRunFilter {
  status?: BackgroundTaskStatus
  kind?: BackgroundTaskKind
  task_key?: string
  trigger?: string
  limit?: number
  offset?: number
}

export const tasksApi = {
  async list(params: TaskRunFilter = {}): Promise<TaskRunPage> {
    const response = await apiClient.get<TaskRunPage>('/api/admin/tasks', { params })
    return response.data
  },

  async stats(): Promise<TaskStats> {
    const response = await apiClient.get<TaskStats>('/api/admin/tasks/stats')
    return response.data
  },

  async get(runId: string): Promise<TaskRunDetail> {
    const response = await apiClient.get<TaskRunDetail>(`/api/admin/tasks/${runId}`)
    return response.data
  },

  async cancel(runId: string): Promise<void> {
    await apiClient.post(`/api/admin/tasks/${runId}/cancel`)
  },
}
