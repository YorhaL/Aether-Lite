import apiClient from './client'
import type { WalletSummary } from './types/WalletSummary'

export type { WalletSummary } from './types/WalletSummary'

export const walletApi = {
  async mine(): Promise<WalletSummary> {
    const response = await apiClient.get<WalletSummary>('/api/me/wallet')
    return response.data
  },
}
