import { describe, expect, it } from 'vitest'

import { getCacheCreationTokens, getCacheReadTokens, getEffectiveInputTokens } from '../token-normalization'

describe('usage token normalization', () => {
  it('prefers the cache creation total and rehydrates it from the TTL breakdown when zero', () => {
    const breakdown = { cache_creation_ephemeral_5m_input_tokens: 12, cache_creation_ephemeral_1h_input_tokens: 8 }
    expect(getCacheCreationTokens({ ...breakdown, cache_creation_input_tokens: 18 })).toBe(18)
    expect(getCacheCreationTokens({ ...breakdown, cache_creation_input_tokens: 0 })).toBe(20)
  })

  it('subtracts cache reads from OpenAI input but not from Claude input', () => {
    const claude = { input_tokens: 4941, cache_creation_input_tokens: 687, cache_read_input_tokens: 52873, api_format: 'claude:messages' }
    expect(getEffectiveInputTokens(claude)).toBe(4941)
    expect(getCacheReadTokens(claude)).toBe(52873)
    expect(getEffectiveInputTokens({ input_tokens: 100, cache_read_input_tokens: 20, api_format: 'openai:chat' })).toBe(80)
    expect(getEffectiveInputTokens({ effective_input_tokens: 7, input_tokens: 100 })).toBe(7)
  })
})
