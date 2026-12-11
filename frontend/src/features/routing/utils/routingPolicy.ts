import { translate as t } from '@/i18n'

export type RoutingPriorityMode = 'provider' | 'global_key'
export type RoutingSchedulingMode = 'fixed_order' | 'cache_affinity' | 'load_balance'
export type FailoverRuleSection = 'success_failover_patterns' | 'error_stop_patterns'

/** 首个候选（粘性 Key）的总尝试次数默认值：失败后同 Key 重试 1 次 */
export const DEFAULT_STICKY_KEY_ATTEMPTS = 2
export const MAX_STICKY_KEY_ATTEMPTS = 0xffff_ffff
export const MAX_ROUTING_FAILOVER_RULES = 64
export const MAX_ROUTING_FAILOVER_PATTERN_BYTES = 4096
export const DEFAULT_ROUTING_POLICY_MODEL = '*'

export interface RoutingFailoverRule { pattern: string; status_codes: number[] }
export type RoutingFailoverRules = Record<FailoverRuleSection, RoutingFailoverRule[]>
export interface RoutingFailoverPolicy {
  max_transfer_count: number
  max_transfer_timeout_seconds: number
  failover_rules: RoutingFailoverRules
}

export interface RoutingDefaultPolicy extends RoutingFailoverPolicy {
  priority_mode: RoutingPriorityMode
  scheduling_mode: RoutingSchedulingMode
  enable_cf_heartbeat: boolean
  cyber_continue_failover: boolean
  cancel_on_client_disconnect: boolean
  /** 首个候选的总尝试次数；后续候选始终只尝试 1 次。0 或 1 表示不重试 */
  sticky_key_attempts: number
}

export interface RoutingModelPolicy {
  model: string
  allowed_providers: string[]
  allowed_keys: string[]
  provider_enabled_overrides: Record<string, boolean>
  provider_priority_overrides: Record<string, number>
  key_priority_overrides: Record<string, number>
  /** api_format -> key_id -> priority；同一 Key 在不同 API 格式下可独立排序 */
  key_priority_overrides_by_format: Record<string, Record<string, number>>
}

export interface RoutingRule {
  id: string
  priority: number
  enabled: boolean
  phase: 'client_request' | 'provider_request'
  conditions: unknown
  actions: unknown[]
  stop_processing: boolean
}

export interface RoutingGroupConfig {
  user_visible: boolean
  disabled_providers: string[]
  default_policy: RoutingDefaultPolicy
  model_policies: RoutingModelPolicy[]
  rules: RoutingRule[]
}

export function normalizeRoutingFailoverPolicy(value?: Partial<RoutingFailoverPolicy>): RoutingFailoverPolicy {
  const clone = (rules?: RoutingFailoverRule[]) => Array.isArray(rules)
    ? rules.map(rule => ({ pattern: String(rule.pattern ?? ''), status_codes: Array.isArray(rule.status_codes) ? [...rule.status_codes] : [] }))
    : []
  return {
    max_transfer_count: Number(value?.max_transfer_count ?? 0),
    max_transfer_timeout_seconds: Number(value?.max_transfer_timeout_seconds ?? 0),
    failover_rules: {
      success_failover_patterns: clone(value?.failover_rules?.success_failover_patterns),
      error_stop_patterns: clone(value?.failover_rules?.error_stop_patterns),
    },
  }
}

export const patternTooLong = (pattern: string) => new TextEncoder().encode(pattern.trim()).length > MAX_ROUTING_FAILOVER_PATTERN_BYTES

export function validateRoutingFailoverPolicy(policy: RoutingFailoverPolicy): string | null {
  for (const [name, value] of [
    [t('ui.globalMaximumFailovers'), policy.max_transfer_count],
    [t('ui.globalMaximumFailoverTime'), policy.max_transfer_timeout_seconds],
  ] as const) {
    if (!Number.isSafeInteger(value) || value < 0) return t('routing.validation.nonnegative', { name })
  }
  for (const [name, entries, success] of [
    [t('ui.successfulResponseFailoverRules'), policy.failover_rules.success_failover_patterns, true],
    [t('ui.errorTerminationRules'), policy.failover_rules.error_stop_patterns, false],
  ] as const) {
    if (entries.length > MAX_ROUTING_FAILOVER_RULES) return t('routing.validation.tooManyRules', { name, count: MAX_ROUTING_FAILOVER_RULES })
    for (const [position, rule] of entries.entries()) {
      const index = position + 1
      if (!rule.pattern.trim() && (success || rule.status_codes.length === 0)) {
        return t(success ? 'routing.validation.patternRequired' : 'routing.validation.statusOrPatternRequired', { name, index })
      }
      if (patternTooLong(rule.pattern)) return t('routing.validation.patternTooLong', { name, index })
      if (rule.status_codes.some(status => !Number.isInteger(status) || (success ? status !== 200 : status < 400 || status > 599))) {
        return t('routing.validation.invalidStatusCodes', { name, index, statuses: success ? '200' : '400–599' })
      }
    }
  }
  return null
}

export function createEmptyRoutingGroupConfig(): RoutingGroupConfig {
  return {
    user_visible: false,
    default_policy: {
      ...normalizeRoutingFailoverPolicy(),
      priority_mode: 'provider',
      scheduling_mode: 'cache_affinity',
      enable_cf_heartbeat: false,
      cyber_continue_failover: false,
      cancel_on_client_disconnect: false,
      sticky_key_attempts: DEFAULT_STICKY_KEY_ATTEMPTS,
    },
    disabled_providers: [],
    model_policies: [],
    rules: [],
  }
}

