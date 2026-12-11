import { describe, expect, it } from 'vitest'

import { isUsageProviderVisible, normalizeUsageProviderStats } from '../providerStats'

describe('usage provider stats', () => {
  it('drops placeholder providers and keeps backend rows as they are', () => {
    const openai = { provider: 'OpenAI', provider_id: 'p1', request_count: 1, total_tokens: 1, total_cost: 1, actual_cost: 1, avg_response_time_ms: 1, success_rate: 100, error_count: 0 }
    const rows = ['Unknown', 'unknow', 'pending', ' '].map(provider => ({ ...openai, provider }))
    expect(normalizeUsageProviderStats([openai, ...rows])).toEqual([openai])
    expect(isUsageProviderVisible(null)).toBe(false)
  })
})
