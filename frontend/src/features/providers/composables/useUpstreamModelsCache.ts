import { isAxiosError } from 'axios'
import { translate as t } from '@/i18n'
import { adminApi, type ProviderModelsQueryResponse } from '@/api/admin'
import { parseUpstreamModelError } from '@/utils/errorParser'
import type { UpstreamModel } from '@/api/endpoints/types'

export interface UpstreamFetchResult { models: UpstreamModel[]; error?: string; warning?: string }

// The backend caches upstream model lists; the frontend only shares concurrent identical requests.
const pending = new Map<string, Promise<UpstreamFetchResult>>()

function toResult({ success, data }: ProviderModelsQueryResponse): UpstreamFetchResult {
  if (success && data?.models) {
    const warning = data.warning ?? data.error
    return {
      models: data.models.map(model => ({ ...model, api_formats: model.api_formats ?? (model.api_format ? [model.api_format] : []) })),
      warning: warning ? parseUpstreamModelError(warning) : undefined,
    }
  }
  return { models: [], error: parseUpstreamModelError(data?.error || data?.warning || t('ui.failedToFetchUpstreamModels')) }
}

function toError(err: unknown): UpstreamFetchResult {
  const raw = isAxiosError(err) ? (err.response?.data?.detail ?? err.message) : (err instanceof Error ? err.message : String(err))
  return { models: [], error: parseUpstreamModelError(raw || t('ui.failedToFetchUpstreamModels')) }
}

/** Fetches upstream models for a provider (optionally through one key); `forceRefresh` bypasses the backend cache. */
export function fetchUpstreamModels(providerId: string, apiKeyId?: string, forceRefresh = false): Promise<UpstreamFetchResult> {
  const key = apiKeyId ? `${providerId}:${apiKeyId}` : providerId
  const existing = pending.get(key)
  if (existing && !forceRefresh) return existing
  const request: Promise<UpstreamFetchResult> = adminApi.queryProviderModels(providerId, apiKeyId, forceRefresh)
    .then(toResult, toError)
    .finally(() => { if (pending.get(key) === request) pending.delete(key) })
  pending.set(key, request)
  return request
}
