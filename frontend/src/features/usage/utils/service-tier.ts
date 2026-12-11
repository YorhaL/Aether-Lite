/**
 * Provider contracts use both `priority` (OpenAI) and `fast` (Claude) for the
 * same user-facing processing mode; normalize only at the presentation boundary.
 */
export function formatServiceTierFact(value: unknown): string | null {
  const normalized = typeof value === 'string' ? value.trim() : ''
  if (!normalized) return null
  return ['priority', 'fast'].includes(normalized.toLowerCase()) ? 'Fast' : normalized
}
