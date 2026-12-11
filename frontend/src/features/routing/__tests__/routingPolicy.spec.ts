import { describe, expect, it, vi } from 'vitest'
import {
  createEmptyModelPolicy,
  createEmptyRoutingGroupConfig,
  getDefaultModelPolicy,
  getModelPolicy,
  isRoutingProviderEnabled,
  normalizeRoutingFailoverPolicy,
  normalizeRoutingGroupConfig,
  parseStickyKeyAttempts,
  setModelProviderPriorityOverrides,
  validateRoutingFailoverPolicy,
  type RoutingGroupConfig,
  type RoutingRule,
} from '../utils/routingPolicy'
import {
  createSchedulingPolicy,
  getModelScheduling,
  normalizeProviderSchedulingConfig,
  readSchedulingPolicies,
  validateSchedulingPolicies,
  writeSchedulingPolicies,
} from '../utils/schedulingPolicies'

type Mode = 'fixed_order' | 'load_balance' | 'cache_affinity'
const entry = (config: RoutingGroupConfig, models: string[], schedulingMode?: Mode) => ({
  ...createSchedulingPolicy(config), models, ...(schedulingMode && { schedulingMode }),
})
/** A rule as written by the retired per-model editor. */
const legacyRule = (model: string, action: Record<string, unknown>): RoutingRule => ({
  id: `ui_model_scheduling:${encodeURIComponent(model)}`, priority: 10_000, enabled: true, phase: 'client_request', stop_processing: false,
  conditions: { field: 'model', op: model.endsWith('*') ? 'prefix' : 'eq', value: model.replace(/\*$/, '') },
  actions: [{ type: 'set_scheduling', ...action }],
})

describe('routingPolicy', () => {
  it('normalizes partial and legacy configs with stable private defaults', () => {
    const config = normalizeRoutingGroupConfig({ allowed_models: ['legacy'], default_policy: { enable_openai_image_sync_heartbeat: true } } as never)
    expect(config).not.toHaveProperty('allowed_models')
    expect(config.default_policy).toMatchObject({ priority_mode: 'provider', scheduling_mode: 'cache_affinity', cancel_on_client_disconnect: false, enable_cf_heartbeat: true, sticky_key_attempts: 2 })
    expect(config.default_policy).not.toHaveProperty('enable_openai_image_sync_heartbeat')
    expect(normalizeRoutingGroupConfig({ user_visible: true }).user_visible).toBe(true)
    for (const user_visible of [undefined, null, false, 'true', 1]) {
      expect(normalizeRoutingGroupConfig({ user_visible } as never).user_visible).toBe(false)
    }
  })

  it.each([['5', 5], [-1, null], ['abc', null], [4294967295, 4294967295], [4294967296, null], [1.5, null], ['', null]])('parses sticky key attempts %s', (value, expected) => {
    expect(parseStickyKeyAttempts(value)).toBe(expected)
  })

  it('normalizes model membership and per-format key overrides', () => {
    const overrides = { enabled: true, disabled: false }
    const config = normalizeRoutingGroupConfig({ model_policies: [
      { ...createEmptyModelPolicy('model-a'), provider_enabled_overrides: overrides, key_priority_overrides_by_format: { ' OpenAI:Chat ': { 'key-a': 1.7 }, empty: {} } },
      { model: 'legacy-model' } as never,
      { ...createEmptyModelPolicy('invalid'), provider_enabled_overrides: { '': true, valid: false, string: 'false' } as never },
    ] })
    expect(config.model_policies[0].provider_enabled_overrides).toEqual(overrides)
    expect(config.model_policies[0].provider_enabled_overrides).not.toBe(overrides)
    expect(config.model_policies[0].key_priority_overrides_by_format).toEqual({ 'openai:chat': { 'key-a': 1 } })
    expect(config.model_policies[1]).toEqual(createEmptyModelPolicy('legacy-model'))
    expect(config.model_policies[2].provider_enabled_overrides).toEqual({ valid: false })
  })

  it('resolves model membership before default membership and legacy group exclusions', () => {
    const config = createEmptyRoutingGroupConfig()
    config.disabled_providers = ['provider-a', 'provider-b']
    config.model_policies = [{ ...createEmptyModelPolicy('*'), provider_enabled_overrides: { 'provider-a': true, 'provider-c': false } }]
    const selected = { ...createEmptyModelPolicy('model-a'), provider_enabled_overrides: { 'provider-b': true, 'provider-c': true, 'provider-d': false } }
    expect(['a', 'b', 'c', 'd'].map(id => isRoutingProviderEnabled(config, `provider-${id}`, selected))).toEqual([true, true, true, false])
    expect(['a', 'b', 'c', 'd'].map(id => isRoutingProviderEnabled(config, `provider-${id}`))).toEqual([true, false, false, true])
  })

  it('stores priority overrides per model and keeps the wildcard policy first', () => {
    let config = setModelProviderPriorityOverrides({ ...createEmptyRoutingGroupConfig(), user_visible: true }, 'gpt-5', { ' provider-a ': 3.9 })
    config = setModelProviderPriorityOverrides(config, '', { 'provider-a': 0, 'provider-b': -2, '': 1 })
    expect(config.user_visible).toBe(true)
    expect(config.model_policies.map(policy => policy.model)).toEqual(['*', 'gpt-5'])
    expect(getDefaultModelPolicy(config).provider_priority_overrides).toEqual({ 'provider-a': 0, 'provider-b': 0 })
    expect(getModelPolicy(config, 'gpt-5').provider_priority_overrides).toEqual({ 'provider-a': 3 })
    expect(getModelPolicy(config, 'missing')).toEqual(createEmptyModelPolicy('missing'))
  })

  it('validates failover budgets and rules', () => {
    const policy = normalizeRoutingFailoverPolicy()
    expect(validateRoutingFailoverPolicy(policy)).toBeNull()
    policy.max_transfer_count = -1
    expect(validateRoutingFailoverPolicy(policy)).toContain('非负整数')
    policy.max_transfer_count = 0
    policy.max_transfer_timeout_seconds = 0.5
    expect(validateRoutingFailoverPolicy(policy)).toContain('非负整数')
    policy.max_transfer_timeout_seconds = 0
    policy.failover_rules.error_stop_patterns.push({ pattern: '', status_codes: [] })
    expect(validateRoutingFailoverPolicy(policy)).toContain('状态码或正则')
    policy.failover_rules.error_stop_patterns[0].status_codes = [200]
    expect(validateRoutingFailoverPolicy(policy)).toContain('400–599')
    policy.failover_rules.error_stop_patterns[0].status_codes = [400]
    expect(validateRoutingFailoverPolicy(policy)).toBeNull()
    policy.failover_rules.success_failover_patterns.push({ pattern: 'x'.repeat(4097), status_codes: [] })
    expect(validateRoutingFailoverPolicy(policy)).not.toBeNull()
  })
})

