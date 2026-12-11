type TokenField = 'effective_input_tokens' | 'input_tokens' | 'cache_creation_input_tokens' | 'cache_read_input_tokens'
  | 'cache_creation_ephemeral_5m_input_tokens' | 'cache_creation_ephemeral_1h_input_tokens'
type UsageTokenLike = { [K in TokenField]?: number | null } & { api_format?: string | null, endpoint_api_format?: string | null }

const count = (value: number | null | undefined) => (value != null && Number.isFinite(value) ? Math.max(value, 0) : 0)

/** Legacy rows may only carry the per-TTL breakdown. */
export function getCacheCreationTokens(usage: UsageTokenLike): number {
  return count(usage.cache_creation_input_tokens)
    || count(usage.cache_creation_ephemeral_5m_input_tokens) + count(usage.cache_creation_ephemeral_1h_input_tokens)
}

export function getCacheReadTokens(usage: UsageTokenLike): number {
  return count(usage.cache_read_input_tokens)
}

/** OpenAI/Gemini report cache reads inside input_tokens; Claude reports them separately. */
export function getEffectiveInputTokens(usage: UsageTokenLike): number {
  const explicit = count(usage.effective_input_tokens)
  if (explicit > 0) return explicit
  const input = count(usage.input_tokens)
  const family = (usage.endpoint_api_format || usage.api_format || '').split(':', 1)[0].trim().toLowerCase()
  return ['openai', 'gemini', 'google'].includes(family) ? Math.max(input - getCacheReadTokens(usage), 0) : input
}
