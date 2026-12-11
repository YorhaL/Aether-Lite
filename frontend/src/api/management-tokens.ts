/**
 * Management Token API
 */

import apiClient from './client'

// ============== 类型定义 ==============

export interface ManagementToken {
  id: string
  user_id: string
  name: string
  description?: string
  token_display: string
  allowed_ips?: string[] | null
  permissions?: string[] | null
  permission_mode?: 'legacy_full' | 'full' | 'read_only' | 'custom'
  permission_summary?: string
  expires_at?: string | null
  last_used_at?: string | null
  last_used_ip?: string | null
  usage_count: number
  is_active: boolean
  created_at: string
  updated_at: string
  user?: {
    id: string
    email: string
    username: string
    role: string
  }
}

export interface CreateManagementTokenRequest {
  name: string
  description?: string
  allowed_ips?: string[]
  permissions?: string[] | null
  expires_at?: string | null
}

export interface CreateManagementTokenResponse {
  message: string
  token: string
  data: ManagementToken
}

export interface UpdateManagementTokenRequest {
  name?: string
  description?: string | null
  allowed_ips?: string[] | null
  permissions?: string[] | null
  expires_at?: string | null
  is_active?: boolean
}

export interface ManagementTokenPermissionCatalogItem {
  key: string
  scope: string
  scope_label: string
  access: 'read' | 'write' | 'admin'
  access_label: string
}

export interface ManagementTokenPermissionCatalogResponse {
  items: ManagementTokenPermissionCatalogItem[]
  all_permissions: string[]
  read_only_permissions: string[]
}

export interface ManagementTokenListResponse {
  items: ManagementToken[]
  total: number
  skip: number
  limit: number
  quota?: {
    used: number
    max: number
  }
}

// ============== 通用 CRUD 工厂 ==============

function createManagementTokenCrud(basePath: string) {
  return {
    async createToken(data: CreateManagementTokenRequest): Promise<CreateManagementTokenResponse> {
      const response = await apiClient.post<CreateManagementTokenResponse>(basePath, data)
      return response.data
    },
    async updateToken(tokenId: string, data: UpdateManagementTokenRequest): Promise<{ message: string; data: ManagementToken }> {
      const response = await apiClient.put<{ message: string; data: ManagementToken }>(`${basePath}/${tokenId}`, data)
      return response.data
    },
    async deleteToken(tokenId: string): Promise<{ message: string }> {
      const response = await apiClient.delete<{ message: string }>(`${basePath}/${tokenId}`)
      return response.data
    },
    async toggleToken(tokenId: string): Promise<{ message: string; data: ManagementToken }> {
      const response = await apiClient.patch<{ message: string; data: ManagementToken }>(`${basePath}/${tokenId}/status`)
      return response.data
    },
    async regenerateToken(tokenId: string): Promise<{ token: string; data: ManagementToken }> {
      const response = await apiClient.post<{ token: string; data: ManagementToken }>(`${basePath}/${tokenId}/regenerate`)
      return response.data
    },
  }
}

// ============== 用户自助管理 API ==============

export const managementTokenApi = {
  ...createManagementTokenCrud('/api/me/management-tokens'),

  async listTokens(params?: {
    is_active?: boolean
    skip?: number
    limit?: number
  }): Promise<ManagementTokenListResponse> {
    const response = await apiClient.get<ManagementTokenListResponse>('/api/me/management-tokens', { params })
    return response.data
  },
}

// ============== 管理员 API ==============

export const adminManagementTokenApi = {
  ...createManagementTokenCrud('/api/admin/management-tokens'),

  async listAllTokens(params?: {
    user_id?: string
    is_active?: boolean
    skip?: number
    limit?: number
  }): Promise<ManagementTokenListResponse> {
    const response = await apiClient.get<ManagementTokenListResponse>('/api/admin/management-tokens', { params })
    return response.data
  },

  async getPermissionCatalog(): Promise<ManagementTokenPermissionCatalogResponse> {
    const response = await apiClient.get<ManagementTokenPermissionCatalogResponse>('/api/admin/management-tokens/permissions/catalog')
    return response.data
  },
}