export function parseStickyKeyAttempts(value: unknown): number | null {
  if (typeof value !== 'number' && (typeof value !== 'string' || !value.trim())) return null
  const parsed = Number(value)
  return Number.isInteger(parsed) && parsed >= 0 && parsed <= MAX_STICKY_KEY_ATTEMPTS ? parsed : null
}

export function createEmptyModelPolicy(model = ''): RoutingModelPolicy {
  return {
    model,
    allowed_providers: [],
    allowed_keys: [],
    provider_enabled_overrides: {},
    provider_priority_overrides: {},
    key_priority_overrides: {},
    key_priority_overrides_by_format: {},
  }
}

function normalizePriorityOverrides(overrides: Record<string, number>): Record<string, number> {
  return Object.fromEntries(Object.entries(overrides)
    .map(([id, priority]) => [id.trim(), Math.max(0, Math.trunc(Number(priority)))] as const)
    .filter(([id, priority]) => id && Number.isFinite(priority)))
}

function normalizeOverridesByFormat(value: unknown): Record<string, Record<string, number>> {
  const normalized: Record<string, Record<string, number>> = {}
  for (const [rawFormat, overrides] of Object.entries(value && typeof value === 'object' ? value : {})) {
    const format = rawFormat.trim().toLowerCase()
    if (!format || !overrides || typeof overrides !== 'object') continue
    const merged = normalizePriorityOverrides({ ...normalized[format], ...overrides })
    if (Object.keys(merged).length) normalized[format] = merged
  }
  return normalized
}

export function normalizeRoutingGroupConfig(value: Partial<RoutingGroupConfig> | null | undefined): RoutingGroupConfig {
  const raw = (value?.default_policy ?? {}) as Partial<RoutingDefaultPolicy> & {
    enable_openai_image_sync_heartbeat?: boolean
    enable_standard_text_sync_heartbeat?: boolean
  }
  const { enable_openai_image_sync_heartbeat: legacyImage, enable_standard_text_sync_heartbeat: legacyText, ...policy } = raw
  return {
    user_visible: value?.user_visible === true,
    default_policy: {
      ...createEmptyRoutingGroupConfig().default_policy,
      ...policy,
      ...normalizeRoutingFailoverPolicy(raw),
      enable_cf_heartbeat: Boolean(raw.enable_cf_heartbeat || legacyImage || legacyText),
      sticky_key_attempts: parseStickyKeyAttempts(raw.sticky_key_attempts ?? DEFAULT_STICKY_KEY_ATTEMPTS) ?? DEFAULT_STICKY_KEY_ATTEMPTS,
    },
    disabled_providers: Array.isArray(value?.disabled_providers)
      ? [...new Set(value.disabled_providers.filter((id): id is string => typeof id === 'string' && id.length > 0))]
      : [],
    model_policies: (Array.isArray(value?.model_policies) ? value.model_policies : []).map(policy => ({
      ...createEmptyModelPolicy(policy.model),
      ...policy,
      allowed_providers: Array.isArray(policy.allowed_providers) ? [...policy.allowed_providers] : [],
      allowed_keys: Array.isArray(policy.allowed_keys) ? [...policy.allowed_keys] : [],
      provider_enabled_overrides: Object.fromEntries(Object.entries(policy.provider_enabled_overrides ?? {})
        .filter(([id, enabled]) => id.length > 0 && typeof enabled === 'boolean')),
      provider_priority_overrides: { ...policy.provider_priority_overrides },
      key_priority_overrides: { ...policy.key_priority_overrides },
      key_priority_overrides_by_format: normalizeOverridesByFormat(policy.key_priority_overrides_by_format),
    })),
    rules: Array.isArray(value?.rules) ? value.rules.map(rule => ({ ...rule })) : [],
  }
}

export function getModelPolicy(config: RoutingGroupConfig, model: string): RoutingModelPolicy {
  const name = model.trim() || DEFAULT_ROUTING_POLICY_MODEL
  return normalizeRoutingGroupConfig(config).model_policies.find(policy => policy.model === name) ?? createEmptyModelPolicy(name)
}

export function getDefaultModelPolicy(config: RoutingGroupConfig): RoutingModelPolicy {
  return getModelPolicy(config, DEFAULT_ROUTING_POLICY_MODEL)
}

export function isRoutingProviderEnabled(config: RoutingGroupConfig, providerId: string, policy?: RoutingModelPolicy | null): boolean {
  return policy?.provider_enabled_overrides?.[providerId]
    ?? getDefaultModelPolicy(config).provider_enabled_overrides[providerId]
    ?? !config.disabled_providers.includes(providerId)
}

/** Writes a model's provider ranking; the wildcard policy is kept first so it reads as the fallback. */
export function setModelProviderPriorityOverrides(config: RoutingGroupConfig, model: string, overrides: Record<string, number>): RoutingGroupConfig {
  const name = model.trim() || DEFAULT_ROUTING_POLICY_MODEL
  const next = normalizeRoutingGroupConfig(config)
  const policy = { ...getModelPolicy(next, name), provider_priority_overrides: normalizePriorityOverrides(overrides) }
  const index = next.model_policies.findIndex(item => item.model === name)
  if (index >= 0) next.model_policies[index] = policy
  else next.model_policies.push(policy)
  if (name === DEFAULT_ROUTING_POLICY_MODEL) {
    next.model_policies.sort((left, right) => Number(right.model === name) - Number(left.model === name))
  }
  return next
}
