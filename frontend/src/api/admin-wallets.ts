import apiClient from './client'
import { buildCacheKey, cachedRequest } from '@/utils/cache'
import type { AdminWallet } from './types/AdminWallet'
import type { AdminWalletPage } from './types/AdminWalletPage'
import type { WalletAdjustment } from './types/WalletAdjustment'

export type { AdminWallet } from './types/AdminWallet'

interface WalletFilter {
  status?: string
  owner_type?: AdminWallet['owner_type']
}

export const adminWalletApi = {
  async list(
    params: WalletFilter & { limit?: number, offset?: number } = {},
    signal?: AbortSignal,
  ): Promise<AdminWalletPage> {
    const response = await apiClient.get<AdminWalletPage>('/api/admin/wallets', { params, signal })
    return response.data
  },

  async listAll(params: WalletFilter = {}, options: { cacheTtlMs?: number } = {}): Promise<AdminWallet[]> {
    const cacheKey = buildCacheKey('admin:wallets:list-all', { ...params })
    return cachedRequest(cacheKey, async () => {
      const items: AdminWallet[] = []
      const limit = 200

      for (let page = 0; page < 200; page += 1) {
        const data = await this.list({ ...params, limit, offset: items.length })
        items.push(...data.items)
        if (items.length >= data.total || data.items.length < limit) return items
      }

      throw new Error('钱包列表分页超过安全上限，已中止请求')
    }, options.cacheTtlMs ?? 0)
  },

  async get(walletId: string, signal?: AbortSignal): Promise<AdminWallet> {
    const response = await apiClient.get<AdminWallet>(`/api/admin/wallets/${walletId}`, { signal })
    return response.data
  },

  async adjust(walletId: string, adjustment: WalletAdjustment): Promise<AdminWallet> {
    const response = await apiClient.post<AdminWallet>(`/api/admin/wallets/${walletId}/adjust`, adjustment)
    return response.data
  },
}
