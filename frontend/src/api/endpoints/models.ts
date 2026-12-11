import client from '../client'
import type { Model, ModelCreate, ModelUpdate } from './types'

export interface BatchAssignModelsResult {
  success: Array<{
    global_model_id: string
    global_model_name: string
    model_id: string
  }>
  errors: Array<{
    global_model_id: string
    error: string
  }>
}

/**
 * 获取 Provider 的所有模型
 */
export async function getProviderModels(
  providerId: string,
  params?: {
    is_active?: boolean
    skip?: number
    limit?: number
  }
): Promise<Model[]> {
  const response = await client.get<Model[]>(`/api/admin/providers/${providerId}/models`, { params })
  return response.data
}

/**
 * 创建模型
 */
export async function createModel(providerId: string, data: ModelCreate): Promise<Model> {
  const response = await client.post<Model>(`/api/admin/providers/${providerId}/models`, data)
  return response.data
}

/**
 * 更新模型
 */
export async function updateModel(providerId: string, modelId: string, data: ModelUpdate): Promise<Model> {
  const response = await client.patch<Model>(`/api/admin/providers/${providerId}/models/${modelId}`, data)
  return response.data
}

/**
 * 删除模型
 */
export async function deleteModel(providerId: string, modelId: string): Promise<{ message: string }> {
  const response = await client.delete<{ message: string }>(`/api/admin/providers/${providerId}/models/${modelId}`)
  return response.data
}

/**
 * 批量为 Provider 关联 GlobalModels
 */
export async function batchAssignModelsToProvider(
  providerId: string,
  globalModelIds: string[]
): Promise<BatchAssignModelsResult> {
  const response = await client.post<BatchAssignModelsResult>(
    `/api/admin/providers/${providerId}/assign-global-models`,
    { global_model_ids: globalModelIds }
  )
  return response.data
}
