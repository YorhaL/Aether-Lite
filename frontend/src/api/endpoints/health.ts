import client from '../client'
export * from './health-v2'

export interface RecoverKeyHealthResponse {
  message: string
  details: {
    api_format?: string
    health_score: number
    circuit_breaker_open: boolean
    is_active: boolean
  }
}

/**
 * 恢复Key健康状态（一键恢复：重置健康度 + 关闭熔断器 + 取消自动禁用）
 */
export async function recoverKeyHealth(keyId: string, apiFormat?: string): Promise<RecoverKeyHealthResponse> {
  const response = await client.patch<RecoverKeyHealthResponse>(
    `/api/admin/endpoints/health/keys/${keyId}`,
    null,
    { params: apiFormat ? { api_format: apiFormat } : undefined },
  )
  return response.data
}
