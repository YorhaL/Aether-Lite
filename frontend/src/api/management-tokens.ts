import apiClient from './client'
import type { IssuedManagementToken } from './types/IssuedManagementToken'
import type { ManagementTokenInput } from './types/ManagementTokenInput'
import type { ManagementTokenPage } from './types/ManagementTokenPage'
import type { ManagementTokenPermissionCatalog } from './types/ManagementTokenPermissionCatalog'
import type { ManagementTokenView } from './types/ManagementTokenView'

export type { IssuedManagementToken } from './types/IssuedManagementToken'
export type { ManagementTokenInput } from './types/ManagementTokenInput'
export type { ManagementTokenPermissionCatalogItem } from './types/ManagementTokenPermissionCatalogItem'
export type { ManagementTokenPermissionMode } from './types/ManagementTokenPermissionMode'
export type { ManagementTokenView as ManagementToken } from './types/ManagementTokenView'

export interface ManagementTokenFilter {
  is_active?: boolean
  limit?: number
  offset?: number
}

/** The same operations under `/api/me` (own tokens) and `/api/admin` (every token). */
function tokenApi(basePath: string) {
  return {
    async list(params: ManagementTokenFilter & { user_id?: string } = {}): Promise<ManagementTokenPage> {
      const response = await apiClient.get<ManagementTokenPage>(basePath, { params })
      return response.data
    },
    async create(input: ManagementTokenInput): Promise<IssuedManagementToken> {
      const response = await apiClient.post<IssuedManagementToken>(basePath, input)
      return response.data
    },
    async update(tokenId: string, input: ManagementTokenInput): Promise<ManagementTokenView> {
      const response = await apiClient.patch<ManagementTokenView>(`${basePath}/${tokenId}`, input)
      return response.data
    },
    async remove(tokenId: string): Promise<void> {
      await apiClient.delete(`${basePath}/${tokenId}`)
    },
    async regenerate(tokenId: string): Promise<IssuedManagementToken> {
      const response = await apiClient.post<IssuedManagementToken>(`${basePath}/${tokenId}/regenerate`)
      return response.data
    },
  }
}

export const managementTokenApi = tokenApi('/api/me/management-tokens')

export const adminManagementTokenApi = {
  ...tokenApi('/api/admin/management-tokens'),

  async permissionCatalog(): Promise<ManagementTokenPermissionCatalog> {
    const response = await apiClient.get<ManagementTokenPermissionCatalog>('/api/admin/management-tokens/permissions')
    return response.data
  },
}