describe('scheduling policies', () => {
  it('starts with one all-model strategy and generates ids without crypto.randomUUID', () => {
    const config = createEmptyRoutingGroupConfig()
    expect(readSchedulingPolicies(config)).toEqual([expect.objectContaining({ scope: 'all', priorityMode: 'provider', schedulingMode: 'cache_affinity' })])
    vi.stubGlobal('crypto', {})
    try {
      expect(createSchedulingPolicy(config).id).not.toBe(createSchedulingPolicy(config).id)
    } finally {
      vi.unstubAllGlobals()
    }
  })

  it('normalizes legacy Key scheduling without mutating unrelated rules or historical priorities', () => {
    const config = createEmptyRoutingGroupConfig()
    config.default_policy.priority_mode = 'global_key'
    config.model_policies = [{ ...createEmptyModelPolicy('*'), key_priority_overrides: { key: 5 } }]
    config.rules = [{
      id: 'custom-rule', priority: 1, enabled: true, phase: 'client_request', stop_processing: true, conditions: null,
      actions: [{ type: 'set_scheduling', priority_mode: 'global_key', scheduling_mode: 'load_balance' }, { type: 'set_scheduling', scheduling_mode: 'fixed_order' }, { type: 'set_header' }],
    }]
    const before = JSON.stringify(config)
    const normalized = normalizeProviderSchedulingConfig(config)
    expect(normalized.default_policy.priority_mode).toBe('provider')
    expect(normalized.model_policies).toEqual(config.model_policies)
    expect(normalized.rules[0].actions).toEqual([{ type: 'set_scheduling', priority_mode: 'provider', scheduling_mode: 'load_balance' }, ...config.rules[0].actions.slice(1)])
    expect(JSON.stringify(config)).toBe(before)
  })

  it('persists all models as a wildcard rather than enumerating the catalog', () => {
    const config = createEmptyRoutingGroupConfig()
    const all = { ...createSchedulingPolicy(config, 'all'), models: ['model-a'], schedulingMode: 'load_balance' as const }
    all.policy.provider_priority_overrides = { provider: 2 }
    const saved = writeSchedulingPolicies(config, [all])
    expect(saved.rules).toEqual([])
    expect(saved.model_policies.map(policy => policy.model)).toEqual(['*'])
    expect(readSchedulingPolicies(saved)[0]).toMatchObject({ scope: 'all', models: [] })
    expect(getModelScheduling(saved, 'future-model').scheduling_mode).toBe('load_balance')
  })

  it('persists one shared strategy for several models and reloads it unchanged', () => {
    const config = { ...createEmptyRoutingGroupConfig(), user_visible: true }
    config.default_policy.cancel_on_client_disconnect = true
    const custom: RoutingRule = { id: 'custom', priority: 3, enabled: true, phase: 'provider_request', conditions: null, actions: [{ type: 'set_header' }], stop_processing: false }
    config.rules.push(custom)
    const shared = entry(config, ['model-a', 'prefix-*'], 'fixed_order')
    shared.policy = { ...shared.policy, provider_enabled_overrides: { 'provider-a': false }, provider_priority_overrides: { 'provider-a': 2 }, key_priority_overrides_by_format: { 'openai:chat': { key: 1 } } }
    const saved = writeSchedulingPolicies(config, [shared])
    expect(saved.user_visible).toBe(true)
    expect(saved.default_policy).toEqual(config.default_policy)
    expect(saved.rules[0]).toEqual(custom)
    expect(saved.rules[1].conditions).toEqual({ any: [{ field: 'model', op: 'eq', value: 'model-a' }, { field: 'model', op: 'prefix', value: 'prefix-' }] })
    expect(getModelPolicy(saved, 'model-a')).toEqual({ ...shared.policy, model: 'model-a' })
    expect(getModelScheduling(saved, 'prefix-anything')).toMatchObject({ priority_mode: 'provider', scheduling_mode: 'fixed_order', cancel_on_client_disconnect: true })
    expect(getModelScheduling(saved, 'other').scheduling_mode).toBe('cache_affinity')
    const reloaded = readSchedulingPolicies(JSON.parse(JSON.stringify(saved)))
    expect(reloaded).toEqual([expect.objectContaining({ id: shared.id, models: ['model-a', 'prefix-*'], policy: shared.policy })])
    expect(config.model_policies).toEqual([])
  })

  it('keeps separate strategies, divergent rankings, and the fallback distinct', () => {
    const config = createEmptyRoutingGroupConfig()
    const fallback = createSchedulingPolicy(config, 'all')
    fallback.policy.provider_priority_overrides = { provider: 4 }
    const saved = writeSchedulingPolicies(config, [entry(config, ['model-a']), entry(config, ['model-b']), fallback])
    expect(readSchedulingPolicies(saved).map(item => item.scope)).toEqual(['selected', 'selected', 'all'])
    expect(saved.model_policies.map(policy => policy.model)).toEqual(['*', 'model-a', 'model-b'])
    const diverged = setModelProviderPriorityOverrides(saved, 'model-a', { provider: 9 })
    diverged.rules = [{ ...saved.rules[0], conditions: { any: [...(saved.rules[0].conditions as { any: unknown[] }).any, { field: 'model', op: 'eq', value: 'model-c' }] } }]
    expect(readSchedulingPolicies(diverged).map(item => item.models)).toEqual([['model-a'], ['model-c'], ['model-b'], []])
  })

  it('loads legacy per-model rules, grouping identical ones and keeping their retry overrides', () => {
    const config = createEmptyRoutingGroupConfig()
    config.model_policies = ['model-a', 'model-b'].map(model => ({ ...createEmptyModelPolicy(model), provider_priority_overrides: { provider: 2 } }))
    config.model_policies.push({ ...createEmptyModelPolicy('model-x'), provider_enabled_overrides: { provider: false } })
    config.rules = [
      legacyRule('model-a', { priority_mode: 'provider', scheduling_mode: 'load_balance' }),
      legacyRule('model-b', { priority_mode: 'provider', scheduling_mode: 'load_balance' }),
      legacyRule('legacy-*', { priority_mode: 'global_key', scheduling_mode: 'fixed_order', sticky_key_attempts: 4 }),
    ]
    const entries = readSchedulingPolicies(config)
    expect(entries.map(item => item.models)).toEqual([['model-a', 'model-b'], ['model-x'], ['legacy-*']])
    const saved = writeSchedulingPolicies(config, entries)
    for (const model of ['model-a', 'model-b', 'model-x', 'legacy-model', 'other']) {
      expect(getModelScheduling(saved, model)).toEqual({ ...getModelScheduling(config, model), priority_mode: 'provider' })
    }
    expect(getModelScheduling(saved, 'legacy-model').sticky_key_attempts).toBe(4)
    expect(saved.rules.some(rule => rule.id.startsWith('ui_model_scheduling:'))).toBe(false)
  })

  it('removes obsolete model rules when a model leaves a strategy', () => {
    const config = createEmptyRoutingGroupConfig()
    const shared = entry(config, ['model-a', 'model-b'], 'load_balance')
    const saved = writeSchedulingPolicies(writeSchedulingPolicies(config, [shared]), [{ ...shared, models: ['model-b', 'model-c'] }])
    expect(saved.model_policies.map(policy => policy.model)).toEqual(['model-b', 'model-c'])
    expect(saved.rules).toHaveLength(1)
    expect(getModelScheduling(saved, 'model-a').scheduling_mode).toBe('cache_affinity')
  })

  it('rejects empty or overlapping scopes', () => {
    const config = createEmptyRoutingGroupConfig()
    expect(validateSchedulingPolicies([entry(config, [])])).toContain('选择至少一个')
    expect(validateSchedulingPolicies([entry(config, ['model-a']), entry(config, ['model-a'])])).toContain('不能重复')
    expect(validateSchedulingPolicies([createSchedulingPolicy(config, 'all'), createSchedulingPolicy(config, 'all')])).toContain('只能有一条')
    expect(validateSchedulingPolicies([])).not.toBeNull()
  })
})
